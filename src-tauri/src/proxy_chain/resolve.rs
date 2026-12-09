//! Smart dual-stack DNS resolution, Fake-IP bypass, and winning-address cache
//! for proxy endpoints (modeled on Mihomo/Sing-box Happy Eyeballs outbounds).
//!
//! Why this exists:
//! - Local routers running Clash/Mihomo TUN often return RFC 2544 Fake-IPs
//!   (`198.18.0.0/15`) that cannot be dialed directly via UDP/QUIC or raw TCP,
//!   or strip AAAA records so dual-stack VPS domains fall back to lossy IPv4.
//! - Supplementing single-family or Fake-IP answers with a fast direct-IP DoH
//!   lookup (`223.5.5.5` / `1.1.1.1`) restores both real IPv4 and IPv6
//!   candidates, letting Happy Eyeballs v2 pick the fastest healthy path
//!   automatically without manual IP editing.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const DNS_CACHE_TTL: Duration = Duration::from_secs(120);
const WINNER_CACHE_TTL: Duration = Duration::from_secs(180);
const MAX_CACHE_ENTRIES: usize = 256;
const DOH_TIMEOUT: Duration = Duration::from_millis(1800);

fn dns_cache() -> &'static Mutex<HashMap<String, (Vec<IpAddr>, Instant)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (Vec<IpAddr>, Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn winner_cache() -> &'static Mutex<HashMap<(String, u16), (SocketAddr, Instant)>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, u16), (SocketAddr, Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn doh_client() -> Option<&'static reqwest::Client> {
    static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .no_proxy()
                .connect_timeout(Duration::from_millis(1200))
                .timeout(DOH_TIMEOUT)
                .build()
                .ok()
        })
        .as_ref()
}

/// RFC 2544 benchmark range (`198.18.0.0/15`), widely used by Clash/Mihomo/Sing-box
/// TUN Fake-IP resolvers.
pub(crate) fn is_fake_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 198 && (b == 18 || b == 19)
        }
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .is_some_and(|v4| is_fake_ip(IpAddr::V4(v4))),
    }
}

/// Hosts that must stay on local/system resolution and never query public DoH.
pub(crate) fn is_local_or_synthetic_host(host: &str) -> bool {
    let lower = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if lower.is_empty() || !lower.contains('.') {
        return true;
    }
    lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".test")
        || lower.ends_with(".example")
        || lower.ends_with(".invalid")
        || lower.ends_with(".internal")
        || lower.ends_with(".lan")
        || lower.ends_with(".home.arpa")
}

/// Records the fastest connected `SocketAddr` for `(host, port)` so subsequent
/// dials try it first with zero race delay.
pub(crate) fn record_winner(host: &str, port: u16, addr: SocketAddr) {
    let key = (normalize_key(host), port);
    let now = Instant::now();
    let mut guard = winner_cache().lock().unwrap_or_else(|e| e.into_inner());
    guard.retain(|_, (_, ts)| now.saturating_duration_since(*ts) < WINNER_CACHE_TTL);
    if guard.len() >= MAX_CACHE_ENTRIES && !guard.contains_key(&key) {
        if let Some(oldest) = guard
            .iter()
            .min_by_key(|(_, (_, ts))| *ts)
            .map(|(k, _)| k.clone())
        {
            guard.remove(&oldest);
        }
    }
    guard.insert(key, (addr, now));
}

pub(crate) fn preferred_addr(host: &str, port: u16) -> Option<SocketAddr> {
    let key = (normalize_key(host), port);
    let now = Instant::now();
    let guard = winner_cache().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get(&key)
        .filter(|(_, ts)| now.saturating_duration_since(*ts) < WINNER_CACHE_TTL)
        .map(|(addr, _)| *addr)
}

fn normalize_key(host: &str) -> String {
    host.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase()
}

/// Orders candidate addresses for RFC 8305 Happy Eyeballs v2:
/// 1. Previously winning address first (when present in `addrs`).
/// 2. Interleaved IPv6 / IPv4 pairs (preferring the winner's family, or IPv6
///    first when dual-stack so lossy IPv4 does not starve clean IPv6).
pub(crate) fn order_dual_stack(
    addrs: impl IntoIterator<Item = SocketAddr>,
    preferred: Option<SocketAddr>,
) -> Vec<SocketAddr> {
    let mut v4 = Vec::new();
    let mut v6 = Vec::new();
    let mut has_preferred = false;
    for addr in addrs {
        if Some(addr) == preferred {
            has_preferred = true;
            continue;
        }
        if addr.is_ipv6() {
            if !v6.contains(&addr) {
                v6.push(addr);
            }
        } else if !v4.contains(&addr) {
            v4.push(addr);
        }
    }
    let mut out = Vec::with_capacity(v4.len() + v6.len() + usize::from(has_preferred));
    if has_preferred {
        if let Some(pref) = preferred {
            out.push(pref);
        }
    }
    // If preferred was IPv6, try an IPv4 second so the 200ms Happy Eyeballs
    // stagger immediately races the alternate family; likewise if preferred
    // was IPv4, race IPv6 second. With no winner yet, interleave IPv6 -> IPv4.
    let start_with_v6 = match preferred.filter(|_| has_preferred) {
        Some(pref) => !pref.is_ipv6(),
        None => true,
    };
    let mut i4 = v4.into_iter();
    let mut i6 = v6.into_iter();
    loop {
        let next = if start_with_v6 { i6.next() } else { i4.next() };
        let alt = if start_with_v6 { i4.next() } else { i6.next() };
        match (next, alt) {
            (Some(a), Some(b)) => {
                out.push(a);
                out.push(b);
            }
            (Some(a), None) | (None, Some(a)) => out.push(a),
            (None, None) => break,
        }
    }
    out
}

fn in_unit_test_sandbox() -> bool {
    #[cfg(test)]
    {
        crate::store::has_test_root()
    }
    #[cfg(not(test))]
    {
        false
    }
}

/// Resolves a proxy host to dual-stack `SocketAddr` candidates, filtering out
/// Clash Fake-IPs (`198.18.0.0/15`) and recovering router-stripped AAAA/A
/// records via fast direct-IP DoH when appropriate.
pub(crate) async fn resolve_proxy_host(
    host: &str,
    port: u16,
    budget: Duration,
) -> std::io::Result<Vec<SocketAddr>> {
    let clean = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    if let Ok(ip) = clean.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }

    let pref = preferred_addr(clean, port);
    let key = normalize_key(clean);
    let allow_doh = !is_local_or_synthetic_host(clean) && !in_unit_test_sandbox();

    if allow_doh {
        let now = Instant::now();
        let cached = dns_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
            .filter(|(_, ts)| now.saturating_duration_since(*ts) < DNS_CACHE_TTL)
            .map(|(ips, _)| ips.clone());
        if let Some(ips) = cached {
            if !ips.is_empty() {
                return Ok(order_dual_stack(
                    ips.into_iter().map(|ip| SocketAddr::new(ip, port)),
                    pref,
                ));
            }
        }
    }

    let deadline = tokio::time::Instant::now() + budget;
    let sys_budget = budget.min(Duration::from_secs(3));
    let doh_budget = budget.min(DOH_TIMEOUT);

    // Launch system DNS and direct-IP DoH in parallel when DoH is allowed, so
    // DoH TLS warm-up overlaps with system DNS. If system DNS already returns
    // real dual-stack (A + AAAA) with no Fake-IP, we abort DoH immediately.
    let doh_task = if allow_doh && budget >= Duration::from_millis(300) {
        let clean_owned = clean.to_owned();
        Some(tokio::spawn(async move {
            query_doh_dual_stack(&clean_owned, doh_budget).await
        }))
    } else {
        None
    };

    let sys_ips: Vec<IpAddr> =
        match tokio::time::timeout(sys_budget, tokio::net::lookup_host((clean, port))).await {
            Ok(Ok(iter)) => iter.map(|sa| sa.ip()).collect(),
            _ => Vec::new(),
        };

    let has_fake = sys_ips.iter().any(|ip| is_fake_ip(*ip));
    let has_real_v4 = sys_ips
        .iter()
        .any(|ip| ip.is_ipv4() && !is_fake_ip(*ip));
    let has_real_v6 = sys_ips
        .iter()
        .any(|ip| ip.is_ipv6() && !is_fake_ip(*ip));

    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    let mut merged: Vec<IpAddr> = Vec::new();
    let doh_ips: Vec<IpAddr> = match doh_task {
        Some(handle) if has_fake || !has_real_v4 || !has_real_v6 => {
            if remaining >= Duration::from_millis(200) {
                tokio::time::timeout(remaining.min(DOH_TIMEOUT), handle)
                    .await
                    .ok()
                    .and_then(|res| res.ok())
                    .unwrap_or_default()
            } else {
                handle.abort();
                Vec::new()
            }
        }
        Some(handle) => {
            handle.abort();
            Vec::new()
        }
        None => Vec::new(),
    };

    // Prefer real (non-fake) IPs from both system DNS and DoH.
    for ip in sys_ips.iter().copied().chain(doh_ips.iter().copied()) {
        if !is_fake_ip(ip) && !merged.contains(&ip) {
            merged.push(ip);
        }
    }
    // If DoH returned nothing and system only had Fake-IPs (e.g. offline/TUN-only),
    // keep the system answer rather than failing resolution outright.
    if merged.is_empty() {
        for ip in sys_ips {
            if !merged.contains(&ip) {
                merged.push(ip);
            }
        }
    }
    if merged.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "could not resolve proxy host",
        ));
    }

    if allow_doh && merged.iter().any(|ip| !is_fake_ip(*ip)) {
        let now = Instant::now();
        let mut guard = dns_cache().lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|_, (_, ts)| now.saturating_duration_since(*ts) < DNS_CACHE_TTL);
        if guard.len() >= MAX_CACHE_ENTRIES && !guard.contains_key(&key) {
            if let Some(oldest) = guard
                .iter()
                .min_by_key(|(_, (_, ts))| *ts)
                .map(|(k, _)| k.clone())
            {
                guard.remove(&oldest);
            }
        }
        guard.insert(key, (merged.clone(), now));
    }

    Ok(order_dual_stack(
        merged.into_iter().map(|ip| SocketAddr::new(ip, port)),
        pref,
    ))
}

async fn query_doh_dual_stack(host: &str, budget: Duration) -> Vec<IpAddr> {
    use futures_util::{stream::FuturesUnordered, StreamExt};

    let Some(client) = doh_client() else {
        return Vec::new();
    };
    let endpoints = [
        "https://223.5.5.5/resolve",
        "https://1.1.1.1/dns-query",
    ];
    let work = async {
        let mut race = FuturesUnordered::new();
        for base in endpoints {
            race.push(async move {
                let (a_res, aaaa_res) = tokio::join!(
                    query_doh_one(client, base, host, "A"),
                    query_doh_one(client, base, host, "AAAA"),
                );
                let mut out = Vec::new();
                for ip in aaaa_res.into_iter().chain(a_res.into_iter()) {
                    if !is_fake_ip(ip) && !out.contains(&ip) {
                        out.push(ip);
                    }
                }
                out
            });
        }
        while let Some(ips) = race.next().await {
            if !ips.is_empty() {
                return ips;
            }
        }
        Vec::new()
    };
    tokio::time::timeout(budget, work).await.unwrap_or_default()
}

async fn query_doh_one(
    client: &reqwest::Client,
    base: &str,
    host: &str,
    record_type: &str,
) -> Vec<IpAddr> {
    let Ok(mut url) = reqwest::Url::parse(base) else {
        return Vec::new();
    };
    url.query_pairs_mut()
        .append_pair("name", host)
        .append_pair("type", record_type);
    let Ok(resp) = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/dns-json")
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(text) = resp.text().await else {
        return Vec::new();
    };
    parse_doh_json_answers(&text)
}

pub(crate) fn parse_doh_json_answers(body: &str) -> Vec<IpAddr> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(answers) = val.get("Answer").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in answers {
        let rtype = item.get("type").and_then(|v| v.as_u64()).unwrap_or(0);
        if rtype != 1 && rtype != 28 {
            continue;
        }
        if let Some(data) = item.get("data").and_then(|v| v.as_str()) {
            if let Ok(ip) = data.trim().parse::<IpAddr>() {
                if !out.contains(&ip) {
                    out.push(ip);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn fake_ip_detection_matches_rfc2544_clash_range() {
        assert!(is_fake_ip(IpAddr::V4(Ipv4Addr::new(198, 18, 0, 1))));
        assert!(is_fake_ip(IpAddr::V4(Ipv4Addr::new(198, 19, 255, 254))));
        assert!(!is_fake_ip(IpAddr::V4(Ipv4Addr::new(198, 17, 0, 1))));
        assert!(!is_fake_ip(IpAddr::V4(Ipv4Addr::new(198, 20, 0, 1))));
        assert!(!is_fake_ip(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10))));
        assert!(!is_fake_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
    }

    #[test]
    fn dual_stack_order_puts_winner_first_and_interleaves_alternate_family() {
        let v4_a: SocketAddr = "203.0.113.10:9501".parse().unwrap();
        let v4_b: SocketAddr = "203.0.113.11:9501".parse().unwrap();
        let v6_a: SocketAddr = "[2001:db8::1]:9501".parse().unwrap();
        let v6_b: SocketAddr = "[2001:db8::2]:9501".parse().unwrap();

        // Default with no winner: IPv6 -> IPv4 interleaved.
        assert_eq!(
            order_dual_stack([v4_a, v4_b, v6_a, v6_b], None),
            vec![v6_a, v4_a, v6_b, v4_b]
        );
        // When v4_b previously won: v4_b first, then v6_a second for fast cross-family race.
        assert_eq!(
            order_dual_stack([v4_a, v4_b, v6_a, v6_b], Some(v4_b)),
            vec![v4_b, v6_a, v4_a, v6_b]
        );
        // When v6_a previously won: v6_a first, then v4_a second.
        assert_eq!(
            order_dual_stack([v4_a, v4_b, v6_a, v6_b], Some(v6_a)),
            vec![v6_a, v4_a, v6_b, v4_b]
        );
    }

    #[test]
    fn doh_json_parser_extracts_a_and_aaaa_and_ignores_cnames() {
        let body = r#"{
            "Status": 0,
            "Answer": [
                {"name": "hk.example.", "type": 5, "TTL": 60, "data": "alias.example."},
                {"name": "alias.example.", "type": 1, "TTL": 60, "data": "203.0.113.10"},
                {"name": "alias.example.", "type": 28, "TTL": 60, "data": "2001:db8::1"}
            ]
        }"#;
        let ips = parse_doh_json_answers(body);
        assert_eq!(
            ips,
            vec![
                "203.0.113.10".parse::<IpAddr>().unwrap(),
                "2001:db8::1".parse::<IpAddr>().unwrap()
            ]
        );
    }

    #[test]
    fn winner_cache_remembers_and_retrieves_latest_winner() {
        let addr: SocketAddr = "[2001:db8::1]:9501".parse().unwrap();
        record_winner("winner-unit.test", 9501, addr);
        assert_eq!(preferred_addr("WINNER-UNIT.TEST", 9501), Some(addr));
    }
}
