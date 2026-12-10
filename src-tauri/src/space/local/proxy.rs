use crate::{settings, store};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyKind {
    Socks5,
    Http,
    Https,
    Hy2,
}

/// Declared transport capabilities of a proxy endpoint.
/// These flags are declarations or verified observations; they do not change
/// the execution protocol. A SOCKS5 endpoint is not HTTPS merely because the
/// target URL is HTTPS. `socks5_tls` means explicit SOCKS5-over-TLS support.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProxyCapabilities {
    #[serde(default)]
    pub http: bool,
    #[serde(default)]
    pub https: bool,
    #[serde(default)]
    pub socks5: bool,
    #[serde(default)]
    pub socks5_tls: bool,
    #[serde(default)]
    pub connect: bool,
    #[serde(default)]
    pub udp: bool,
    #[serde(default)]
    pub ipv4: bool,
    #[serde(default)]
    pub ipv6: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyEntry {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    /// Non-secret provider identifier, such as `manual`, `1024proxy`, or `tnbproxy`.
    #[serde(default)]
    pub provider_id: String,
    /// Reserved metadata. Currently empty; credentials use the existing store format.
    #[serde(default)]
    pub credential_ref: String,
    /// Provider-specific non-secret options (plan, region codes, and so on).
    #[serde(default)]
    pub provider_options: HashMap<String, String>,
    #[serde(default)]
    pub capabilities: ProxyCapabilities,
    /// "PL", "US", …
    #[serde(default)]
    pub country: String,
    /// User-managed proxy folder. Older stores may omit this field.
    #[serde(default)]
    pub folder: String,
    /// Free-form note.
    #[serde(default)]
    pub notes: String,
    #[serde(
        default,
        skip_serializing_if = "crate::proxy_chain::policy::ChainPolicy::is_inherit"
    )]
    pub proxy_chain_policy: crate::proxy_chain::policy::ChainPolicy,
}

/// Format `host` and `port` for URLs and socket dial targets, wrapping bare
/// IPv6 literals in `[...]` without double-wrapping already-bracketed ones.
pub fn format_host_port(host: &str, port: u16) -> String {
    let bare = host.trim();
    let inner = bare
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(bare);
    if inner.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("[{inner}]:{port}")
    } else {
        format!("{bare}:{port}")
    }
}

impl ProxyEntry {
    /// IPv6-safe `host:port` (bare IPv6 literals wrapped as `[host]:port`).
    pub fn host_port(&self) -> String {
        format_host_port(&self.host, self.port)
    }

    /// The same proxy as `other`: one kind, host, port, user and password.
    /// The password counts: providers that carry a session or routing
    /// parameters in it (a sticky session, a country) serve different exits
    /// from one host, port and user, so those are different proxies. Only an
    /// identical one is skipped on import.
    pub fn same_proxy(&self, other: &ProxyEntry) -> bool {
        let same_base = self.kind == other.kind
            && self.host == other.host
            && self.port == other.port
            && self.username == other.username
            && self.password == other.password
            && self.proxy_chain_policy == other.proxy_chain_policy;
        if !same_base {
            return false;
        }
        if self.kind == ProxyKind::Hy2 {
            crate::proxy_chain::hysteria2::Hy2Config::from_entry(self)
                == crate::proxy_chain::hysteria2::Hy2Config::from_entry(other)
        } else {
            true
        }
    }

    /// Build `--proxy-server=<scheme>://[user:pass@]host:port` for ShardX.
    pub fn to_proxy_server_arg(&self) -> String {
        let scheme = match self.kind {
            ProxyKind::Socks5 => "socks5",
            ProxyKind::Http => "http",
            ProxyKind::Https => "https",
            ProxyKind::Hy2 => "hy2",
        };
        let host_port = self.host_port();
        let mut base = if self.username.is_empty() && self.password.is_empty() {
            format!("{scheme}://{host_port}")
        } else if self.kind == ProxyKind::Hy2 && self.username.is_empty() {
            format!(
                "{scheme}://{}@{host_port}",
                percent_encode_userinfo(&self.password)
            )
        } else {
            format!(
                "{scheme}://{}:{}@{host_port}",
                percent_encode_userinfo(&self.username),
                percent_encode_userinfo(&self.password)
            )
        };
        if self.kind == ProxyKind::Hy2 {
            let hy2 = crate::proxy_chain::hysteria2::Hy2Config::from_entry(self);
            let mut pairs: Vec<String> = Vec::new();
            if !hy2.sni.is_empty() {
                pairs.push(format!("sni={}", percent_encode_userinfo(&hy2.sni)));
            }
            if hy2.insecure {
                pairs.push("insecure=1".into());
            }
            if !hy2.obfs.is_empty() {
                pairs.push(format!("obfs={}", percent_encode_userinfo(&hy2.obfs)));
            }
            if !hy2.obfs_password.is_empty() {
                pairs.push(format!(
                    "obfs-password={}",
                    percent_encode_userinfo(&hy2.obfs_password)
                ));
            }
            if !hy2.pin_sha256.is_empty() {
                pairs.push(format!(
                    "pinSHA256={}",
                    percent_encode_userinfo(&hy2.pin_sha256)
                ));
            }
            if !pairs.is_empty() {
                base.push('?');
                base.push_str(&pairs.join("&"));
            }
        }
        base
    }
}

fn normalize_folder_metadata(entry: &mut ProxyEntry) {
    let had_legacy_folder = entry.provider_options.contains_key("folder");
    let folder = if entry.folder.trim().is_empty() {
        entry
            .provider_options
            .get("folder")
            .map(|value| value.trim())
            .unwrap_or("")
            .to_owned()
    } else {
        entry.folder.trim().to_owned()
    };
    entry.folder = folder.clone();
    if !folder.is_empty() || had_legacy_folder {
        entry.provider_options.insert("folder".into(), folder);
    } else {
        entry.provider_options.remove("folder");
    }
}

/// A username or password as it may appear inside a proxy URL.
///
/// Form encoding was used here, and it writes a space as "+" — which is a
/// plus sign to everyone who reads the string back, so a password with a
/// space in it arrived at the proxy wrong. Percent encoding is what userinfo
/// actually uses, and it is what the engine now decodes on the other side.
///
/// Everything outside the unreserved set is encoded. That is wider than the
/// grammar demands and deliberately so: the engine's `--proxy-server` is a
/// list of rules where "," starts another rule, ";" another scheme and "="
/// a mapping, so those three in particular must never travel raw. Providers
/// put all of them in usernames — country lists, session tokens.
/// The reverse: "%2C" back to ",". Anything that is not a well-formed
/// escape is left exactly as it stands, so a password that really contains a
/// per-cent sign survives being read back.
pub fn percent_decode_userinfo(raw: &str) -> String {
    let b = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hi = (b[i + 1] as char).to_digit(16);
            let lo = (b[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                let byte = (hi * 16 + lo) as u8;
                // A control character is not part of any login and would put
                // a NUL or a newline into a protocol message.
                if byte >= 0x20 {
                    out.push(byte);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| raw.to_string())
}

pub fn percent_encode_userinfo(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.as_bytes() {
        let c = *b as char;
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~') {
            out.push(c);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProxyStore {
    #[serde(default)]
    pub proxies: Vec<ProxyEntry>,
}

pub(in crate::space) fn load() -> Result<ProxyStore> {
    let path = store::proxies_path()?;
    if !path.exists() {
        return Ok(ProxyStore::default());
    }
    let body = fs::read_to_string(&path)?;
    let mut store: ProxyStore = serde_json::from_str(&body).context("read proxy store")?;
    for proxy in &mut store.proxies {
        normalize_folder_metadata(proxy);
    }
    Ok(store)
}

fn save(s: &ProxyStore) -> Result<()> {
    let body = serde_json::to_string_pretty(s)?;
    fs::write(store::proxies_path()?, body)?;
    Ok(())
}

pub(in crate::space) fn list() -> Result<Vec<ProxyEntry>> {
    Ok(load()?.proxies)
}

pub(in crate::space) fn remap_folder(old: &str, new: &str) -> Result<()> {
    let mut store = load()?;
    let mut changed = false;
    for proxy in &mut store.proxies {
        if proxy.folder.trim() == old {
            proxy.folder = new.to_owned();
            // Keep the compatibility fallback in sync with a rename or removal.
            if let Some(legacy) = proxy.provider_options.get_mut("folder") {
                legacy.clone_from(&proxy.folder);
            }
            changed = true;
        }
    }
    if changed {
        save(&store)?;
    }
    Ok(())
}

pub(in crate::space) fn upsert(mut entry: ProxyEntry) -> Result<ProxyEntry> {
    normalize_folder_metadata(&mut entry);
    entry.proxy_chain_policy.validate()?;
    if entry.id.is_empty() {
        entry.id = uuid::Uuid::new_v4().to_string();
    }
    let mut s = load()?;
    if let Some(slot) = s.proxies.iter_mut().find(|p| p.id == entry.id) {
        *slot = entry.clone();
    } else {
        s.proxies.push(entry.clone());
    }
    save(&s)?;
    Ok(entry)
}

/// Upsert that reuses an identical entry (`same_proxy`): one with the same
/// endpoint and user but another password is a proxy of its own.
pub(in crate::space) fn upsert_dedup(mut entry: ProxyEntry) -> Result<ProxyEntry> {
    normalize_folder_metadata(&mut entry);
    entry.proxy_chain_policy.validate()?;
    let mut s = load()?;
    if let Some(existing) = s.proxies.iter().find(|p| p.same_proxy(&entry)) {
        return Ok(existing.clone());
    }
    if entry.id.is_empty() {
        entry.id = uuid::Uuid::new_v4().to_string();
    }
    s.proxies.push(entry.clone());
    save(&s)?;
    Ok(entry)
}

/// Like `upsert_dedup`, but when the profile already has a proxy that differs
/// only in its password, that entry's password is CHANGED instead of a second
/// one being stored.
///
/// A provider that routes by the password hands out a new one per session, so
/// a profile whose proxy is updated through the API would otherwise leave a
/// trail of entries behind it — one per update — each still carrying a
/// password that has expired. Dedup proper must keep them apart (two profiles
/// on two sessions of one gateway are two proxies), which is why this is a
/// separate door, opened only when the caller names the profile the proxy
/// belongs to.
pub(in crate::space) fn upsert_for_binding(
    mut entry: ProxyEntry,
    bound_id: Option<&str>,
) -> Result<ProxyEntry> {
    normalize_folder_metadata(&mut entry);
    entry.proxy_chain_policy.validate()?;
    let mut s = load()?;
    if let Some(existing) = s.proxies.iter().find(|p| p.same_proxy(&entry)) {
        return Ok(existing.clone());
    }
    if let Some(bound) = bound_id.filter(|b| !b.is_empty()) {
        if let Some(slot) = s.proxies.iter_mut().find(|p| {
            p.id == bound
                && p.kind == entry.kind
                && p.host == entry.host
                && p.port == entry.port
                && p.username == entry.username
                && p.proxy_chain_policy == entry.proxy_chain_policy
        }) {
            slot.password = entry.password.clone();
            let out = slot.clone();
            save(&s)?;
            return Ok(out);
        }
    }
    if entry.id.is_empty() {
        entry.id = uuid::Uuid::new_v4().to_string();
    }
    s.proxies.push(entry.clone());
    save(&s)?;
    Ok(entry)
}

pub(in crate::space) fn delete(id: &str) -> Result<()> {
    let mut s = load()?;
    s.proxies.retain(|p| p.id != id);
    save(&s)?;
    // Also wipe persisted test history.
    with_history(|hs| {
        let gone = hs.by_proxy.remove(id).is_some();
        Ok(((), gone))
    })?;
    Ok(())
}

pub(in crate::space) fn get(id: &str) -> Result<Option<ProxyEntry>> {
    Ok(load()?.proxies.into_iter().find(|p| p.id == id))
}

/// How long one step of a test may take. A proxy that has not answered in
/// this long is not one anybody would browse through, and the operator is
/// waiting on a whole list of them, not on this one.
const STEP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(6);

/// The cap on one probe end to end, however many steps it takes.
const TEST_DEADLINE: std::time::Duration = std::time::Duration::from_secs(12);

/// What a probe asks the proxy to reach. A name, not an address: a proxy that
/// cannot resolve is no use to a browser, which hands it names (`socks5h`).
/// IANA's, answers on 443 from everywhere, and nobody blocks it.
const PROBE_HOST: &str = "example.com";
const PROBE_PORT: u16 = 443;

/// `host[:port]` as typed into Settings: a scheme or a path is tolerated and
/// dropped, anything that is not a plain name or IPv4 address is refused.
pub(crate) fn parse_host_port(raw: &str, default_port: u16) -> Option<(String, u16)> {
    let mut t = raw.trim();
    if let Some(i) = t.find("://") {
        t = &t[i + 3..];
    }
    // A login ("user@host") is not a host, wherever the '@' sits.
    if t.contains('@') {
        return None;
    }
    let t = t.split(['/', '?', '#']).next().unwrap_or("");
    let (host, port) = match t.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok().filter(|p| *p > 0)?),
        None => (t, default_port),
    };
    let ok = !host.is_empty()
        && host.len() <= 253
        && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        && !host.starts_with(['.', '-']);
    ok.then(|| (host.to_ascii_lowercase(), port))
}

/// What the reach probe asks for: the host set in Settings (#157), else example.com:443.
fn probe_target() -> (String, u16) {
    #[cfg(test)]
    if !crate::store::has_test_root() {
        return (PROBE_HOST.to_string(), PROBE_PORT);
    }
    crate::settings::load()
        .ok()
        .and_then(|s| s.probe_host)
        .and_then(|h| parse_host_port(&h, PROBE_PORT))
        .unwrap_or_else(|| (PROBE_HOST.to_string(), PROBE_PORT))
}

/// RFC 1928 §6 reply codes, in the operator's words.
fn socks5_reply_text(rep: u8) -> String {
    match rep {
        0x01 => "the proxy failed the request (general failure) — usually a dead upstream or an account out of traffic".into(),
        0x02 => "the proxy refused: not allowed by its ruleset".into(),
        0x03 => "network unreachable from the proxy".into(),
        0x04 => "host unreachable from the proxy".into(),
        0x05 => "connection refused by the target".into(),
        0x06 => "TTL expired".into(),
        0x07 => "the proxy does not support this command".into(),
        0x08 => "the proxy does not support this address type".into(),
        other => format!("the proxy refused the request (code {other:#x})"),
    }
}

/// A protocol response from this exact probe, not another tunnel connection.
/// It is safe to classify without exposing credentials or provider text.
#[derive(Debug)]
pub(crate) enum Socks5ProbeError {
    AuthenticationRejected(u8),
    ConnectRejected(u8),
}

impl std::fmt::Display for Socks5ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AuthenticationRejected(status) => write!(
                f,
                "the proxy rejected authentication (SOCKS5 status {status})"
            ),
            Self::ConnectRejected(reply) => {
                write!(f, "{} (SOCKS5 code {reply})", socks5_reply_text(*reply))
            }
        }
    }
}

impl std::error::Error for Socks5ProbeError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProxyHandshakeClosedError {
    Socks5,
    Http,
}

impl std::fmt::Display for ProxyHandshakeClosedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let protocol = match self {
            Self::Socks5 => "SOCKS5",
            Self::Http => "HTTP",
        };
        write!(
            f,
            "the proxy closed the connection before completing the {protocol} handshake"
        )
    }
}

impl std::error::Error for ProxyHandshakeClosedError {}

fn is_handshake_closed(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::UnexpectedEof
            | std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::BrokenPipe
    )
}

/// RFC 1928 §3 greeting and, if the proxy picks it, the RFC 1929 user/pass
/// exchange. Leaves the stream right after the handshake.
///
/// Both methods are offered whenever there are credentials, and what happens
/// next follows the method the proxy SELECTED. Offering only user/pass and
/// then assuming it was chosen sent the credentials to a proxy that had just
/// said "none needed", and everything after that was read as the wrong
/// message.
async fn socks5_handshake<S>(stream: &mut S, entry: &ProxyEntry) -> Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let has_creds = !entry.username.is_empty() || !entry.password.is_empty();
    let greeting: &[u8] = if has_creds {
        &[0x05, 0x02, 0x00, 0x02]
    } else {
        &[0x05, 0x01, 0x00]
    };
    stream.write_all(greeting).await.map_err(|err| {
        if is_handshake_closed(&err) {
            anyhow::Error::new(ProxyHandshakeClosedError::Socks5)
        } else {
            err.into()
        }
    })?;
    let mut resp = [0u8; 2];
    tokio::time::timeout(STEP_TIMEOUT, stream.read_exact(&mut resp))
        .await
        .context("the proxy accepted the connection but never greeted us")?
        .map_err(|err| {
            if is_handshake_closed(&err) {
                anyhow::Error::new(ProxyHandshakeClosedError::Socks5)
            } else {
                err.into()
            }
        })?;
    if resp[0] != 0x05 {
        anyhow::bail!("not SOCKS5");
    }
    match resp[1] {
        0x00 => {}
        0x02 => {
            if !has_creds {
                anyhow::bail!("the proxy wants a username and password");
            }
            if entry.username.len() > 255 || entry.password.len() > 255 {
                anyhow::bail!("username or password longer than SOCKS5 allows (255 bytes)");
            }
            let mut buf = vec![0x01u8];
            buf.push(entry.username.len() as u8);
            buf.extend_from_slice(entry.username.as_bytes());
            buf.push(entry.password.len() as u8);
            buf.extend_from_slice(entry.password.as_bytes());
            stream.write_all(&buf).await?;
            let mut auth_resp = [0u8; 2];
            tokio::time::timeout(STEP_TIMEOUT, stream.read_exact(&mut auth_resp))
                .await
                .context("no answer to the username and password")??;
            if auth_resp[0] != 0x01 {
                anyhow::bail!(
                    "the proxy returned an invalid SOCKS5 authentication response version"
                );
            }
            if auth_resp[1] != 0x00 {
                return Err(Socks5ProbeError::AuthenticationRejected(auth_resp[1]).into());
            }
        }
        0xFF => anyhow::bail!(if has_creds {
            "the proxy accepted neither anonymous nor username/password login"
        } else {
            "the proxy wants a username and password"
        }),
        other => {
            anyhow::bail!("the proxy asked for login method {other:#x}, which we do not speak")
        }
    }
    Ok(())
}

/// SOCKS5/HTTP CONNECT probe; returns RTT in ms on success.
///
/// The handshake alone proves only that the proxy let us in. A gateway whose
/// upstream is dead, whose traffic ran out or whose address is banned greets
/// and authenticates exactly like a working one, which is why this used to
/// call such a proxy reachable. Every kind now ends with a real CONNECT to
/// `PROBE_HOST`, and only the answer to that decides.
#[derive(Debug)]
pub struct HttpProbeError(pub u16);
impl std::fmt::Display for HttpProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP proxy CONNECT refused (status {})", self.0)
    }
}
impl std::error::Error for HttpProbeError {}

pub async fn probe(entry: &ProxyEntry) -> Result<u128> {
    // One deadline over the whole exchange as well as one per step. A proxy
    // that answers every read just inside the step timeout could otherwise
    // string them together and hold a test slot far longer than any of them.
    tokio::time::timeout(TEST_DEADLINE, probe_inner(entry))
        .await
        .map_err(|_| anyhow::anyhow!("the proxy did not finish answering in time"))?
}

async fn probe_inner(entry: &ProxyEntry) -> Result<u128> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::time::{timeout, Instant};

    // An HTTPS proxy speaks TLS on its own port, so a raw socket writing a
    // plaintext CONNECT at it was talking to the wrong layer — every one of
    // them failed the probe and only the geo request, which does wrap TLS,
    // ever got through. Ask over a client that can do it instead.
    let (probe_host, probe_port) = probe_target();
    if matches!(entry.kind, ProxyKind::Hy2) {
        return crate::proxy_chain::hysteria2::probe_tcp(entry, (&probe_host, probe_port)).await;
    }
    if matches!(entry.kind, ProxyKind::Https) {
        let started = Instant::now();
        let proxy = reqwest::Proxy::all(&entry.to_proxy_server_arg()).context("bad proxy URL")?;
        let client = reqwest::Client::builder()
            .timeout(STEP_TIMEOUT)
            .connect_timeout(std::time::Duration::from_secs(4))
            .proxy(proxy)
            .build()?;
        let url = format!("https://{probe_host}:{probe_port}/");
        let resp = client.head(&url).send().await.context("the proxy did not carry the request")?;
        if !resp.status().is_success() && !resp.status().is_redirection() {
            anyhow::bail!("the proxy answered {} for {url}", resp.status());
        }
        return Ok(started.elapsed().as_millis());
    }

    let started = Instant::now();
    let mut stream =
        crate::proxy_chain::connector::connect_tcp_public(&entry.host, entry.port, STEP_TIMEOUT)
            .await
            .context("connect timeout")?;
    let _ = stream.set_nodelay(true);

    match entry.kind {
        ProxyKind::Socks5 => {
            socks5_handshake(&mut stream, entry).await?;

            // CONNECT with ATYP=3 (a name), so the proxy resolves it — the
            // same way a browser behind socks5h makes it.
            let host = probe_host.as_bytes();
            let mut req = vec![0x05, 0x01, 0x00, 0x03, host.len() as u8];
            req.extend_from_slice(host);
            req.extend_from_slice(&probe_port.to_be_bytes());
            stream.write_all(&req).await?;

            let mut hdr = [0u8; 4];
            timeout(STEP_TIMEOUT, stream.read_exact(&mut hdr))
                .await
                .context("the proxy let us in but never answered CONNECT")??;
            if hdr[0] != 0x05 {
                anyhow::bail!("not SOCKS5");
            }
            if hdr[1] != 0x00 {
                return Err(Socks5ProbeError::ConnectRejected(hdr[1]).into());
            }
            // Read BND.ADDR/BND.PORT so the reply is consumed whole.
            let skip = match hdr[3] {
                0x01 => 4 + 2,
                0x04 => 16 + 2,
                0x03 => {
                    let mut len = [0u8; 1];
                    timeout(STEP_TIMEOUT, stream.read_exact(&mut len))
                        .await
                        .context("the CONNECT reply stopped half-way")??;
                    len[0] as usize + 2
                }
                _ => anyhow::bail!("unsupported address type in the CONNECT reply"),
            };
            let mut rest = vec![0u8; skip];
            timeout(STEP_TIMEOUT, stream.read_exact(&mut rest))
                .await
                .context("the CONNECT reply stopped half-way")??;
        }
        // Https is answered above, over a client that speaks TLS to the proxy.
        ProxyKind::Http | ProxyKind::Https | ProxyKind::Hy2 => {
            // CONNECT with Basic auth; read until CRLFCRLF to avoid clipping headers.
            use base64::{engine::general_purpose::STANDARD, Engine as _};
            let mut req = format!(
                "CONNECT {probe_host}:{probe_port} HTTP/1.1\r\n\
                 Host: {probe_host}:{probe_port}\r\n"
            );
            if !entry.username.is_empty() || !entry.password.is_empty() {
                let creds = format!("{}:{}", entry.username, entry.password);
                let encoded = STANDARD.encode(creds.as_bytes());
                req.push_str(&format!("Proxy-Authorization: Basic {encoded}\r\n"));
            }
            req.push_str("Proxy-Connection: keep-alive\r\n\r\n");
            stream.write_all(req.as_bytes()).await.map_err(|err| {
                if is_handshake_closed(&err) {
                    anyhow::Error::new(ProxyHandshakeClosedError::Http)
                } else {
                    err.into()
                }
            })?;

            // Read until CRLFCRLF or 4 KB cap.
            let mut buf = Vec::with_capacity(512);
            let mut tmp = [0u8; 256];
            let head: String = loop {
                let n = match timeout(STEP_TIMEOUT, stream.read(&mut tmp))
                    .await
                    .context("the proxy accepted the connection but never answered CONNECT")?
                {
                    Ok(n) => n,
                    Err(err) if buf.is_empty() && is_handshake_closed(&err) => {
                        return Err(ProxyHandshakeClosedError::Http.into());
                    }
                    Err(err) => return Err(err.into()),
                };
                if n == 0 {
                    if buf.is_empty() {
                        return Err(ProxyHandshakeClosedError::Http.into());
                    }
                    break String::from_utf8_lossy(&buf).to_string();
                }
                buf.extend_from_slice(&tmp[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 4096 {
                    break String::from_utf8_lossy(&buf).to_string();
                }
            };
            let first_line = head.lines().next().unwrap_or("");
            let mut parts = first_line.split_whitespace();
            let version = parts.next();
            let status = parts
                .next()
                .and_then(|v| v.parse::<u16>().ok())
                .filter(|n| (100..=599).contains(n));
            if !matches!(version, Some("HTTP/1.1" | "HTTP/1.0")) || status.is_none() {
                anyhow::bail!(
                    "The profile proxy closed or returned an invalid HTTP CONNECT reply."
                );
            }
            let status = status.expect("checked above");
            if status != 200 {
                return Err(HttpProbeError(status).into());
            }
        }
    }
    Ok(started.elapsed().as_millis())
}

// ---- Bulk import ----
//
// Accepted: socks5://user:pass@host:port, user:pass@host:port, host:port:user:pass,
//           host:port@user:pass, host:port. A trailing `#` is the proxy's name
//           (`#facebook`); `country=X` and `note=Y` there are still read, for
//           lines exported by older builds, but the country a proxy reports is
//           filled in by its test. Whole-line `#` comments are skipped.
//           SOCKS5 when no scheme given.

/// Parse a single proxy line for inline (unsaved) use by the API.
pub fn parse_single(line: &str) -> Option<ProxyEntry> {
    parse_one(line.trim(), &ProxyKind::Socks5)
}

pub fn parse_bulk(text: &str, default_kind: ProxyKind) -> Vec<ProxyEntry> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(p) = parse_one(line, &default_kind) {
            out.push(p);
        }
    }
    out
}

fn parse_hy2_host_port(hp: &str) -> Option<(String, Option<u16>)> {
    let hp = hp.trim();
    if hp.is_empty() {
        return None;
    }
    if let Some(after_open) = hp.strip_prefix('[') {
        let (ip, rest) = after_open.split_once(']')?;
        if ip.parse::<std::net::Ipv6Addr>().is_err() {
            return None;
        }
        if rest.is_empty() {
            return Some((ip.to_owned(), None));
        }
        let port_str = rest.strip_prefix(':')?;
        let port: u16 = port_str.parse().ok()?;
        return (port > 0).then_some((ip.to_owned(), Some(port)));
    }
    if let Some((h, p)) = hp.rsplit_once(':') {
        if !h.is_empty() && !h.contains(':') {
            let port: u16 = p.parse().ok()?;
            return (port > 0).then_some((h.to_owned(), Some(port)));
        }
    }
    Some((hp.to_owned(), None))
}

fn parse_one(line: &str, default_kind: &ProxyKind) -> Option<ProxyEntry> {
    // Optional trailing `# country=US note=foo` or `#node name`.
    let (main, comment) = match line.find('#') {
        Some(i) => (line[..i].trim(), Some(line[i + 1..].trim())),
        None => (line, None),
    };
    let lower_main = main.to_ascii_lowercase();
    let (kind, is_hy2_uri, rest) = if lower_main.starts_with("hy2://") {
        (ProxyKind::Hy2, true, &main[6..])
    } else if lower_main.starts_with("hysteria2://") {
        (ProxyKind::Hy2, true, &main[12..])
    } else if let Some(r) = main.strip_prefix("socks5://") {
        (ProxyKind::Socks5, false, r)
    } else if let Some(r) = main.strip_prefix("https://") {
        (ProxyKind::Https, false, r)
    } else if let Some(r) = main.strip_prefix("http://") {
        (ProxyKind::Http, false, r)
    } else {
        (default_kind.clone(), false, main)
    };

    let (authority_raw, query_raw) = if is_hy2_uri {
        match rest.split_once('?') {
            Some((a, q)) => (a.trim_end_matches('/'), Some(q)),
            None => (rest.trim_end_matches('/'), None),
        }
    } else {
        (rest, None)
    };

    let mut provider_options = HashMap::new();
    let (host, port, user, pass) = if is_hy2_uri {
        let (hp, user, pass) = if let Some((u, hp)) = authority_raw.rsplit_once('@') {
            let (un, pw) = match u.split_once(':') {
                Some((u_part, p_part)) => (
                    percent_decode_userinfo(u_part),
                    percent_decode_userinfo(p_part),
                ),
                None => (String::new(), percent_decode_userinfo(u)),
            };
            (hp, un, pw)
        } else {
            (authority_raw, String::new(), String::new())
        };
        let (host, explicit_port) = parse_hy2_host_port(hp)?;
        let mut hy2 = crate::proxy_chain::hysteria2::Hy2Config::default();
        let mut mport_first: Option<u16> = None;
        if let Some(q) = query_raw {
            for (k, v) in url::form_urlencoded::parse(q.as_bytes()) {
                match k.to_ascii_lowercase().as_str() {
                    "sni" | "peer" => hy2.sni = v.trim().to_owned(),
                    "insecure" => {
                        hy2.insecure = matches!(
                            v.trim().to_ascii_lowercase().as_str(),
                            "1" | "true" | "yes"
                        );
                    }
                    "obfs" => hy2.obfs = v.trim().to_ascii_lowercase(),
                    "obfs-password" | "obfs_password" => hy2.obfs_password = v.into_owned(),
                    "pinsha256" => {
                        hy2.pin_sha256 = crate::proxy_chain::hysteria2::normalize_pin_text(&v);
                    }
                    "mport" | "ports" => {
                        let first = v
                            .split([',', '-'])
                            .next()
                            .and_then(|s| s.trim().parse::<u16>().ok())
                            .filter(|p| *p > 0);
                        mport_first = mport_first.or(first);
                    }
                    _ => {}
                }
            }
        }
        hy2.write_to_options(&mut provider_options);
        let port = explicit_port.or(mport_first).unwrap_or(443);
        (host, port, user, pass)
    } else {
        // Split at the LAST "@", not the first: a password may contain one, and
        // the host part never does. Splitting at the first turned
        // "user:p@ss@host:port" into the host "ss@host:port".
        let (host_part, user, pass) = if let Some((u, hp)) = authority_raw.rsplit_once('@') {
            let (un, pw) = u.split_once(':').unwrap_or((u, ""));
            // A line pasted from a URL, or one the local API was given, carries
            // its userinfo percent-encoded. Decoded here, so what is stored is
            // the login itself — the engine is handed an encoded copy again on
            // the way out, and encoding something already encoded would send
            // "%252C" to the proxy.
            (
                hp.to_string(),
                percent_decode_userinfo(un),
                percent_decode_userinfo(pw),
            )
        } else if let Some(after_open) = authority_raw.strip_prefix('[') {
            // [ipv6]:port or [ipv6]:port:user:pass
            let (ip, rest) = after_open.split_once(']')?;
            if ip.parse::<std::net::Ipv6Addr>().is_err() {
                return None;
            }
            let rest = rest.strip_prefix(':')?;
            let tail: Vec<&str> = rest.split(':').collect();
            match tail.len() {
                1 => (format!("[{ip}]:{}", tail[0]), String::new(), String::new()),
                3 => (
                    format!("[{ip}]:{}", tail[0]),
                    tail[1].to_string(),
                    tail[2].to_string(),
                ),
                _ => return None,
            }
        } else {
            // host:port or host:port:user:pass
            let parts: Vec<&str> = authority_raw.split(':').collect();
            match parts.len() {
                2 => (authority_raw.to_string(), String::new(), String::new()),
                4 => (
                    format!("{}:{}", parts[0], parts[1]),
                    parts[2].to_string(),
                    parts[3].to_string(),
                ),
                _ => return None,
            }
        };

        let (host, port_s) = host_part.rsplit_once(':')?;
        let port: u16 = port_s.parse().ok()?;
        let host = host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .filter(|inner| inner.parse::<std::net::Ipv6Addr>().is_ok())
            .unwrap_or(host);
        (host.to_string(), port, user, pass)
    };
    if host.is_empty() || port == 0 {
        return None;
    }

    let mut country = String::new();
    let mut notes = String::new();
    // The comment is the name; `key=value` is only for lines older builds wrote.
    let mut name_parts: Vec<&str> = Vec::new();
    if let Some(c) = comment {
        if is_hy2_uri && !c.contains("country=") && !c.contains("note=") {
            let decoded = percent_decode_userinfo(c);
            if !decoded.trim().is_empty() {
                name_parts.push(c);
            }
        } else {
            for kv in c.split_whitespace() {
                if let Some(v) = kv.strip_prefix("country=") {
                    country = v.to_string();
                } else if let Some(v) = kv.strip_prefix("note=") {
                    notes = v.to_string();
                } else {
                    name_parts.push(kv.trim_start_matches('#'));
                }
            }
        }
    }
    let name = if is_hy2_uri && name_parts.len() == 1 && comment == Some(name_parts[0]) {
        percent_decode_userinfo(name_parts[0])
    } else {
        name_parts.join(" ")
    };
    let mut capabilities = ProxyCapabilities::default();
    if kind == ProxyKind::Hy2 {
        capabilities.udp = true;
    }
    Some(ProxyEntry {
        proxy_chain_policy: Default::default(),
        provider_id: String::new(),
        credential_ref: String::new(),
        provider_options,
        capabilities,
        // ID assigned now so pre-save test snapshots key under the kept uuid.
        id: uuid::Uuid::new_v4().to_string(),
        name: if name.is_empty() {
            format_host_port(&host, port)
        } else {
            name
        },
        kind,
        host,
        port,
        username: user,
        password: pass,
        country,
        folder: String::new(),
        notes,
    })
}

/// Save many entries; returns the count actually persisted. An entry
/// identical to one already stored, or to one earlier in `entries`, is
/// skipped (`same_proxy`).
pub(in crate::space) fn bulk_save(entries: Vec<ProxyEntry>) -> Result<usize> {
    let entries = entries
        .into_iter()
        .map(|mut entry| {
            normalize_folder_metadata(&mut entry);
            entry
        })
        .collect::<Vec<_>>();
    for entry in &entries {
        entry.proxy_chain_policy.validate()?;
    }
    let mut store_data = load()?;
    let added = add_new(&mut store_data.proxies, entries);
    save(&store_data)?;
    Ok(added)
}

/// Appends each entry `proxies` has no identical copy of yet; returns how
/// many it appended.
fn add_new(proxies: &mut Vec<ProxyEntry>, entries: Vec<ProxyEntry>) -> usize {
    let mut added = 0usize;
    for mut e in entries {
        if proxies.iter().any(|x| x.same_proxy(&e)) {
            continue;
        }
        if e.id.is_empty() {
            e.id = uuid::Uuid::new_v4().to_string();
        }
        proxies.push(e);
        added += 1;
    }
    added
}

// ---- UDP probe (SOCKS5 UDP_ASSOCIATE; RFC 1928 §7) ----

/// The STUN address, resolved once. Testing a list of proxies asked DNS for
/// the same name on every one of them.
static STUN_ADDR: std::sync::OnceLock<(std::net::Ipv4Addr, u16)> = std::sync::OnceLock::new();

/// Resolve a public STUN server to IPv4 (probe target for the UDP relay).
async fn resolve_stun_ipv4() -> Result<(std::net::Ipv4Addr, u16)> {
    // The operator's own (#157): Google's and Cloudflare's are unreachable
    // from some networks. Resolved each time, so a changed setting applies at once.
    #[cfg(test)]
    let custom: Option<String> = if crate::store::has_test_root() {
        crate::settings::load().ok().and_then(|s| s.stun_server).filter(|h| !h.trim().is_empty())
    } else {
        None
    };
    #[cfg(not(test))]
    let custom = crate::settings::load().ok().and_then(|s| s.stun_server).filter(|h| !h.trim().is_empty());
    if let Some(raw) = custom {
        let (host, port) = parse_host_port(&raw, 3478).context("the STUN server in Settings is not a host[:port]")?;
        let addrs = tokio::net::lookup_host((host.as_str(), port))
            .await
            .with_context(|| format!("the STUN server in Settings ({host}) did not resolve"))?;
        for a in addrs {
            if let std::net::IpAddr::V4(v4) = a.ip() {
                return Ok((v4, a.port()));
            }
        }
        anyhow::bail!("the STUN server in Settings ({host}) has no IPv4 address");
    }
    if let Some(hit) = STUN_ADDR.get() {
        return Ok(*hit);
    }
    const HOSTS: &[&str] = &[
        "stun.l.google.com:19302",
        "stun1.l.google.com:19302",
        "stun.cloudflare.com:3478",
    ];
    for h in HOSTS {
        if let Ok(addrs) = tokio::net::lookup_host(*h).await {
            for a in addrs {
                if let std::net::IpAddr::V4(v4) = a.ip() {
                    let hit = (v4, a.port());
                    let _ = STUN_ADDR.set(hit);
                    return Ok(hit);
                }
            }
        }
    }
    anyhow::bail!("no STUN server resolved to IPv4")
}

/// Can THIS process send UDP at all? Answers the question the relay probe
/// cannot: a VPN or firewall that passes TCP and drops UDP — and some do it
/// per application, so the browser may be allowed where the launcher is not —
/// looks exactly like a proxy without a relay. One STUN request straight out.
pub async fn can_send_udp_directly() -> bool {
    use tokio::net::UdpSocket;
    use tokio::time::{timeout, Duration};
    let Ok((ip, port)) = resolve_stun_ipv4().await else {
        return false;
    };
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0").await else {
        return false;
    };
    let mut req = vec![0x00u8, 0x01, 0x00, 0x00, 0x21, 0x12, 0xA4, 0x42];
    req.extend_from_slice(&uuid::Uuid::new_v4().as_bytes()[..12]);
    if sock.send_to(&req, (ip, port)).await.is_err() {
        return false;
    }
    let mut buf = [0u8; 512];
    matches!(
        timeout(Duration::from_secs(4), sock.recv_from(&mut buf)).await,
        Ok(Ok((n, _))) if n >= 20
    )
}

pub async fn probe_udp(entry: &ProxyEntry) -> Result<u128> {
    tokio::time::timeout(TEST_DEADLINE, probe_udp_inner(entry))
        .await
        .map_err(|_| anyhow::anyhow!("the proxy did not finish the UDP exchange in time"))?
}

async fn probe_udp_inner(entry: &ProxyEntry) -> Result<u128> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpStream, UdpSocket};
    use tokio::time::{timeout, Duration, Instant};

    if matches!(entry.kind, ProxyKind::Hy2) {
        let (stun_ip, stun_port) = resolve_stun_ipv4().await?;
        return crate::proxy_chain::hysteria2::probe_udp_stun(
            entry,
            SocketAddr::new(stun_ip.into(), stun_port),
        )
        .await;
    }
    if !matches!(entry.kind, ProxyKind::Socks5) {
        anyhow::bail!("UDP probe only supported for SOCKS5 and Hysteria 2");
    }
    let started = Instant::now();
    let mut tcp = timeout(STEP_TIMEOUT, TcpStream::connect(entry.host_port()))
        .await
        .context("connect timeout")??;

    socks5_handshake(&mut tcp, entry).await?;

    // UDP_ASSOCIATE: cmd=0x03, ATYP=IPv4, addr=0.0.0.0, port=0
    tcp.write_all(&[0x05, 0x03, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
        .await?;
    let mut hdr = [0u8; 4];
    timeout(STEP_TIMEOUT, tcp.read_exact(&mut hdr))
        .await
        .context("no answer to UDP_ASSOCIATE")??;
    if hdr[1] != 0x00 {
        anyhow::bail!("the proxy refused UDP: {}", socks5_reply_text(hdr[1]));
    }
    // BND.ADDR says where to send, and a relay is free to answer it in any of
    // three forms. Only the public ones are worth believing: a proxy that
    // names 0.0.0.0, its own loopback or a LAN address is describing where it
    // listens on its own side of the world, not an address reachable from
    // here. Sending there went nowhere, the probe then sat out its wait, and
    // the proxy was reported as having no UDP relay. The control connection's
    // own peer is the one address we know we can reach it at.
    let peer = tcp.peer_addr()?;
    let reachable = |ip: std::net::IpAddr| match ip {
        std::net::IpAddr::V4(v4) => {
            !(v4.is_unspecified() || v4.is_loopback() || v4.is_private() || v4.is_link_local())
        }
        std::net::IpAddr::V6(v6) => !(v6.is_unspecified() || v6.is_loopback()),
    };
    async fn read_port(tcp: &mut TcpStream) -> Result<u16> {
        use tokio::io::AsyncReadExt;
        let mut p = [0u8; 2];
        tokio::time::timeout(STEP_TIMEOUT, tcp.read_exact(&mut p))
            .await
            .context("the UDP_ASSOCIATE reply stopped half-way")??;
        Ok(u16::from_be_bytes(p))
    }
    let bind_addr: SocketAddr = match hdr[3] {
        0x01 => {
            let mut ip = [0u8; 4];
            timeout(STEP_TIMEOUT, tcp.read_exact(&mut ip))
                .await
                .context("the UDP_ASSOCIATE reply stopped half-way")??;
            let port = read_port(&mut tcp).await?;
            let v4 = std::net::IpAddr::V4(std::net::Ipv4Addr::from(ip));
            SocketAddr::new(if reachable(v4) { v4 } else { peer.ip() }, port)
        }
        0x04 => {
            let mut ip = [0u8; 16];
            timeout(STEP_TIMEOUT, tcp.read_exact(&mut ip))
                .await
                .context("the UDP_ASSOCIATE reply stopped half-way")??;
            let port = read_port(&mut tcp).await?;
            let v6 = std::net::IpAddr::V6(std::net::Ipv6Addr::from(ip));
            SocketAddr::new(if reachable(v6) { v6 } else { peer.ip() }, port)
        }
        0x03 => {
            let mut len = [0u8; 1];
            timeout(STEP_TIMEOUT, tcp.read_exact(&mut len))
                .await
                .context("the UDP_ASSOCIATE reply stopped half-way")??;
            let mut name = vec![0u8; len[0] as usize];
            timeout(STEP_TIMEOUT, tcp.read_exact(&mut name))
                .await
                .context("the UDP_ASSOCIATE reply stopped half-way")??;
            let port = read_port(&mut tcp).await?;
            let name = String::from_utf8_lossy(&name).to_string();
            // Resolve what it named; if that leads nowhere, the peer.
            let resolved = timeout(STEP_TIMEOUT, tokio::net::lookup_host((name.as_str(), port)))
                .await
                .ok()
                .and_then(|r| r.ok())
                .and_then(|mut it| it.find(|a| reachable(a.ip())));
            resolved.unwrap_or_else(|| SocketAddr::new(peer.ip(), port))
        }
        other => anyhow::bail!("the proxy answered UDP_ASSOCIATE with address type {other:#x}"),
    };

    // Probe with STUN binding request (DNS-port-53 often blocked, STUN passes).
    let (stun_ip, stun_port) = resolve_stun_ipv4()
        .await
        .context("could not resolve a STUN server to probe UDP with")?;

    // Not connect(): a connected UDP socket accepts datagrams only from the
    // exact address it was pointed at, and a relay is free to answer from
    // another one — RFC 1928 names BND.ADDR as where to SEND, not as where
    // replies come from. Behind a VPN that rewrites source addresses this is
    // the difference between a working relay and a silent timeout.
    let udp = UdpSocket::bind(if bind_addr.is_ipv6() {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    })
    .await?;
    let mut pkt: Vec<u8> = Vec::with_capacity(32);
    // SOCKS5 UDP header: RSV(2)=0, FRAG=0, ATYP=IPv4, DST=<stun>, PORT.
    pkt.extend_from_slice(&[0, 0, 0, 0x01]);
    pkt.extend_from_slice(&stun_ip.octets());
    pkt.extend_from_slice(&stun_port.to_be_bytes());
    // STUN Binding Request (RFC 5389): type=0x0001, magic 0x2112A442, 12B txid.
    let mut stun = vec![0x00u8, 0x01, 0x00, 0x00, 0x21, 0x12, 0xA4, 0x42];
    stun.extend_from_slice(&uuid::Uuid::new_v4().as_bytes()[..12]);
    pkt.extend_from_slice(&stun);
    udp.send_to(&pkt, bind_addr)
        .await
        .with_context(|| format!("could not send UDP to the relay at {bind_addr}"))?;

    // A relay bound to this socket's source port answers only this socket, so
    // whatever arrives here is ours; the source is logged rather than trusted.
    //
    // Waited six seconds once. A relay that works answers in well under one,
    // so all that bought was six seconds of nothing on every proxy without
    // UDP — and an operator testing a list of them paid it per proxy. Now the
    // wait is short and a second datagram covers the one thing the long wait
    // was really protecting against: a single lost packet.
    let mut buf = vec![0u8; 1500];
    let first = timeout(Duration::from_millis(1200), udp.recv_from(&mut buf)).await;
    let (n, from) = match first {
        Ok(r) => r?,
        Err(_) => {
            udp.send_to(&pkt, bind_addr).await?;
            timeout(Duration::from_millis(1800), udp.recv_from(&mut buf))
                .await
                .context(
                    "no UDP came back. Either the proxy does not relay UDP, or this \
                     machine cannot send UDP out — a VPN or a firewall that passes \
                     TCP and drops UDP looks exactly like a proxy without it",
                )??
        }
    };
    if from != bind_addr {
        eprintln!("[launcher] UDP relay answered from {from}, associated at {bind_addr}");
    }
    if n < 20 {
        anyhow::bail!("UDP reply too short ({n} bytes)");
    }
    // RFC 1928: dropping TCP control tears down the relay; keep it alive.
    drop(tcp);
    Ok(started.elapsed().as_millis())
}

// ---- Geo lookup ----

#[derive(Debug, Clone, Serialize)]
pub struct GeoInfo {
    pub ip: String,
    pub country: String,
    /// ISO 3166-1 alpha-2.
    pub country_code: String,
    pub region: String,
    pub city: String,
    pub isp: String,
    pub timezone: String,
    pub latitude: f64,
    pub longitude: f64,
    pub provider: String,
}

/// Safe metadata about one fixed public Geo source. Never retain a response
/// body, request URL, proxy login or the underlying client's rendered error.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GeoProviderFailure {
    pub provider: String,
    pub phase: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
}

impl GeoProviderFailure {
    fn new(provider: &str, phase: &'static str) -> Self {
        Self {
            provider: geo_provider(provider).into(),
            phase,
            http_status: None,
        }
    }
}

impl std::fmt::Display for GeoProviderFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.provider, self.phase)?;
        if let Some(status) = self.http_status {
            write!(f, " (HTTP {status})")?;
        }
        Ok(())
    }
}

impl std::error::Error for GeoProviderFailure {}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GeoLookupError {
    pub failures: Vec<GeoProviderFailure>,
}

impl std::fmt::Display for GeoLookupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "every geo source failed")?;
        for failure in &self.failures {
            write!(f, "; {failure}")?;
        }
        Ok(())
    }
}

impl std::error::Error for GeoLookupError {}

fn geo_provider(provider: &str) -> &'static str {
    match provider {
        "custom" => CUSTOM_GEO,
        "ipapi.co" => "ipapi.co",
        "ipwho.is" => "ipwho.is",
        _ => "ip-api.com",
    }
}

fn geo_provider_url(provider: &str) -> &'static str {
    match geo_provider(provider) {
        "ipapi.co" => "https://ipapi.co/json/",
        "ipwho.is" => "https://ipwho.is/",
        _ => "http://ip-api.com/json/?fields=status,message,query,country,countryCode,regionName,city,isp,timezone,lat,lon",
    }
}

fn geo_request_failure(
    provider: &str,
    error: reqwest::Error,
    fallback: &'static str,
) -> GeoProviderFailure {
    use std::error::Error;
    let mut source: Option<&(dyn Error + 'static)> = Some(&error);
    let mut tls = false;
    while let Some(cause) = source {
        if cause.downcast_ref::<rustls::Error>().is_some() {
            tls = true;
            break;
        }
        source = cause.source();
    }
    let phase = if error.is_timeout() {
        "timeout"
    } else if tls {
        "tls"
    } else if error.is_connect() {
        "connect"
    } else if error.is_decode() {
        "json"
    } else if error.is_body() {
        "response_body"
    } else if error.is_redirect() {
        "redirect"
    } else {
        fallback
    };
    GeoProviderFailure::new(provider, phase)
}

// ---- Change IP (#162) ----

/// Each proxy's change-IP link, by proxy id, on this computer only: not in the
/// proxy itself, so a team's copy never carries the token and GET /proxies
/// never shows it.
fn rotation_path() -> Result<PathBuf> {
    Ok(store::config_root()?.join("proxy-rotation.json"))
}

fn rotation_load() -> std::collections::BTreeMap<String, String> {
    rotation_path()
        .ok()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|b| serde_json::from_str(&b).ok())
        .unwrap_or_default()
}

/// The proxies that have a change-IP link.
pub fn rotation_ids() -> Vec<String> {
    rotation_load().into_keys().collect()
}

pub fn rotation_get(id: &str) -> Option<String> {
    rotation_load().remove(id)
}

/// Sets `id`'s link, or clears it when `url` is empty. Only http(s).
pub fn rotation_set(id: &str, url: Option<&str>) -> Result<()> {
    let mut all = rotation_load();
    match url.map(str::trim).filter(|u| !u.is_empty()) {
        Some(u) => {
            let parsed = reqwest::Url::parse(u).context("the change-IP link is not a link")?;
            anyhow::ensure!(matches!(parsed.scheme(), "http" | "https"), "the change-IP link must start with http:// or https://");
            all.insert(id.to_string(), u.to_string());
        }
        None => {
            all.remove(id);
        }
    }
    let path = rotation_path()?;
    fs::write(&path, serde_json::to_string_pretty(&all)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// What a change of IP came to.
#[derive(Debug, Clone, Serialize)]
pub struct ChangeIp {
    /// The exit before, from the last test; None when never tested.
    pub before: Option<String>,
    /// The exit read after the provider's answer; None when no read worked.
    pub after: Option<GeoInfo>,
    pub changed: bool,
}

/// Opens the provider's change-IP `url`, then reads the exit until it differs
/// from `before`, for up to ~25 s: rotation finishes on the provider's side a
/// little after it answers. A refusal is reported, not retried — rotation is
/// rate-limited.
pub(in crate::space) async fn change_ip(entry: &ProxyEntry, url: &str, before: Option<String>) -> Result<ChangeIp> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .connect_timeout(std::time::Duration::from_secs(8))
        .no_proxy()
        .build()?;
    let resp = client.get(url).send().await.context("the change-IP link did not answer")?;
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let said: String = body.trim().chars().take(200).collect();
        if said.is_empty() {
            anyhow::bail!("the provider refused ({status})");
        }
        anyhow::bail!("the provider refused ({status}): {said}");
    }
    let mut after = None;
    for _ in 0..8 {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        if let Ok(geo) = geo_check(entry, None).await {
            let moved = before.as_deref().map_or(true, |b| b != geo.ip);
            after = Some(geo);
            if moved {
                break;
            }
        }
    }
    let changed = match (&before, &after) {
        (Some(b), Some(a)) => b != &a.ip,
        (None, Some(_)) => true,
        _ => false,
    };
    Ok(ChangeIp { before, after, changed })
}

/// `entry` as a reqwest proxy; SOCKS5 resolves names on the proxy (`socks5h`).
pub(in crate::space) fn reqwest_proxy(entry: &ProxyEntry) -> Result<reqwest::Proxy> {
    let scheme = match entry.kind {
        ProxyKind::Socks5 => "socks5h",
        ProxyKind::Http => "http",
        ProxyKind::Https => "https",
        ProxyKind::Hy2 => anyhow::bail!("Hysteria 2 proxies must use a local loopback tunnel"),
    };
    let host_port = entry.host_port();
    let proxy_url = if entry.username.is_empty() && entry.password.is_empty() {
        format!("{scheme}://{host_port}")
    } else {
        format!(
            "{scheme}://{}:{}@{host_port}",
            percent_encode_userinfo(&entry.username),
            percent_encode_userinfo(&entry.password),
        )
    };
    reqwest::Proxy::all(&proxy_url).context("bad proxy URL")
}

/// Bind a local loopback SOCKS5 tunnel if `entry` is Hysteria 2 so `reqwest`
/// can traverse it transparently. Keep the returned `Tunnel` alive until done.
pub(in crate::space) async fn prepare_reqwest_proxy(
    entry: &ProxyEntry,
) -> Result<(reqwest::Proxy, Option<crate::proxy_chain::tunnel::Tunnel>)> {
    if entry.kind == ProxyKind::Hy2 {
        let hop = crate::proxy_chain::connector::ProxyHop::from_entry(entry)?;
        let tunnel = crate::proxy_chain::tunnel::Tunnel::bind_hy2(hop, None).await?;
        let proxy = reqwest::Proxy::all(&format!("socks5h://127.0.0.1:{}", tunnel.addr().port()))
            .context("bad proxy URL")?;
        Ok((proxy, Some(tunnel)))
    } else {
        Ok((reqwest_proxy(entry)?, None))
    }
}

fn tunnel_entry(entry: &ProxyEntry, port: u16) -> ProxyEntry {
    ProxyEntry {
        kind: ProxyKind::Socks5,
        host: "127.0.0.1".into(),
        port,
        username: String::new(),
        password: String::new(),
        ..entry.clone()
    }
}

/// Probe IP/country the world sees when traffic exits the proxy.
pub async fn geo_check(entry: &ProxyEntry, provider_override: Option<String>) -> Result<GeoInfo> {
    geo_check_via(Some(entry), provider_override).await
}

/// Every provider we know, chosen provider first. ip-api is plain HTTP on the
/// free tier, and a proxy that refuses port 80 or rewrites HTTP fails on it
/// alone — the other two are HTTPS, so the chain gets an answer anyway.
/// Prefer ipwho.is ahead of ipapi.co in fallback order because ipapi.co
/// frequently rate-limits residential proxy exits with HTTP 429.
fn provider_chain(chosen: &str) -> Vec<String> {
    let all = ["ip-api.com", "ipwho.is", "ipapi.co"];
    let chosen = geo_provider(chosen);
    let mut out = Vec::new();
    // The operator's own service goes first (#157); the built-in ones stay behind it.
    if custom_geo_url().is_some() {
        out.push(CUSTOM_GEO.to_string());
    }
    if chosen != CUSTOM_GEO {
        out.push(chosen.to_string());
    }
    out.extend(all.iter().filter(|p| **p != chosen).map(|p| p.to_string()));
    out
}

/// The provider name of the geo service set in Settings.
const CUSTOM_GEO: &str = "custom";

/// The geo service set in Settings (#157), when it is an http(s) URL.
fn custom_geo_url() -> Option<String> {
    #[cfg(test)]
    if !crate::store::has_test_root() {
        return None;
    }
    let raw = crate::settings::load().ok()?.geo_custom_url?;
    let url = reqwest::Url::parse(raw.trim()).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.to_string())
}

/// A geo answer in whatever shape a service gives it: the usual JSON field
/// names (ip-api, ipapi, ipwho, ipinfo and the like, also under `data`), or a
/// bare address as plain text.
fn parse_any_geo(text: &str, provider: &str) -> Result<GeoInfo> {
    let trimmed = text.trim();
    let Ok(root) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        let ip: std::net::IpAddr = trimmed.parse().map_err(|_| anyhow::anyhow!("{provider}: answered neither JSON nor an IP address"))?;
        return Ok(GeoInfo { ip: ip.to_string(), country: String::new(), country_code: String::new(), region: String::new(), city: String::new(), isp: String::new(), timezone: String::new(), latitude: 0.0, longitude: 0.0, provider: provider.to_string() });
    };
    let v = root.get("data").filter(|d| d.is_object()).unwrap_or(&root);
    let s = |keys: &[&str]| -> String {
        keys.iter().find_map(|k| v.get(*k).and_then(|x| x.as_str()).filter(|x| !x.is_empty())).unwrap_or("").to_string()
    };
    let f = |keys: &[&str]| -> f64 {
        keys.iter().find_map(|k| v.get(*k).and_then(|x| x.as_f64().or_else(|| x.as_str().and_then(|t| t.parse().ok())))).unwrap_or(0.0)
    };
    let mut code = s(&["country_code", "countryCode", "country_iso", "countryIso"]);
    let mut country = s(&["country_name", "countryName", "country"]);
    if code.is_empty() && country.len() == 2 {
        code = country.to_ascii_uppercase();
        country.clear();
    }
    let (mut latitude, mut longitude) = (f(&["latitude", "lat"]), f(&["longitude", "lon", "lng"]));
    if let Some((a, b)) = v.get("loc").and_then(|x| x.as_str()).and_then(|l| l.split_once(',')) {
        latitude = a.trim().parse().unwrap_or(latitude);
        longitude = b.trim().parse().unwrap_or(longitude);
    }
    let timezone = v.get("timezone").and_then(|t| t.as_str().map(str::to_string).or_else(|| t.get("id").and_then(|x| x.as_str()).map(str::to_string)))
        .unwrap_or_else(|| s(&["time_zone"]));
    let mut isp = s(&["isp", "org", "organization", "asn_org"]);
    if isp.is_empty() {
        isp = v.get("connection").and_then(|c| c.get("isp")).and_then(|x| x.as_str()).unwrap_or("").to_string();
    }
    Ok(GeoInfo {
        ip: s(&["ip", "query", "ip_address", "ipAddress", "origin", "clientIp"]),
        country,
        country_code: code,
        region: s(&["region", "regionName", "region_name", "province", "state"]),
        city: s(&["city"]),
        isp,
        timezone,
        latitude,
        longitude,
        provider: provider.to_string(),
    })
}

/// Prepared two-hop residential routes can spend several seconds on a hung Geo
/// provider. Cap each provider attempt separately so one unresponsive Geo
/// service never starves the HTTPS fallbacks.
const GEO_PREPARED_TOTAL_BUDGET: std::time::Duration = std::time::Duration::from_secs(20);
const GEO_PREPARED_PROVIDER_BUDGET: std::time::Duration = std::time::Duration::from_secs(8);
const GEO_PREPARED_HEDGE_DELAY: std::time::Duration = std::time::Duration::from_millis(1250);

/// Verify Geo over the prepared relay with hedged concurrent fallback:
/// the configured provider always starts first, and if it returns a non-auth
/// failure or stalls past `GEO_PREPARED_HEDGE_DELAY` the next provider joins
/// concurrently. Returns `(GeoInfo, connect_ms)` where `connect_ms` is the
/// proxy connect/handshake RTT of the winning attempt alone.
pub(crate) async fn geo_check_prepared(
    entry: &ProxyEntry,
    tunnel: &crate::proxy_chain::tunnel::Tunnel,
) -> Result<(GeoInfo, u128)> {
    let chosen = settings::load()
        .ok()
        .and_then(|s| s.geo_checker)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "ip-api.com".into());
    geo_check_prepared_with_ms(entry, &chosen, Some(tunnel)).await
}

#[cfg(test)]
async fn geo_check_prepared_for(
    entry: &ProxyEntry,
    chosen: &str,
    tunnel: Option<&crate::proxy_chain::tunnel::Tunnel>,
) -> Result<GeoInfo> {
    geo_check_prepared_with_ms(entry, chosen, tunnel)
        .await
        .map(|(info, _)| info)
}

async fn geo_check_prepared_with_ms(
    entry: &ProxyEntry,
    chosen: &str,
    tunnel: Option<&crate::proxy_chain::tunnel::Tunnel>,
) -> Result<(GeoInfo, u128)> {
    use futures_util::{stream::FuturesUnordered, StreamExt};
    use tokio::time::{timeout_at, Instant};

    let providers = provider_chain(chosen);
    let deadline = Instant::now() + GEO_PREPARED_TOTAL_BUDGET;
    let mut failures = Vec::new();
    let mut pending = FuturesUnordered::new();
    let mut next_idx = 0usize;

    let spawn_next = |pending: &mut FuturesUnordered<_>, idx: &mut usize| -> bool {
        let Some(provider) = providers.get(*idx).cloned() else {
            return false;
        };
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        *idx += 1;
        let remaining = deadline.saturating_duration_since(now);
        let provider_budget = remaining.min(GEO_PREPARED_PROVIDER_BUDGET);
        let provider_deadline = now + provider_budget;
        pending.push(async move {
            let result = timeout_at(
                provider_deadline,
                geo_check_prepared_one(entry, &provider, provider_budget),
            )
            .await
            .unwrap_or_else(|_| Err(GeoProviderFailure::new(&provider, "timeout").into()));
            (provider, result)
        });
        true
    };

    spawn_next(&mut pending, &mut next_idx);
    let hedge = tokio::time::sleep(GEO_PREPARED_HEDGE_DELAY);
    tokio::pin!(hedge);

    loop {
        if pending.is_empty() && next_idx >= providers.len() {
            break;
        }
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        tokio::select! {
            biased;
            Some((provider, result)) = pending.next(), if !pending.is_empty() => {
                match result {
                    Ok((info, connect_ms)) => return Ok((info, connect_ms)),
                    Err(error) => {
                        if let Some(error) = tunnel
                            .and_then(|tunnel| tunnel.last_error())
                            .filter(|error| {
                                matches!(
                                    error.code,
                                    "proxy_chain_profile_auth_failed" | "system_proxy_auth_failed"
                                )
                            })
                        {
                            return Err(error.into());
                        }
                        if let Some(error) = error.downcast_ref::<crate::proxy_chain::error::ChainError>() {
                            if matches!(
                                error.code,
                                "proxy_chain_profile_auth_failed" | "system_proxy_auth_failed"
                            ) {
                                return Err(error.clone().into());
                            }
                            let phase = match error.code {
                                "system_proxy_timeout" => "timeout",
                                "system_proxy_tls_failed" | "system_proxy_tls_timeout" => "tls",
                                "system_proxy_protocol_error" | "system_proxy_connect_refused" => {
                                    "proxy_protocol"
                                }
                                _ => "connect",
                            };
                            failures.push(GeoProviderFailure::new(&provider, phase));
                        } else {
                            let failure = error
                                .downcast::<GeoProviderFailure>()
                                .unwrap_or_else(|_| GeoProviderFailure::new(&provider, "request"));
                            let authentication_refused = failure.http_status == Some(407);
                            failures.push(failure);
                            if authentication_refused {
                                break;
                            }
                        }
                        // Launch the next provider right away on a non-auth failure
                        // instead of waiting out the remaining hedge timer.
                        if spawn_next(&mut pending, &mut next_idx) {
                            hedge.as_mut().reset(Instant::now() + GEO_PREPARED_HEDGE_DELAY);
                        }
                    }
                }
            }
            _ = &mut hedge, if next_idx < providers.len() => {
                if spawn_next(&mut pending, &mut next_idx) {
                    hedge.as_mut().reset(Instant::now() + GEO_PREPARED_HEDGE_DELAY);
                } else {
                    break;
                }
            }
            _ = tokio::time::sleep_until(deadline) => {
                break;
            }
        }
    }
    Err(GeoLookupError { failures }.into())
}

struct GeoConnectionTask(tokio::task::JoinHandle<()>);
impl Drop for GeoConnectionTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Speak the same proxy handshake as browser traffic before issuing Geo on
/// that connected stream. A parsed proxy refusal must not become a provider
/// outage in an HTTP client's erased SOCKS error.
async fn geo_check_prepared_one(
    entry: &ProxyEntry,
    provider: &str,
    budget: std::time::Duration,
) -> Result<(GeoInfo, u128)> {
    use crate::proxy_chain::{
        connector::{self, ProxyHop, Target},
        tls,
    };
    use http_body_util::{BodyExt, Empty};
    use hyper::{body::Bytes, Request};
    use hyper_util::rt::TokioIo;

    let provider = geo_provider(provider);
    let custom = (provider == CUSTOM_GEO).then(custom_geo_url).flatten();
    let raw_url = custom.as_deref().unwrap_or_else(|| geo_provider_url(provider));
    let failed = |phase| GeoProviderFailure::new(provider, phase);
    let url = url::Url::parse(raw_url).map_err(|_| failed("configuration"))?;
    let host = url.host_str().ok_or_else(|| failed("configuration"))?;
    let target = Target::new(
        host,
        url.port_or_known_default()
            .ok_or_else(|| failed("configuration"))?,
    )?;
    let hop = ProxyHop::from_entry(entry)?;
    let connect_start = std::time::Instant::now();
    let mut stream = connector::connect_with_timeout(&hop, &target, budget)
        .await
        .map_err(|mut error| {
            if error.code == "system_proxy_auth_failed" {
                error.code = "proxy_chain_profile_auth_failed";
                error.layer = "profile";
            }
            error
        })?;
    let connect_ms = connect_start.elapsed().as_millis();
    if url.scheme() == "https" {
        let name =
            rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|_| failed("tls"))?;
        stream = Box::new(
            tokio_rustls::TlsConnector::from(tls::client()?)
                .connect(name, stream)
                .await
                .map_err(|_| failed("tls"))?,
        );
    }
    let (mut sender, connection) = hyper::client::conn::http1::Builder::new()
        .max_buf_size(16 * 1024)
        .handshake::<_, Empty<Bytes>>(TokioIo::new(stream))
        .await
        .map_err(|_| failed("request"))?;
    let _connection = GeoConnectionTask(tokio::spawn(async move {
        let _ = connection.await;
    }));
    let mut path = url.path().to_owned();
    if let Some(query) = url.query() {
        path.push('?');
        path.push_str(query);
    }
    let request = Request::builder()
        .method("GET")
        .uri(path)
        .header("Host", host)
        .header("Connection", "close")
        .body(Empty::<Bytes>::new())
        .map_err(|_| failed("configuration"))?;
    let response = sender
        .send_request(request)
        .await
        .map_err(|_| failed("request"))?;
    if !response.status().is_success() {
        return Err(GeoProviderFailure {
            provider: provider.into(),
            phase: "http_status",
            http_status: Some(response.status().as_u16()),
        }
        .into());
    }
    let mut body = response.into_body();
    let mut bytes = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| failed("response_body"))?;
        if let Some(data) = frame.data_ref() {
            if bytes.len().saturating_add(data.len()) > 64 * 1024 {
                return Err(failed("response_body").into());
            }
            bytes.extend_from_slice(data);
        }
    }
    if custom.is_some() {
        let text = String::from_utf8_lossy(&bytes);
        let info = parse_any_geo(&text, provider).map_err(|_| failed("json"))?;
        if info.ip.trim().is_empty() {
            return Err(failed("json").into());
        }
        return Ok((info, connect_ms));
    }
    let body = serde_json::from_slice(&bytes).map_err(|_| failed("json"))?;
    Ok((parse_geo_response(provider, body)?, connect_ms))
}

/// Probe geo through `entry` if Some, else direct. Tries the chosen provider,
/// then the others; the error carries what each one said.
pub async fn geo_check_via(
    entry: Option<&ProxyEntry>,
    provider_override: Option<String>,
) -> Result<GeoInfo> {
    let hy2_tunnel = match entry {
        Some(e) if e.kind == ProxyKind::Hy2 => {
            let hop = crate::proxy_chain::connector::ProxyHop::from_entry(e)?;
            Some(crate::proxy_chain::tunnel::Tunnel::bind_hy2(hop, None).await?)
        }
        _ => None,
    };
    let mapped_entry = match (entry, hy2_tunnel.as_ref()) {
        (Some(e), Some(t)) => Some(tunnel_entry(e, t.addr().port())),
        (Some(e), None)
            if matches!(e.kind, ProxyKind::Socks5 | ProxyKind::Http)
                && e.host.parse::<std::net::IpAddr>().is_err()
                && !crate::proxy_chain::resolve::is_local_or_synthetic_host(&e.host) =>
        {
            let chosen_addr = match crate::proxy_chain::resolve::preferred_addr(&e.host, e.port) {
                Some(addr) => Some(addr),
                None => crate::proxy_chain::resolve::resolve_proxy_host(
                    &e.host,
                    e.port,
                    std::time::Duration::from_secs(2),
                )
                .await
                .ok()
                .and_then(|addrs| {
                    addrs
                        .into_iter()
                        .find(|a| !crate::proxy_chain::resolve::is_fake_ip(a.ip()))
                }),
            };
            chosen_addr.map(|addr| {
                let mut cloned = e.clone();
                cloned.host = addr.ip().to_string();
                cloned
            })
        }
        _ => None,
    };
    let effective_entry = mapped_entry.as_ref().or(entry);
    let chosen = provider_override
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            settings::load()
                .ok()
                .and_then(|s| s.geo_checker)
                .unwrap_or_else(|| "ip-api.com".into())
        });

    // One provider at a time, each with its own timeout, cost up to three
    // timeouts in a row — half a minute of waiting before the test could even
    // say "no IP". The chosen one still goes first and still wins on a tie,
    // but if it has not answered shortly the next joins it rather than
    // replacing it, and the first good answer ends the race.
    use futures_util::{stream::FuturesUnordered, StreamExt};

    let chain = provider_chain(&chosen);
    let mut pending = FuturesUnordered::new();
    let mut next = 0usize;
    let mut failures = Vec::new();
    let mut stagger = tokio::time::interval(std::time::Duration::from_millis(900));

    let res = loop {
        tokio::select! {
            biased;

            // A provider answered.
            Some((provider, res)) = pending.next(), if !pending.is_empty() => {
                match res {
                    Ok(info) => {
                        if !failures.is_empty() {
                            eprintln!(
                                "[launcher] geo: {provider} answered after {} failed: {}",
                                failures.len(), failures.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")
                            );
                        }
                        break Ok(info);
                    }
                    Err(e) => {
                        let e: GeoProviderFailure = e;
                        // A parsed proxy authentication refusal is final for
                        // this route, rather than a location-provider outage.
                        // Dropping the race also cancels already pending work.
                        let authentication_refused=effective_entry.is_some()&&e.http_status==Some(407);
                        failures.push(e);
                        if authentication_refused {break Err(GeoLookupError{failures}.into());}
                    },
                }
                if pending.is_empty() && next >= chain.len() {
                    break Err(GeoLookupError { failures }.into());
                }
            }

            // Nothing yet: bring the next provider in alongside.
            _ = stagger.tick(), if next < chain.len() => {
                let provider = chain[next].clone();
                next += 1;
                pending.push(async move {
                    let r = geo_check_one(effective_entry, &provider).await;
                    (provider, r)
                });
            }

            else => break Err(GeoLookupError { failures }.into()),
        }
    };
    drop(pending);
    if let Some(tunnel) = hy2_tunnel {
        tunnel.shutdown().await;
    }
    res
}

async fn geo_check_one(
    entry: Option<&ProxyEntry>,
    provider: &str,
) -> std::result::Result<GeoInfo, GeoProviderFailure> {
    let provider = geo_provider(provider);
    let custom = (provider == CUSTOM_GEO).then(custom_geo_url).flatten();
    let url = custom.as_deref().unwrap_or_else(|| geo_provider_url(provider));

    // Short on purpose: three of these can be in the air at once and the
    // operator is waiting on all of them. A service that has not answered in
    // this long is not the one that will give the address first.
    let mut builder = reqwest::Client::builder()
        .timeout(STEP_TIMEOUT)
        .connect_timeout(std::time::Duration::from_secs(4));
    if let Some(entry) = entry {
        let proxy = reqwest_proxy(entry)
            .map_err(|_| GeoProviderFailure::new(provider, "configuration"))?;
        builder = builder.proxy(proxy);
    } else {
        // Direct check: bypass any system proxy.
        builder = builder.no_proxy();
    }
    let client = builder
        .build()
        .map_err(|_| GeoProviderFailure::new(provider, "configuration"))?;

    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| geo_request_failure(provider, error, "request"))?;
    if !response.status().is_success() {
        return Err(GeoProviderFailure {
            provider: provider.into(),
            phase: "http_status",
            http_status: Some(response.status().as_u16()),
        });
    }
    if custom.is_some() {
        let text = response
            .text()
            .await
            .map_err(|error| geo_request_failure(provider, error, "response_body"))?;
        let info = parse_any_geo(&text, provider)
            .map_err(|_| GeoProviderFailure::new(provider, "json"))?;
        if info.ip.trim().is_empty() {
            return Err(GeoProviderFailure::new(provider, "json"));
        }
        return Ok(info);
    }
    let body: serde_json::Value = response
        .json()
        .await
        .map_err(|error| geo_request_failure(provider, error, "json"))?;
    parse_geo_response(provider, body)
}

fn parse_geo_response(
    provider: &str,
    body: serde_json::Value,
) -> std::result::Result<GeoInfo, GeoProviderFailure> {
    let s = |v: &serde_json::Value, k: &str| {
        v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
    };
    let f = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
    // A provider over its quota answers 200 with an error object. Parsed as a
    // success that gave no fields, it fell through as "no location" and the
    // chain stopped trying — the profile then launched on the host's clock.
    if body.get("error").and_then(|v| v.as_bool()) == Some(true)
        || body.get("success").and_then(|v| v.as_bool()) == Some(false)
    {
        return Err(GeoProviderFailure::new(provider, "provider_refused"));
    }

    let info = match provider {
        "ip-api.com" => {
            if s(&body, "status") == "fail" {
                return Err(GeoProviderFailure::new(provider, "provider_refused"));
            }
            GeoInfo {
                ip: s(&body, "query"),
                country: s(&body, "country"),
                country_code: s(&body, "countryCode"),
                region: s(&body, "regionName"),
                city: s(&body, "city"),
                isp: s(&body, "isp"),
                timezone: s(&body, "timezone"),
                latitude: f(&body, "lat"),
                longitude: f(&body, "lon"),
                provider: provider.to_string(),
            }
        }
        "ipapi.co" => GeoInfo {
            ip: s(&body, "ip"),
            country: s(&body, "country_name"),
            country_code: s(&body, "country_code"),
            region: s(&body, "region"),
            city: s(&body, "city"),
            isp: s(&body, "org"),
            timezone: s(&body, "timezone"),
            latitude: f(&body, "latitude"),
            longitude: f(&body, "longitude"),
            provider: provider.to_string(),
        },
        "ipwho.is" => GeoInfo {
            ip: s(&body, "ip"),
            country: s(&body, "country"),
            country_code: s(&body, "country_code"),
            region: s(&body, "region"),
            city: s(&body, "city"),
            isp: body
                .get("connection")
                .and_then(|c| c.get("isp"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            timezone: body
                .get("timezone")
                .and_then(|t| t.get("id"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            latitude: f(&body, "latitude"),
            longitude: f(&body, "longitude"),
            provider: provider.to_string(),
        },
        _ => GeoInfo {
            ip: s(&body, "query"),
            country: s(&body, "country"),
            country_code: s(&body, "countryCode"),
            region: String::new(),
            city: String::new(),
            isp: String::new(),
            timezone: String::new(),
            latitude: 0.0,
            longitude: 0.0,
            provider: provider.to_string(),
        },
    };
    // Every provider names the address it saw. Without one there is nothing to
    // trust in the rest of the object, so the next provider gets a turn.
    if info.ip.parse::<std::net::IpAddr>().is_err() {
        return Err(GeoProviderFailure::new(provider, "invalid_ip"));
    }
    Ok(info)
}

/// Map ISO-3166 alpha-2 to BCP-47 locale (coarse).
pub fn country_to_locale(cc: &str) -> &'static str {
    match cc.to_ascii_uppercase().as_str() {
        "US" => "en-US",
        "GB" | "UK" => "en-GB",
        "CA" => "en-CA",
        "AU" => "en-AU",
        "NZ" => "en-NZ",
        "IE" => "en-IE",
        "ZA" => "en-ZA",
        "IN" => "en-IN",
        "DE" => "de-DE",
        "AT" => "de-AT",
        "CH" => "de-CH",
        "FR" => "fr-FR",
        "BE" => "fr-BE",
        "ES" => "es-ES",
        "MX" => "es-MX",
        "AR" => "es-AR",
        "CO" => "es-CO",
        "CL" => "es-CL",
        "IT" => "it-IT",
        "NL" => "nl-NL",
        "PL" => "pl-PL",
        "BR" => "pt-BR",
        "PT" => "pt-PT",
        "RO" => "ro-RO",
        "RU" => "ru-RU",
        "BY" => "be-BY",
        "UA" => "uk-UA",
        "TR" => "tr-TR",
        "GR" => "el-GR",
        "CZ" => "cs-CZ",
        "SK" => "sk-SK",
        "HU" => "hu-HU",
        "SE" => "sv-SE",
        "FI" => "fi-FI",
        "NO" => "nb-NO",
        "DK" => "da-DK",
        "BG" => "bg-BG",
        "HR" => "hr-HR",
        "SI" => "sl-SI",
        "RS" => "sr-RS",
        "IL" => "he-IL",
        "SA" | "AE" | "EG" => "ar-SA",
        "ID" => "id-ID",
        "MY" => "ms-MY",
        "PH" => "fil-PH",
        "VN" => "vi-VN",
        "TH" => "th-TH",
        "CN" => "zh-CN",
        "HK" => "zh-HK",
        "TW" => "zh-TW",
        "JP" => "ja-JP",
        "KR" => "ko-KR",
        _ => "en-US",
    }
}

// ---- Test history ----

/// Owned form of a safe chain error, so old and new history can be read back.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainTestError {
    pub code: String,
    pub layer: String,
    pub message: String,
    /// Only this observation's verified route can supply this evidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_ready: Option<bool>,
}

impl From<crate::proxy_chain::error::ChainError> for ChainTestError {
    fn from(error: crate::proxy_chain::error::ChainError) -> Self {
        Self {
            code: error.code.into(),
            layer: error.layer.into(),
            message: error.message,
            route_ready: None,
        }
    }
}

/// One observation of a proxy's exit state; same-IP consecutive entries collapse.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContentVerification {
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_hop_error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub udp_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chain_error: Option<ChainTestError>,
    pub first_seen: String,
    pub last_seen: String,
    pub ip: String,
    pub country_code: String,
    pub country: String,
    pub region: String,
    pub city: String,
    pub isp: String,
    pub timezone: String,
    pub latitude: f64,
    pub longitude: f64,
    pub tcp_ms: Option<u128>,
    pub udp_ms: Option<u128>,
    pub udp_error: Option<String>,
    /// Why there is no geo on this snapshot. Without it a failed probe reads
    /// as "no country", and the profile quietly launches on the host's clock.
    #[serde(default)]
    pub geo_error: Option<String>,
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<ContentVerification>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct HistoryStore {
    #[serde(default)]
    by_proxy: HashMap<String, Vec<TestSnapshot>>,
}

fn history_path() -> Result<PathBuf> {
    Ok(store::config_root()?.join("proxies-history.json"))
}

/// The test history, held in memory behind one lock.
///
/// It used to be read from disk, parsed whole and written back on every
/// touch. Opening the Proxies page asks for the last test of every row at
/// once, and a bulk test writes from five tasks at a time, so the file was
/// parsed dozens of times a second — and two tests finishing together each
/// wrote back the copy they had read, so one of them simply vanished. That
/// is how a proxy that had just failed could keep showing its old green
/// result.
static HISTORY: std::sync::Mutex<Option<HistoryStore>> = std::sync::Mutex::new(None);

/// Runs `f` against the one in-memory copy, loading it the first time.
fn with_history<T>(f: impl FnOnce(&mut HistoryStore) -> Result<(T, bool)>) -> Result<T> {
    let mut guard = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
    let mut pruned = false;
    if guard.is_none() {
        let path = history_path()?;
        let mut loaded: HistoryStore = if path.exists() {
            serde_json::from_str(&fs::read_to_string(&path)?).unwrap_or_default()
        } else {
            HistoryStore::default()
        };
        // Results belonging to proxies that are gone. They were parsed on
        // every call and were never going to be shown again — on this
        // machine 228 of the 270 keys, most of a 170 KB file. Pruned only
        // when the proxy list could actually be read, so a list that fails
        // to load never passes for "no proxies" and takes real history with
        // it.
        if let Ok(known) = load() {
            let live: std::collections::HashSet<String> =
                known.proxies.iter().map(|p| p.id.clone()).collect();
            let before = loaded.by_proxy.len();
            loaded.by_proxy.retain(|id, _| live.contains(id));
            pruned = loaded.by_proxy.len() != before;
        }
        *guard = Some(loaded);
    }
    let store = guard.as_mut().expect("just loaded");
    let (out, dirty) = f(store)?;
    if dirty || pruned {
        // To the side and renamed in: a crash mid-write leaves the old file,
        // not half of a new one.
        let path = history_path()?;
        let body = serde_json::to_string_pretty(store)?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, body)?;
        fs::rename(&tmp, &path)?;
    }
    Ok(out)
}

/// Persist a test result; same-IP entries collapse, capped at 50 per proxy.
fn record_test(proxy_id: &str, mut snap: TestSnapshot) -> Result<TestSnapshot> {
    if proxy_id.is_empty() {
        if snap.first_seen.is_empty() {
            snap.first_seen = snap.last_seen.clone();
        }
        return Ok(snap);
    }
    with_history(|hs| {
        Ok((
            keep_test(hs.by_proxy.entry(proxy_id.into()).or_default(), snap),
            true,
        ))
    })
}

/// Add a result to one proxy's history; answers it as kept.
pub(in crate::space) fn keep_test(
    entries: &mut Vec<TestSnapshot>,
    mut snap: TestSnapshot,
) -> TestSnapshot {
    // Same address as last time: one entry for the whole stay, kept at
    // the newest reading. Everything the test just measured is written,
    // not only the latency — the location, the operator and the source
    // used to stay as they were first seen, so a proxy that had moved
    // went on claiming its old city.
    if let Some(last) = entries.last_mut() {
        if !snap.ip.is_empty()
            && last.ip == snap.ip
            && last.transport == snap.transport
            && last.route == snap.route
        {
            snap.first_seen = last.first_seen.clone();
            *last = snap.clone();
            return snap;
        }
    }
    if snap.first_seen.is_empty() {
        snap.first_seen = snap.last_seen.clone();
    }
    entries.push(snap.clone());
    if entries.len() > 50 {
        let drop = entries.len() - 50;
        entries.drain(..drop);
    }
    snap
}

pub(in crate::space) fn history(proxy_id: &str) -> Result<Vec<TestSnapshot>> {
    with_history(|hs| {
        Ok((
            hs.by_proxy.get(proxy_id).cloned().unwrap_or_default(),
            false,
        ))
    })
}

pub(in crate::space) fn latest_test(proxy_id: &str) -> Option<TestSnapshot> {
    with_history(|hs| {
        Ok((
            hs.by_proxy.get(proxy_id).and_then(|v| v.last().cloned()),
            false,
        ))
    })
    .ok()
    .flatten()
}

fn unix_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("@{s}")
}

#[derive(Clone, Debug, Deserialize)]
pub struct TestRouteOverride {
    pub route: crate::tnbproxy::Route,
    #[serde(default)]
    pub first_hop_proxy_id: Option<String>,
}

/// Run TCP + UDP + geo, persist into history, auto-fill country tag.
pub(in crate::space) async fn full_test(entry: &ProxyEntry) -> Result<TestSnapshot> {
    full_test_with_route(entry, None).await
}

/// Run TCP + UDP + geo under an explicit extraction/preview route override.
pub(in crate::space) async fn full_test_with_route(
    entry: &ProxyEntry,
    route_override: Option<&TestRouteOverride>,
) -> Result<TestSnapshot> {
    let recorded = record_test(&entry.id, measure_with_route(entry, route_override).await)?;

    // Backfill empty country tag on the stored entry.
    if !recorded.country_code.is_empty() {
        let mut store_data = load()?;
        if let Some(p) = store_data.proxies.iter_mut().find(|p| p.id == entry.id) {
            if p.country.is_empty() || p.country == "—" {
                p.country = recorded.country_code.clone();
                save(&store_data)?;
            }
        }
    }

    Ok(recorded)
}

/// Run TCP + UDP + geo and answer what was seen; nothing is kept.
///
/// The three run together. One after another, each waiting out its own
/// timeout, a single dead proxy could hold the operator for most of a minute
/// — and a list of them for as long as it took. They do not depend on each
/// other: the reach test, the relay test and the address the world sees are
/// three separate questions to the same proxy.
pub(in crate::space) async fn measure(entry: &ProxyEntry) -> TestSnapshot {
    measure_with_route(entry, None).await
}

pub(in crate::space) async fn measure_with_route(
    entry: &ProxyEntry,
    route_override: Option<&TestRouteOverride>,
) -> TestSnapshot {
    let prepared = async {
        match route_override {
            Some(ov) => match ov.route {
                crate::tnbproxy::Route::Direct => Ok(None),
                crate::tnbproxy::Route::System => {
                    let config = crate::proxy_chain::config::ProxyChainSettings {
                        enabled: true,
                        mode: "system".into(),
                        allow_assigned_fallback: false,
                        ..Default::default()
                    };
                    crate::proxy_chain::prepare(Some(entry), &config).await
                }
                crate::tnbproxy::Route::FirstHop => {
                    let config = if let Some(id) = ov
                        .first_hop_proxy_id
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        crate::proxy_chain::config::ProxyChainSettings {
                            enabled: true,
                            mode: "selected".into(),
                            selected_proxy_id: Some(id.to_owned()),
                            allow_assigned_fallback: false,
                            ..Default::default()
                        }
                    } else {
                        let mut cfg = crate::proxy_chain::saved_settings()?.proxy_chain;
                        cfg.enabled = true;
                        cfg.allow_assigned_fallback = false;
                        cfg
                    };
                    crate::proxy_chain::prepare(Some(entry), &config).await
                }
            },
            None => {
                let settings = crate::proxy_chain::saved_settings()?;
                let config = crate::proxy_chain::policy::effective(
                    &settings.proxy_chain,
                    Default::default(),
                    entry.proxy_chain_policy,
                )?;
                crate::proxy_chain::prepare(Some(entry), &config).await
            }
        }
    }
    .await;
    match prepared {
        Ok(mut prepared) => {
            // Capture this probe's error before another Geo flow can replace
            // the relay's shared diagnostic. Reuse the verification results
            // below, including partial connectivity, without another request.
            let verification_error = if let Some(route) = prepared.as_mut() {
                if !route.is_ready() {
                    crate::proxy_chain::verify_prepared(route).await.err()
                } else {
                    None
                }
            } else {
                None
            };
            let effective = prepared.as_ref().map_or(entry, |p| &p.effective);
            let result =
                measure_on_route(effective, prepared.as_ref(), verification_error.as_ref()).await;
            if let Some(prepared) = prepared {
                prepared.tunnel.shutdown().await;
            }
            result
        }
        Err(error) => {
            let partial = crate::proxy_chain::partial_verification(&error);
            let error = error.downcast::<crate::proxy_chain::error::ChainError>().unwrap_or_else(|_| {
                crate::proxy_chain::error::ChainError::new("proxy_chain_settings_unreadable", "configuration", "The proxy-chain settings could not be read. Repair the settings before testing or starting a profile.")
            });
            TestSnapshot {
                transport: Some("proxy_chain".into()),
                udp_state: Some("unsupported_by_chain".into()),
                route: partial.as_ref().map(|(_, route, _)| route.as_str().into()),
                first_hop_error_code: error.first_hop_error_code.map(str::to_owned),
                first_seen: String::new(),
                last_seen: unix_now(),
                ip: String::new(),
                country_code: String::new(),
                country: String::new(),
                region: String::new(),
                city: String::new(),
                isp: String::new(),
                timezone: String::new(),
                latitude: 0.0,
                longitude: 0.0,
                tcp_ms: partial.map(|(_, _, ms)| ms),
                udp_ms: None,
                udp_error: None,
                geo_error: Some(error.message.clone()),
                chain_error: Some(error.into()),
                provider: String::new(),
                content: None,
            }
        }
    }
}

async fn verify_content(entry: &ProxyEntry) -> ContentVerification {
    let (proxy, hy2_tunnel) = match prepare_reqwest_proxy(entry).await {
        Ok(pair) => pair,
        Err(_) => {
            return ContentVerification {
                status: "failed".into(),
                http_status: None,
                bytes: None,
                error: Some("proxy configuration is invalid".into()),
            }
        }
    };
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .connect_timeout(std::time::Duration::from_secs(5))
        .proxy(proxy)
        .build()
    {
        Ok(client) => client,
        Err(_) => {
            if let Some(t) = hy2_tunnel {
                t.shutdown().await;
            }
            return ContentVerification {
                status: "failed".into(),
                http_status: None,
                bytes: None,
                error: Some("content client could not be created".into()),
            };
        }
    };
    let resp = client.get("https://example.com/").send().await;
    let body = match resp {
        Ok(response) => {
            let status = response.status().as_u16();
            if !(200..400).contains(&status) {
                if let Some(t) = hy2_tunnel {
                    t.shutdown().await;
                }
                return ContentVerification {
                    status: "failed".into(),
                    http_status: Some(status),
                    bytes: None,
                    error: Some("target returned a non-success HTTP status".into()),
                };
            }
            match response.bytes().await {
                Ok(body) if !body.is_empty() && body.len() <= 64 * 1024 => {
                    ContentVerification {
                        status: "passed".into(),
                        http_status: Some(status),
                        bytes: Some(body.len() as u64),
                        error: None,
                    }
                }
                Ok(_) => ContentVerification {
                    status: "failed".into(),
                    http_status: Some(status),
                    bytes: None,
                    error: Some("target response body was empty or too large".into()),
                },
                Err(_) => ContentVerification {
                    status: "failed".into(),
                    http_status: Some(status),
                    bytes: None,
                    error: Some("target response body could not be read".into()),
                },
            }
        }
        Err(_) => ContentVerification {
            status: "failed".into(),
            http_status: None,
            bytes: None,
            error: Some("target connection or response failed".into()),
        },
    };
    if let Some(t) = hy2_tunnel {
        t.shutdown().await;
    }
    body
}

async fn measure_on_route(
    entry: &ProxyEntry,
    prepared: Option<&crate::proxy_chain::PreparedProxy>,
    verification_error: Option<&crate::proxy_chain::error::ChainError>,
) -> TestSnapshot {
    let now = unix_now();
    let tunnel = prepared.map(|p| &p.tunnel);
    let chained = tunnel.is_some();

    let udp_fut = async {
        if !chained && matches!(entry.kind, ProxyKind::Socks5 | ProxyKind::Hy2) {
            Some(probe_udp(entry).await)
        } else {
            None
        }
    };
    // Timed, so a proxy that refuses the probe's host but carries everything
    // else still shows how long a round trip through it takes.
    let geo_fut = async {
        let started = std::time::Instant::now();
        // A prepared route owns this observation, including a missing Geo.
        // HTTPS readiness must not trigger a second Geo lookup or borrow an
        // older success before this result reaches the list and its history.
        let res = if let Some(error) = verification_error {
            Err(error.clone().into())
        } else if let Some(prepared) = prepared {
            prepared.exit_result()
        } else {
            geo_check(entry, None).await
        };
        (res, started.elapsed().as_millis())
    };
    let tcp_fut = async {
        if let Some(ms) = prepared.and_then(|p| p.verified_tcp_ms) {
            Ok(ms)
        } else if let Some(error) = verification_error {
            Err(error.clone().into())
        } else {
            probe(entry).await
        }
    };
    let content_entry = prepared.map(|p| &p.effective).unwrap_or(entry);
    // `verify_prepared` already consumed and validated a bounded HTTPS body when
    // Geo was unavailable. Reuse that proof instead of opening a second flow on
    // the same prepared route; a successful Geo path still gets its own content
    // read here so the snapshot always carries a real body verification.
    let content_fut = async {
        if let Some(route) = prepared {
            if route.verified_https {
                ContentVerification {
                    status: "passed".into(),
                    http_status: Some(200),
                    bytes: route.verified_content_bytes,
                    error: None,
                }
            } else {
                // Prepared routes are fixed-target tunnels, not ordinary HTTP
                // proxy endpoints. Use the same bounded HTTPS verifier as the
                // chain readiness code instead of sending a second proxy
                // handshake through the local listener.
                match crate::proxy_chain::readiness::verify_with_content(
                    &route.effective,
                    &route.tunnel,
                )
                .await
                {
                    Ok((_, bytes)) => ContentVerification {
                        status: "passed".into(),
                        http_status: Some(200),
                        bytes: Some(bytes),
                        error: None,
                    },
                    Err(_) => ContentVerification {
                        status: "failed".into(),
                        http_status: None,
                        bytes: None,
                        error: Some(
                            "webpage content could not be verified through the prepared route"
                                .into(),
                        ),
                    },
                }
            }
        } else {
            verify_content(content_entry).await
        }
    };
    let (tcp_res, udp_res, (geo_res, geo_ms), content) =
        tokio::join!(tcp_fut, udp_fut, geo_fut, content_fut);

    // An answer from a geo service IS the proxy working: the request went out
    // through it and came back. So its address is kept whenever it arrived,
    // even if the reach probe failed — a proxy may refuse the one host the
    // probe asks for and carry everything else. The other way round, a probe
    // that reached a host is proof too, and the test then says so with no
    // address rather than calling a working proxy dead.
    let mut chain_error: Option<ChainTestError> = tunnel.and_then(|tunnel| {
        if let Err(error) = &tcp_res {
            Some(
                error
                    .downcast_ref::<crate::proxy_chain::error::ChainError>()
                    .cloned()
                    .unwrap_or_else(|| crate::proxy_chain::profile_failure(tunnel, error))
                    .into(),
            )
        } else if let Err(error) = &geo_res {
            Some(
                error
                    .downcast_ref::<crate::proxy_chain::error::ChainError>()
                    .cloned()
                    .unwrap_or_else(|| {
                        crate::proxy_chain::error::ChainError::new(
                            "proxy_chain_profile_geo_failed",
                            "exit",
                            "The full chain connected, but no live exit IP was returned.",
                        )
                    })
                    .into(),
            )
        } else {
            None
        }
    });
    if verification_error.is_none()
        && tcp_res.is_ok()
        && geo_res.is_err()
        && prepared.is_some_and(|route| route.is_ready())
    {
        if let Some(error) = chain_error.as_mut() {
            error.route_ready = Some(true);
        }
    }
    let geo_error = if chained {
        // Only fixed safe chain errors may enter history; provider failures
        // can carry request details and must not hide the failed layer.
        if geo_res.is_err() {
            chain_error
                .as_ref()
                .map(|error: &ChainTestError| error.message.clone())
        } else {
            None
        }
    } else {
        match (&tcp_res, &geo_res) {
            (_, Ok(_)) => None,
            (Ok(_), Err(e)) => Some(e.to_string()),
            (Err(t), Err(e)) => Some(format!("proxy unreachable: {t} (no address either: {e})")),
        }
    };
    let (ip, country_code, country, region, city, isp, tz, lat, lng, provider) = match &geo_res {
        Ok(g) => (
            g.ip.clone(),
            g.country_code.clone(),
            g.country.clone(),
            g.region.clone(),
            g.city.clone(),
            g.isp.clone(),
            g.timezone.clone(),
            g.latitude,
            g.longitude,
            g.provider.clone(),
        ),
        Err(_) => (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            0.0,
            0.0,
            String::new(),
        ),
    };

    TestSnapshot {
        transport: if chained {
            Some("proxy_chain".into())
        } else {
            None
        },
        route: prepared.map(|p| p.route.as_str().into()),
        first_hop_error_code: prepared
            .and_then(|p| p.first_hop_error.as_ref())
            .map(|e| e.code.into()),
        udp_state: if chained {
            Some("unsupported_by_chain".into())
        } else {
            None
        },
        chain_error,
        first_seen: String::new(),
        last_seen: now,
        ip,
        country_code,
        country,
        region,
        city,
        isp,
        timezone: tz,
        latitude: lat,
        longitude: lng,
        // Set whenever the proxy carried something, so "reached" always comes
        // with a time: the probe's own round trip, or the geo request's when
        // only that one got through.
        tcp_ms: tcp_res.ok().or(if !chained && geo_res.is_ok() {
            Some(geo_ms)
        } else {
            None
        }),
        udp_ms: udp_res.as_ref().and_then(|r| r.as_ref().ok().copied()),
        udp_error: udp_res
            .as_ref()
            .and_then(|r| r.as_ref().err().map(|e| e.to_string())),
        geo_error,
        provider,
        content: Some(content),
    }
}

/// Fallback country → IANA timezone for providers that omit timezone.
pub fn country_to_timezone(cc: &str) -> &'static str {
    match cc.to_ascii_uppercase().as_str() {
        "US" => "America/New_York",
        "CA" => "America/Toronto",
        "GB" | "UK" => "Europe/London",
        "DE" => "Europe/Berlin",
        "FR" => "Europe/Paris",
        "ES" => "Europe/Madrid",
        "IT" => "Europe/Rome",
        "NL" => "Europe/Amsterdam",
        "PL" => "Europe/Warsaw",
        "PT" => "Europe/Lisbon",
        "RO" => "Europe/Bucharest",
        "RU" => "Europe/Moscow",
        "UA" => "Europe/Kyiv",
        "TR" => "Europe/Istanbul",
        "GR" => "Europe/Athens",
        "CZ" => "Europe/Prague",
        "HU" => "Europe/Budapest",
        "SE" => "Europe/Stockholm",
        "FI" => "Europe/Helsinki",
        "NO" => "Europe/Oslo",
        "DK" => "Europe/Copenhagen",
        "CH" => "Europe/Zurich",
        "AT" => "Europe/Vienna",
        "BR" => "America/Sao_Paulo",
        "AR" => "America/Argentina/Buenos_Aires",
        "MX" => "America/Mexico_City",
        "AU" => "Australia/Sydney",
        "NZ" => "Pacific/Auckland",
        "IN" => "Asia/Kolkata",
        "ID" => "Asia/Jakarta",
        "MY" => "Asia/Kuala_Lumpur",
        "SG" => "Asia/Singapore",
        "TH" => "Asia/Bangkok",
        "VN" => "Asia/Ho_Chi_Minh",
        "CN" => "Asia/Shanghai",
        "HK" => "Asia/Hong_Kong",
        "TW" => "Asia/Taipei",
        "JP" => "Asia/Tokyo",
        "KR" => "Asia/Seoul",
        "IL" => "Asia/Jerusalem",
        "SA" => "Asia/Riyadh",
        "AE" => "Asia/Dubai",
        _ => "UTC",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn geo_http_fixture(
        status: u16,
        body: &'static str,
    ) -> (ProxyEntry, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let worker = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(socket.read_u8().await.unwrap());
            }
            let reply=format!("HTTP/1.1 {status} Synthetic private response\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\nX-Private: hidden-provider-detail\r\n\r\n{body}",body.len());
            socket.write_all(reply.as_bytes()).await.unwrap();
        });
        (serde_json::from_value(serde_json::json!({"id":"geo-safe-fixture","name":"Synthetic Geo", "kind":"http", "host":"127.0.0.1", "port":addr.port(), "username":"private-fixture-user","password":"private-fixture-secret"})).unwrap(),worker)
    }

    #[tokio::test]
    async fn prepared_geo_success_does_not_open_another_provider() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let worker = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(socket.read_u8().await.unwrap());
            }
            assert!(head.starts_with(b"CONNECT ip-api.com:80 HTTP/1.1\r\n"));
            socket
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await
                .unwrap();
            head.clear();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(socket.read_u8().await.unwrap());
            }
            assert!(head.starts_with(b"GET /json/?fields="));
            // Exceed the ordinary lookup's 900ms stagger: preparation must
            // wait for this source rather than open a competing connection.
            assert!(
                tokio::time::timeout(std::time::Duration::from_millis(1100), listener.accept())
                    .await
                    .is_err(),
                "a pending source must not open another prepared-route connection"
            );
            let body = r#"{"status":"success","query":"203.0.113.72","country":"Synthetic"}"#;
            let reply = format!("HTTP/1.1 200 Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            socket.write_all(reply.as_bytes()).await.unwrap();
        });
        let proxy = serde_json::from_value(serde_json::json!({
            "id":"prepared-geo-fixture", "name":"Synthetic", "kind":"http",
            "host":"127.0.0.1", "port":addr.port(), "username":"", "password":""
        }))
        .unwrap();
        let result = geo_check_prepared_for(&proxy, "ip-api.com", None).await;
        worker.await.unwrap();
        let info = result.unwrap();
        assert_eq!(info.ip, "203.0.113.72");
        assert_eq!(info.provider, "ip-api.com");
    }

    #[tokio::test]
    async fn prepared_geo_hedged_fallback_recovers_fast_and_reports_winning_connect_ms() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // Case 1: provider #1 stalls 450ms then fails CONNECT; provider #2 wins immediately
        // and reports its own connect_ms (< 250ms), excluding provider #1's stall.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let worker = tokio::spawn(async move {
            let (mut s1, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(s1.read_u8().await.unwrap());
            }
            assert!(head.starts_with(b"CONNECT ipapi.co:443 HTTP/1.1\r\n"));
            tokio::time::sleep(std::time::Duration::from_millis(450)).await;
            s1.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();

            let (mut s2, _) = listener.accept().await.unwrap();
            head.clear();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(s2.read_u8().await.unwrap());
            }
            assert!(head.starts_with(b"CONNECT ip-api.com:80 HTTP/1.1\r\n"));
            s2.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await
                .unwrap();
            head.clear();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(s2.read_u8().await.unwrap());
            }
            let body = r#"{"status":"success","query":"203.0.113.99","country":"Hong Kong"}"#;
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            s2.write_all(reply.as_bytes()).await.unwrap();
        });
        let proxy: ProxyEntry = serde_json::from_value(serde_json::json!({
            "id":"prepared-geo-hedge-fixture", "name":"Synthetic", "kind":"http",
            "host":"127.0.0.1", "port":addr.port(), "username":"", "password":""
        }))
        .unwrap();
        let started = std::time::Instant::now();
        let (info, connect_ms) = geo_check_prepared_with_ms(&proxy, "ipapi.co", None)
            .await
            .unwrap();
        worker.await.unwrap();
        assert_eq!(info.ip, "203.0.113.99");
        assert_eq!(info.provider, "ip-api.com");
        assert!(started.elapsed() >= std::time::Duration::from_millis(400));
        assert!(
            connect_ms < 250,
            "winning connect_ms ({connect_ms}ms) must exclude provider #1 stall (450ms)"
        );

        // Case 2: provider #1 hangs indefinitely; hedged fallback fires at 1250ms and wins in < 2.2s.
        let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let worker2 = tokio::spawn(async move {
            let (_hung, _) = listener2.accept().await.unwrap();
            let (mut s2, _) = listener2.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(s2.read_u8().await.unwrap());
            }
            assert!(head.starts_with(b"CONNECT ip-api.com:80 HTTP/1.1\r\n"));
            s2.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await
                .unwrap();
            head.clear();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(s2.read_u8().await.unwrap());
            }
            let body = r#"{"status":"success","query":"203.0.113.100","country":"Singapore"}"#;
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            s2.write_all(reply.as_bytes()).await.unwrap();
        });
        let mut proxy2 = proxy;
        proxy2.port = addr2.port();
        let started2 = std::time::Instant::now();
        let (info2, connect_ms2) = geo_check_prepared_with_ms(&proxy2, "ipapi.co", None)
            .await
            .unwrap();
        worker2.await.unwrap();
        assert_eq!(info2.ip, "203.0.113.100");
        assert_eq!(info2.provider, "ip-api.com");
        assert!(
            started2.elapsed() < std::time::Duration::from_millis(2500),
            "hedged fallback must beat 8s provider timeout; took {:?}",
            started2.elapsed()
        );
        assert!(
            connect_ms2 < 250,
            "winning connect_ms ({connect_ms2}ms) must exclude 1250ms hedge wait"
        );
    }

    #[tokio::test]
    async fn prepared_geo_preserves_http_and_socks_auth_refusals_without_retrying_providers() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for kind in ["http", "socks5"] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let calls = Arc::new(AtomicUsize::new(0));
            let observed = calls.clone();
            let worker = tokio::spawn(async move {
                loop {
                    let (mut socket, _) = listener.accept().await.unwrap();
                    observed.fetch_add(1, Ordering::SeqCst);
                    if kind == "http" {
                        let mut head = Vec::new();
                        while !head.ends_with(b"\r\n\r\n") {
                            head.push(socket.read_u8().await.unwrap());
                        }
                        socket
                            .write_all(
                                b"HTTP/1.1 407 private-auth-reason\r\nContent-Length: 0\r\n\r\n",
                            )
                            .await
                            .unwrap();
                    } else {
                        let mut greeting = [0; 4];
                        socket.read_exact(&mut greeting).await.unwrap();
                        assert_eq!(greeting, [5, 2, 0, 2]);
                        socket.write_all(&[5, 2]).await.unwrap();
                        assert_eq!(socket.read_u8().await.unwrap(), 1);
                        let username_len = socket.read_u8().await.unwrap();
                        let mut username = vec![0; username_len as usize];
                        socket.read_exact(&mut username).await.unwrap();
                        let password_len = socket.read_u8().await.unwrap();
                        let mut password = vec![0; password_len as usize];
                        socket.read_exact(&mut password).await.unwrap();
                        socket.write_all(&[1, 1]).await.unwrap();
                    }
                }
            });
            let proxy = serde_json::from_value(serde_json::json!({
                "id":"prepared-geo-auth-fixture", "name":"Synthetic", "kind":kind,
                "host":"127.0.0.1", "port":addr.port(), "username":"private-fixture-user", "password":"private-fixture-secret"
            })).unwrap();
            let error = geo_check_prepared_for(&proxy, "ip-api.com", None)
                .await
                .unwrap_err();
            let typed = error
                .downcast_ref::<crate::proxy_chain::error::ChainError>()
                .expect("proxy authentication stays typed");
            assert_eq!(typed.code, "proxy_chain_profile_auth_failed");
            assert_eq!(typed.layer, "profile");
            assert_eq!(
                calls.load(Ordering::SeqCst),
                1,
                "a parsed authentication refusal cannot open another Geo connection"
            );
            let safe = format!("{error:#}");
            for secret in [
                "private-auth-reason",
                "private-fixture-user",
                "private-fixture-secret",
            ] {
                assert!(!safe.contains(secret));
            }
            worker.abort();
            let _ = worker.await;
        }
    }

    #[tokio::test]
    async fn geo_provider_rejects_http_error_even_when_body_looks_successful() {
        let (proxy, worker) = geo_http_fixture(
            429,
            r#"{"status":"success","query":"203.0.113.44","message":"private-provider-detail"}"#,
        )
        .await;
        let result = geo_check_one(Some(&proxy), "ip-api.com").await;
        worker.await.unwrap();
        assert!(
            result.is_err(),
            "a non-success HTTP response cannot supply a trusted exit IP"
        );
        let error = result.unwrap_err();
        assert_eq!(error.phase, "http_status");
        assert_eq!(error.http_status, Some(429));
        let safe = serde_json::to_string(&error).unwrap();
        for secret in [
            "private-provider-detail",
            "hidden-provider-detail",
            "private-fixture-user",
            "private-fixture-secret",
        ] {
            assert!(!safe.contains(secret));
        }
    }

    #[tokio::test]
    async fn geo_provider_rejects_non_ip_exit_before_accepting_location() {
        let (proxy, worker) = geo_http_fixture(
            200,
            r#"{"status":"success","query":"private-invalid-ip-value","country":"Synthetic"}"#,
        )
        .await;
        let result = geo_check_one(Some(&proxy), "ip-api.com").await;
        worker.await.unwrap();
        assert!(
            result.is_err(),
            "a nonempty string is not proof of an exit IP"
        );
        let error = result.unwrap_err();
        assert_eq!(error.phase, "invalid_ip");
        assert_eq!(error.http_status, None);
        assert!(!serde_json::to_string(&error)
            .unwrap()
            .contains("private-invalid-ip-value"));
    }

    #[tokio::test]
    async fn geo_provider_failure_classes_never_copy_response_text_or_credentials() {
        for (body, expected) in [
            ("private-non-json-body", "json"),
            (
                r#"{"status":"fail","message":"private-provider-reason"}"#,
                "provider_refused",
            ),
        ] {
            let (proxy, worker) = geo_http_fixture(200, body).await;
            let error = geo_check_one(Some(&proxy), "ip-api.com").await.unwrap_err();
            worker.await.unwrap();
            assert_eq!(error.phase, expected);
            assert_eq!(error.http_status, None);
            let safe = format!("{error:?} {error}");
            for secret in [
                body,
                "private-provider-reason",
                "private-fixture-user",
                "private-fixture-secret",
            ] {
                assert!(!safe.contains(secret));
            }
        }
        let (proxy, worker) = geo_http_fixture(
            200,
            r#"{"status":"success","query":"2001:db8::44","country":"Synthetic"}"#,
        )
        .await;
        let info = geo_check_one(Some(&proxy), "ip-api.com").await.unwrap();
        worker.await.unwrap();
        assert_eq!(info.ip, "2001:db8::44");
    }

    #[tokio::test]
    async fn geo_provider_all_failed_keeps_typed_safe_source_results() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let worker = tokio::spawn(async move {
            let mut clients = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    _=clients.join_next(),if !clients.is_empty()=>{},
                    accepted=listener.accept()=>{let (mut socket,_)=accepted.unwrap();clients.spawn(async move {
                        let mut head=Vec::new();while !head.ends_with(b"\r\n\r\n") {let Ok(byte)=socket.read_u8().await else{return;};head.push(byte);}
                        let status=if head.starts_with(b"CONNECT "){502}else{429};
                        let _=socket.write_all(format!("HTTP/1.1 {status} private-provider-reason\r\nX-Private: hidden-provider-detail\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await;
                    });}
                }
            }
        });
        let proxy=serde_json::from_value(serde_json::json!({"id":"geo-aggregate-fixture","name":"Synthetic", "kind":"http", "host":"127.0.0.1", "port":addr.port(), "username":"private-fixture-user","password":"private-fixture-secret"})).unwrap();
        let error = geo_check_via(Some(&proxy), Some("ip-api.com".into()))
            .await
            .unwrap_err();
        worker.abort();
        let _ = worker.await;
        let typed = error
            .downcast_ref::<GeoLookupError>()
            .expect("all provider failures retain the typed aggregate");
        assert_eq!(typed.failures.len(), 3);
        assert!(typed
            .failures
            .iter()
            .any(|failure| failure.provider == "ip-api.com"
                && failure.phase == "http_status"
                && failure.http_status == Some(429)));
        let safe = format!("{error:#} {}", serde_json::to_string(typed).unwrap());
        for secret in [
            "private-provider-reason",
            "hidden-provider-detail",
            "private-fixture-user",
            "private-fixture-secret",
            "127.0.0.1",
        ] {
            assert!(!safe.contains(secret));
        }
    }

    #[tokio::test]
    async fn geo_proxy_authentication_refusal_stops_before_a_later_success_can_replace_it() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = calls.clone();
        let worker = tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let Ok(byte) = socket.read_u8().await else {
                        break;
                    };
                    head.push(byte);
                }
                let request = observed.fetch_add(1, Ordering::SeqCst);
                let status = if request == 0 { 407 } else { 200 };
                let body = if request == 0 {
                    r#"{"status":"success","query":"203.0.113.70","message":"private-auth-detail"}"#
                } else {
                    r#"{"status":"success","query":"203.0.113.71","country":"Synthetic successful candidate"}"#
                };
                let _=socket.write_all(format!("HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await;
            }
        });
        let proxy=serde_json::from_value(serde_json::json!({"id":"geo-auth-race-fixture","name":"Synthetic", "kind":"http", "host":"127.0.0.1", "port":addr.port(), "username":"private-fixture-user","password":"private-fixture-secret"})).unwrap();
        let error = geo_check_via(Some(&proxy), Some("ip-api.com".into()))
            .await
            .unwrap_err();
        let failure = error
            .downcast_ref::<GeoLookupError>()
            .expect("the parsed refusal remains typed");
        assert_eq!(failure.failures.len(), 1);
        assert_eq!(failure.failures[0].http_status, Some(407));
        assert_eq!(failure.failures[0].phase, "http_status");
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "a rejected proxy must not launch another provider"
        );
        let safe = format!("{error:#} {}", serde_json::to_string(failure).unwrap());
        for secret in [
            "private-auth-detail",
            "private-fixture-user",
            "private-fixture-secret",
            "203.0.113.70",
        ] {
            assert!(!safe.contains(secret));
        }
        // Verify the counterfactual using the real parser: a later request to
        // this same route could succeed, but cannot overwrite this attempt.
        let later = geo_check_one(Some(&proxy), "ip-api.com").await.unwrap();
        assert_eq!(later.ip, "203.0.113.71");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        worker.abort();
        let _ = worker.await;
    }

    #[test]
    fn equal_exit_history_does_not_merge_distinct_actual_proxy_routes() {
        let baseline = serde_json::json!({
            "first_seen":"@1", "last_seen":"@1", "ip":"192.0.2.1", "country_code":"ZZ", "country":"Synthetic",
            "region":"", "city":"", "isp":"", "timezone":"Etc/UTC", "latitude":0.0, "longitude":0.0,
            "tcp_ms":1, "udp_ms":null, "udp_error":null, "provider":"synthetic", "transport":"proxy_chain"
        });
        let mut history = Vec::new();
        for route in [
            "first_hop",
            "assigned_proxy_fallback",
            "same_proxy_endpoint",
        ] {
            let mut sample = baseline.clone();
            sample["route"] = serde_json::json!(route);
            keep_test(&mut history, serde_json::from_value(sample).unwrap());
        }
        assert_eq!(history.len(), 3);
        let mut repeated = history.last().unwrap().clone();
        repeated.last_seen = "@2".into();
        keep_test(&mut history, repeated);
        assert_eq!(history.len(), 3);
        assert_eq!(history.last().unwrap().first_seen, "@1");
    }

    #[test]
    fn proxy_chain_cached_test_uses_saved_proxy_or_frozen_profile_policy_not_only_global() {
        use crate::proxy_chain::policy::ChainPolicy;
        use crate::space::proxy;
        use serde_json::json;
        let _root = crate::store::test_root("chain-policy-history");
        let id = format!("history-{}", uuid::Uuid::new_v4());
        // Reproduce another test/UI reader having loaded the process-wide cache.
        assert!(proxy::history(&id).unwrap().is_empty());
        std::fs::write(
            crate::store::settings_path().unwrap(),
            r#"{"proxy_chain":{"enabled":true,"mode":"http","host":"proxy.example","port":8080}}"#,
        )
        .unwrap();
        std::fs::write(
            crate::store::proxies_path().unwrap(),
            json!({"proxies":[{
                "id":&id, "name":"Synthetic history", "kind":"http", "host":"127.0.0.1", "port":1,
                "proxy_chain_policy":"disabled"
            }]})
            .to_string(),
        )
        .unwrap();
        let direct = json!({
            "first_seen":"@1", "last_seen":"@1", "ip":"192.0.2.1", "country_code":"JP", "country":"Japan",
            "region":"", "city":"", "isp":"", "timezone":"Asia/Tokyo", "latitude":0.0, "longitude":0.0,
            "tcp_ms":1, "udp_ms":2, "udp_error":null, "provider":"synthetic"
        });
        let mut chained = direct.clone();
        chained["transport"] = json!("proxy_chain");
        chained["ip"] = json!("192.0.2.2");
        chained["udp_ms"] = json!(null);
        record_test(&id, serde_json::from_value(direct).unwrap()).unwrap();
        record_test(&id, serde_json::from_value(chained.clone()).unwrap()).unwrap();
        chained["route"] = json!("assigned_proxy_fallback");
        chained["ip"] = json!("192.0.2.3");
        record_test(&id, serde_json::from_value(chained).unwrap()).unwrap();
        // The list follows the stored proxy's explicit off despite global on.
        assert_eq!(proxy::latest_test(&id).unwrap().ip, "192.0.2.1");
        let mut runtime = proxy::get(&id).unwrap().unwrap();
        runtime.proxy_chain_policy = ChainPolicy::Enabled;
        assert_eq!(proxy::latest_test_for(&runtime).unwrap().ip, "192.0.2.2");
        runtime.proxy_chain_policy = ChainPolicy::Disabled;
        assert_eq!(proxy::latest_test_for(&runtime).unwrap().udp_ms, Some(2));
        runtime.proxy_chain_policy = ChainPolicy::Invalid;
        assert!(proxy::latest_test_for(&runtime).is_none());
        runtime.proxy_chain_policy = ChainPolicy::PreferFirstHop;
        assert!(proxy::latest_test_for(&runtime).is_none());
        assert_eq!(
            proxy::get(&id).unwrap().unwrap().proxy_chain_policy,
            ChainPolicy::Disabled
        );
        delete(&id).unwrap();
        assert!(history(&id).unwrap().is_empty());
    }

    #[tokio::test]
    async fn chain_measure_keeps_a_safe_configuration_error_and_old_history_still_loads() {
        let _root = crate::store::test_root("chain-error-history");
        crate::settings::save(&crate::settings::Settings {
            proxy_chain: crate::proxy_chain::config::ProxyChainSettings {
                enabled: true,
                mode: "unsupported".into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap();
        let result = measure(&entry("unused.invalid:1080:synthetic:synthetic")).await;
        let failure = result
            .chain_error
            .as_ref()
            .expect("configuration error is retained");
        assert_eq!(failure.code, "proxy_chain_invalid_config");
        assert_eq!(failure.layer, "configuration");
        assert!(result.ip.is_empty() && result.tcp_ms.is_none());
        let mut stored = serde_json::to_value(&result).unwrap();
        assert!(!stored.to_string().contains("synthetic"));
        let loaded: TestSnapshot = serde_json::from_value(stored.clone()).unwrap();
        assert_eq!(loaded.chain_error.unwrap().code, failure.code);
        stored.as_object_mut().unwrap().remove("chain_error");
        assert!(serde_json::from_value::<TestSnapshot>(stored)
            .unwrap()
            .chain_error
            .is_none());
    }

    #[tokio::test]
    async fn chain_measure_keeps_first_hop_refusal_without_saving_response_details() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let _root = crate::store::test_root("chain-error-first-hop");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    head.push(stream.read_u8().await.unwrap());
                }
                stream.write_all(b"HTTP/1.1 403 private-fixture-detail\r\nX-Private: not-for-history\r\n\r\n").await.unwrap();
            }
        });
        crate::settings::save(&crate::settings::Settings {
            proxy_chain: crate::proxy_chain::config::ProxyChainSettings {
                enabled: true,
                mode: "http".into(),
                host: addr.ip().to_string(),
                port: addr.port(),
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap();
        let result = measure(&entry("second.invalid:1080:synthetic:synthetic")).await;
        server.abort();
        let _ = server.await;
        let failure = result.chain_error.as_ref().unwrap();
        assert_eq!(failure.code, "system_proxy_connect_refused");
        assert_eq!(failure.layer, "system_proxy");
        assert!(
            failure.route_ready.is_none(),
            "a refusal cannot advertise verified route readiness"
        );
        assert!(failure.message.contains("403"));
        let stored = serde_json::to_string(&result).unwrap();
        assert!(
            !stored.contains("private-fixture-detail")
                && !stored.contains("not-for-history")
                && !stored.contains("synthetic")
        );
    }

    /// The first HTTP server also acts as the remote SOCKS server after CONNECT.
    /// It answers only fixtures and never opens a connection outside loopback.
    async fn chain_measure_fixture(probe_ok: bool, geo_ok: bool) -> TestSnapshot {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut clients = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    _ = clients.join_next(), if !clients.is_empty() => {},
                    accepted = listener.accept() => {
                        let (mut stream, _) = accepted.unwrap();
                        clients.spawn(async move {
                            async fn head(stream: &mut tokio::net::TcpStream) -> std::io::Result<()> {
                                let mut bytes = Vec::new();
                                while !bytes.ends_with(b"\r\n\r\n") && bytes.len() < 16384 { bytes.push(stream.read_u8().await?); }
                                Ok(())
                            }
                            let result: std::io::Result<()> = async {
                                head(&mut stream).await?;
                                stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await?;
                                if stream.read_u8().await? != 5 { return Ok(()); }
                                let mut methods = vec![0; stream.read_u8().await? as usize];
                                stream.read_exact(&mut methods).await?;
                                stream.write_all(&[5, 0]).await?;
                                let mut header = [0; 4];
                                stream.read_exact(&mut header).await?;
                                if header != [5, 1, 0, 3] { return Ok(()); }
                                let mut host = vec![0; stream.read_u8().await? as usize];
                                stream.read_exact(&mut host).await?;
                                let port = stream.read_u16().await?;
                                let rep = if host == b"example.com" && !probe_ok { 2 } else { 0 };
                                stream.write_all(&[5, rep, 0, 1, 127, 0, 0, 1, 0, 0]).await?;
                                if port != 80 { return Ok(()); }
                                head(&mut stream).await?;
                                let body = if geo_ok { r#"{"status":"success","query":"203.0.113.55","country":"Synthetic","countryCode":"ZZ"}"# }
                                    else { r#"{"status":"fail","message":"private-geo-response"}"# };
                                stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await
                            }.await;
                            let _ = result;
                        });
                    },
                }
            }
        });
        crate::settings::save(&crate::settings::Settings {
            proxy_chain: crate::proxy_chain::config::ProxyChainSettings {
                enabled: true,
                mode: "http".into(),
                host: addr.ip().to_string(),
                port: addr.port(),
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap();
        let result = measure(&entry("second.invalid:1080")).await;
        server.abort();
        let _ = server.await;
        result
    }

    #[tokio::test]
    async fn chain_measure_live_geo_proves_the_route_when_only_the_probe_target_is_refused() {
        let _root = crate::store::test_root("chain-error-second-hop");
        let result = chain_measure_fixture(false, true).await;
        assert_eq!(result.ip, "203.0.113.55", "keep the genuine Geo response");
        assert!(
            result.tcp_ms.is_some(),
            "the live Geo response measures transport through the same proxy"
        );
        assert!(result.chain_error.is_none());
        assert!(result.geo_error.is_none());
    }

    #[tokio::test]
    async fn chain_measure_geo_failure_keeps_tcp_success_and_a_safe_exit_error() {
        let _root = crate::store::test_root("chain-error-exit");
        let result = chain_measure_fixture(true, false).await;
        assert!(
            result.tcp_ms.is_some(),
            "the successful probe remains visible"
        );
        assert!(result.ip.is_empty());
        let failure = result.chain_error.as_ref().unwrap();
        assert_eq!(failure.code, "proxy_chain_profile_geo_failed");
        assert_eq!(failure.layer, "exit");
        assert_ne!(
            failure.route_ready,
            Some(true),
            "TCP-only partial success is not route readiness"
        );
        assert!(!serde_json::to_string(&result)
            .unwrap()
            .contains("private-geo-response"));
    }

    #[tokio::test]
    async fn https_ready_measurement_keeps_unknown_geo_without_reprobing_or_reusing_history() {
        use crate::proxy_chain::{
            connector::Target, error::ChainError, tunnel::Tunnel, PreparedProxy, Route,
        };
        let _root = crate::store::test_root("https-ready-unknown-geo-measurement");
        // Any accidental second probe is observable at this unused upstream.
        let upstream = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        upstream.set_nonblocking(true).unwrap();
        let target = upstream.local_addr().unwrap();
        let tunnel = Tunnel::bind_assigned(Target::new("127.0.0.1", target.port()).unwrap(), None)
            .await
            .unwrap();
        let mut effective = entry(&format!("127.0.0.1:{}", tunnel.addr().port()));
        effective.country = "HK".into();
        let geo_failure = ChainError::new(
            "proxy_chain_profile_geo_failed",
            "exit",
            "The live route returned no exit metadata for this observation.",
        );
        let prepared = PreparedProxy {
            effective,
            tunnel,
            route: Route::ExplicitProxy,
            first_hop_error: None,
            verified_geo: None,
            verified_https: true,
            verified_content_bytes: Some(128),
            geo_failure: Some(geo_failure.clone()),
            verified_tcp_ms: Some(17),
        };
        assert!(prepared.is_ready());
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            measure_on_route(&prepared.effective, Some(&prepared), None),
        )
        .await
        .expect("a ready route reuses its observation without network requests");
        assert_eq!(result.tcp_ms, Some(17));
        assert_eq!(result.route.as_deref(), Some("explicit_proxy"));
        assert!(
            result.ip.is_empty()
                && result.country_code.is_empty()
                && result.country.is_empty()
                && result.timezone.is_empty()
        );
        assert_eq!(
            result.geo_error.as_deref(),
            Some(geo_failure.message.as_str())
        );
        assert_eq!(result.chain_error.as_ref().unwrap().code, geo_failure.code);
        assert_eq!(result.chain_error.as_ref().unwrap().route_ready, Some(true));
        assert_eq!(
            serde_json::to_value(&result).unwrap()["chain_error"]["route_ready"],
            true
        );
        assert!(prepared.tunnel.last_error().is_none());
        assert!(
            matches!(upstream.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock),
            "no Geo or TCP flow may redial the prepared route"
        );

        let mut old = result.clone();
        old.ip = "203.0.113.81".into();
        old.country_code = "HK".into();
        old.country = "Synthetic history".into();
        old.timezone = "Asia/Hong_Kong".into();
        old.geo_error = None;
        old.chain_error = None;
        let mut history = Vec::new();
        keep_test(&mut history, old);
        let current = keep_test(&mut history, result);
        assert_eq!(history.len(), 2);
        assert!(current.ip.is_empty() && history.last().unwrap().country_code.is_empty());
        assert!(
            history.last().unwrap().geo_error.is_some(),
            "the current missing Geo must not borrow a past location"
        );
        prepared.tunnel.shutdown().await;
    }

    #[test]
    fn legacy_chain_errors_do_not_infer_readiness_from_the_error_code() {
        for code in [
            "proxy_chain_profile_geo_failed",
            "proxy_chain_profile_auth_failed",
            "system_proxy_connect_refused",
        ] {
            let failure: ChainTestError = serde_json::from_value(
                serde_json::json!({"code":code,"layer":"profile","message":"Synthetic failure"}),
            )
            .unwrap();
            assert!(failure.route_ready.is_none());
            assert!(serde_json::to_value(&failure)
                .unwrap()
                .get("route_ready")
                .is_none());
            let current: ChainTestError =
                crate::proxy_chain::error::ChainError::new(code, "profile", "Synthetic failure")
                    .into();
            assert!(
                current.route_ready.is_none(),
                "an error conversion supplies no success evidence"
            );
        }
    }

    fn entry(line: &str) -> ProxyEntry {
        parse_one(line, &ProxyKind::Socks5).expect("parses")
    }

    #[test]
    fn a_password_with_a_session_in_it_is_another_proxy() {
        // Providers that route by the password: one gateway, port and user.
        let text = "gate.example.com:7000:alice:pw_session-a1\n\
                    gate.example.com:7000:alice:pw_session-b2\n\
                    gate.example.com:7000:alice:pw_session-c3";
        let mut store = Vec::new();
        let added = add_new(&mut store, parse_bulk(text, ProxyKind::Socks5));
        assert_eq!(added, 3);
        let passwords: Vec<&str> = store.iter().map(|p| p.password.as_str()).collect();
        assert_eq!(
            passwords,
            ["pw_session-a1", "pw_session-b2", "pw_session-c3"]
        );
    }

    #[test]
    fn an_identical_proxy_is_skipped_in_a_paste_and_against_the_store() {
        let mut store = vec![entry("gate.example.com:7000:alice:one")];
        let text = "gate.example.com:7000:alice:one\n\
                    gate.example.com:7000:alice:two\n\
                    gate.example.com:7000:alice:two";
        assert_eq!(add_new(&mut store, parse_bulk(text, ProxyKind::Socks5)), 1);
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn same_proxy_compares_kind_endpoint_user_and_password() {
        let a = entry("socks5://alice:one@gate.example.com:7000");
        assert!(a.same_proxy(&entry("gate.example.com:7000:alice:one")));
        assert!(!a.same_proxy(&entry("gate.example.com:7000:alice:two")));
        assert!(!a.same_proxy(&entry("gate.example.com:7000:bob:one")));
        assert!(!a.same_proxy(&entry("gate.example.com:7001:alice:one")));
        assert!(!a.same_proxy(&entry("other.example.com:7000:alice:one")));
        assert!(!a.same_proxy(&entry("http://alice:one@gate.example.com:7000")));
        // The name is not part of it: a renamed copy is still the same proxy.
        assert!(a.same_proxy(&entry("gate.example.com:7000:alice:one #shop")));
    }

    #[test]
    fn an_entry_keeps_the_id_it_was_parsed_with() {
        let e = entry("gate.example.com:7000:alice:one");
        let id = e.id.clone();
        let mut store = Vec::new();
        add_new(&mut store, vec![e]);
        assert_eq!(store[0].id, id);
    }

    /// A provider that routes by the password hands out a new one per
    /// session. Updating the profile's proxy must move that entry on, not
    /// leave a dead one behind every time.
    #[test]
    fn a_new_session_password_updates_the_bound_proxy() {
        let first = entry("gate.example.com:7000:alice:pw_session-a1");
        let mut store = Vec::new();
        add_new(&mut store, vec![first.clone()]);
        let bound = store[0].id.clone();

        // Same gateway and user, another session.
        let second = entry("gate.example.com:7000:alice:pw_session-b2");
        // Standing in for upsert_for_binding's inner decision, which is what
        // the API calls: the bound entry is the one that moves.
        let slot = store
            .iter_mut()
            .find(|p| {
                p.id == bound
                    && p.host == second.host
                    && p.port == second.port
                    && p.username == second.username
            })
            .expect("the bound proxy is still there");
        slot.password = second.password.clone();

        assert_eq!(store.len(), 1, "no second entry for the same binding");
        assert_eq!(store[0].password, "pw_session-b2");
        assert_eq!(store[0].id, bound, "and the profile keeps pointing at it");
    }

    /// A login that carries the characters the rule list uses as its own
    /// punctuation. Providers hand these out — country lists, session
    /// tokens — and neither spelling worked before: encoded reached the
    /// proxy as the literal "%2C", raw split the rule list in two.
    #[test]
    fn a_login_with_separators_survives_the_round_trip() {
        let mut e = entry("gate.example.com:7000");
        e.username = "groups-RESIDENTIAL,session-ab12,country-GB".into();
        e.password = "pw;with=signs and a space".into();
        let arg = e.to_proxy_server_arg();
        for ch in [',', ';', '=', ' '] {
            assert!(
                !arg[arg.find("//").unwrap()..arg.rfind('@').unwrap()].contains(ch),
                "{ch:?} must not travel raw in {arg}"
            );
        }
        assert!(!arg.contains('+'), "a space is %20, never a plus: {arg}");
        // And back again, as the importer reads a pasted line.
        let back = parse_one(&arg, &ProxyKind::Socks5).expect("parses");
        assert_eq!(back.username, e.username);
        assert_eq!(back.password, e.password);
        assert_eq!(back.host, e.host);
        assert_eq!(back.port, e.port);
    }

    /// A password may contain "@"; a host never does.
    #[test]
    fn the_host_is_whatever_follows_the_last_at() {
        let p =
            parse_one("user:p@ssw0rd@gate.example.com:1080", &ProxyKind::Socks5).expect("parses");
        assert_eq!(p.host, "gate.example.com");
        assert_eq!(p.port, 1080);
        assert_eq!(p.username, "user");
        assert_eq!(p.password, "p@ssw0rd");
    }

    /// A per-cent sign that is not an escape stays as it is.
    #[test]
    fn a_literal_per_cent_is_left_alone() {
        assert_eq!(percent_decode_userinfo("100%done"), "100%done");
        assert_eq!(percent_decode_userinfo("a%2Cb"), "a,b");
        assert_eq!(percent_decode_userinfo("tail%"), "tail%");
    }

    /// A proxy that greets and authenticates but refuses to carry anything
    /// used to pass the test. The reply code decides now, so each refusal
    /// has to reach the operator as words rather than a number.
    #[test]
    fn every_socks5_refusal_reads_as_a_reason() {
        for rep in [0x01u8, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08] {
            let text = socks5_reply_text(rep);
            assert!(!text.is_empty());
            assert!(
                !text.contains("rep="),
                "{rep:#x} still reads like a protocol dump: {text}"
            );
        }
        assert!(socks5_reply_text(0x02).contains("ruleset"));
        // An unknown code still says something, with the number to go on.
        assert!(socks5_reply_text(0x7f).contains("0x7f"));
    }

    /// The handshake follows the method the proxy SELECTED. Offering both and
    /// then assuming user/pass sent credentials to a proxy that had just said
    /// it wanted none, and every byte after that was read as the wrong thing.
    #[tokio::test]
    async fn a_proxy_that_wants_no_login_is_not_sent_one() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // probe() reads the reach host from Settings (#157).
        let _root = crate::store::test_root("proxy-probe");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut greet = [0u8; 4];
            sock.read_exact(&mut greet[..2]).await.unwrap();
            let n = greet[1] as usize;
            sock.read_exact(&mut greet[2..2 + n]).await.unwrap();
            // Both offered, because there are credentials.
            assert_eq!(&greet[..2 + n], &[0x05, 0x02, 0x00, 0x02]);
            // "No login needed."
            sock.write_all(&[0x05, 0x00]).await.unwrap();
            // Whatever comes next must be the CONNECT, not a username.
            let mut cmd = [0u8; 4];
            sock.read_exact(&mut cmd).await.unwrap();
            cmd
        });

        let mut e = entry("127.0.0.1:1:alice:secret");
        e.host = addr.ip().to_string();
        e.port = addr.port();
        let probe = tokio::spawn(async move { probe(&e).await });
        let cmd = server.await.unwrap();
        assert_eq!(cmd[0], 0x05, "SOCKS5 version");
        assert_eq!(cmd[1], 0x01, "must be CONNECT, not an RFC 1929 username");
        assert_eq!(cmd[3], 0x03, "asks for a name, so the proxy resolves it");
        probe.abort();
    }

    /// Greeting and login alone are no longer a pass: the probe asks the
    /// proxy to reach something, and a refusal is a failed test.
    #[tokio::test]
    async fn a_greeting_without_a_working_connect_is_not_a_pass() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // probe() reads the reach host from Settings (#157).
        let _root = crate::store::test_root("proxy-probe");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut greet = [0u8; 3];
            sock.read_exact(&mut greet).await.unwrap();
            sock.write_all(&[0x05, 0x00]).await.unwrap();
            let mut head = [0u8; 5];
            sock.read_exact(&mut head).await.unwrap();
            let mut rest = vec![0u8; head[4] as usize + 2];
            sock.read_exact(&mut rest).await.unwrap();
            // "Not allowed by ruleset" — a spent account to the letter.
            sock.write_all(&[0x05, 0x02, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                .await
                .unwrap();
        });

        let mut e = entry("127.0.0.1:1");
        e.host = addr.ip().to_string();
        e.port = addr.port();
        let err = probe(&e).await.expect_err("a refused CONNECT is a failure");
        assert!(err.to_string().contains("ruleset"), "says why: {err}");
    }
    #[test]
    fn legacy_proxy_defaults_leave_new_capabilities_unverified() {
        let legacy = serde_json::json!({"id":"old", "name":"Legacy", "kind":"socks5", "host":"127.0.0.1", "port":1080});
        let entry: ProxyEntry = serde_json::from_value(legacy).unwrap();
        assert!(entry.provider_id.is_empty());
        assert!(entry.credential_ref.is_empty());
        assert!(entry.provider_options.is_empty());
        assert_eq!(entry.capabilities, ProxyCapabilities::default());
        assert!(entry.folder.is_empty());
    }

    #[test]
    fn provider_metadata_round_trips_without_changing_protocol_identity() {
        let mut first = entry("socks5://example.invalid:1080");
        let mut second = first.clone();
        first.provider_id = "1024proxy".into();
        first.provider_options.insert("country".into(), "EG".into());
        first.capabilities.socks5 = true;
        second.provider_id = "manual".into();
        assert!(first.same_proxy(&second));
        let decoded: ProxyEntry =
            serde_json::from_str(&serde_json::to_string(&first).unwrap()).unwrap();
        assert_eq!(decoded.provider_id, "1024proxy");
        assert_eq!(
            decoded.provider_options.get("country").map(String::as_str),
            Some("EG")
        );
        assert!(decoded.capabilities.socks5);
        assert!(!decoded.capabilities.socks5_tls);
    }

    #[test]
    fn proxy_folder_round_trips_as_first_class_metadata() {
        let mut entry = entry("socks5://example.invalid:1080");
        entry.folder = "Residential / Egypt".into();
        let decoded: ProxyEntry =
            serde_json::from_str(&serde_json::to_string(&entry).unwrap()).unwrap();
        assert_eq!(decoded.folder, "Residential / Egypt");
    }

    #[test]
    fn proxy_folder_metadata_prefers_formal_field_and_syncs_legacy_alias() {
        let mut current = entry("socks5://example.invalid:1080");
        current.folder = "  Current ".into();
        current
            .provider_options
            .insert("folder".into(), "Legacy".into());
        normalize_folder_metadata(&mut current);
        assert_eq!(current.folder, "Current");
        assert_eq!(current.provider_options["folder"], "Current");

        let mut legacy = entry("socks5://legacy.invalid:1080");
        legacy
            .provider_options
            .insert("folder".into(), "  Legacy  ".into());
        normalize_folder_metadata(&mut legacy);
        assert_eq!(legacy.folder, "Legacy");
        assert_eq!(legacy.provider_options["folder"], "Legacy");

        let mut unassigned = entry("socks5://unassigned.invalid:1080");
        normalize_folder_metadata(&mut unassigned);
        assert!(unassigned.folder.is_empty());
        assert!(!unassigned.provider_options.contains_key("folder"));
    }

    #[test]
    fn prepared_geo_budget_prevents_one_provider_from_starving_fallbacks() {
        assert_eq!(
            provider_chain("ip-api.com"),
            vec!["ip-api.com", "ipwho.is", "ipapi.co"]
        );
        assert_eq!(
            provider_chain("ipapi.co"),
            vec!["ipapi.co", "ip-api.com", "ipwho.is"]
        );
        assert!(
            GEO_PREPARED_PROVIDER_BUDGET * 2 <= GEO_PREPARED_TOTAL_BUDGET,
            "at least two fallback geo providers must fit within the prepared total budget"
        );
    }

    #[test]
    fn probe_and_stun_hosts_as_typed() {
        assert_eq!(parse_host_port("www.baidu.com", 443), Some(("www.baidu.com".into(), 443)));
        assert_eq!(parse_host_port(" https://WWW.Baidu.com:8443/path ", 443), Some(("www.baidu.com".into(), 8443)));
        assert_eq!(parse_host_port("stun.miwifi.com:3478", 3478), Some(("stun.miwifi.com".into(), 3478)));
        assert_eq!(parse_host_port("1.2.3.4", 3478), Some(("1.2.3.4".into(), 3478)));
        for bad in ["", ":443", "host:0", "host:99999", "bad host", "-x.com", "a/b@c"] {
            assert_eq!(parse_host_port(bad, 443), None, "{bad:?}");
        }
    }

    #[test]
    fn any_geo_shape_is_read() {
        let ipinfo = r#"{"ip":"1.2.3.4","city":"Shenzhen","region":"Guangdong","country":"CN","loc":"22.5,114.06","org":"AS4134 Chinanet","timezone":"Asia/Shanghai"}"#;
        let g = parse_any_geo(ipinfo, "custom").unwrap();
        assert_eq!((g.ip.as_str(), g.country_code.as_str(), g.city.as_str(), g.timezone.as_str()), ("1.2.3.4", "CN", "Shenzhen", "Asia/Shanghai"));
        assert_eq!((g.latitude, g.longitude), (22.5, 114.06));
        let nested = r#"{"code":0,"data":{"ip":"5.6.7.8","country_name":"China","country_code":"CN","timezone":{"id":"Asia/Shanghai"}}}"#;
        let g = parse_any_geo(nested, "custom").unwrap();
        assert_eq!((g.ip.as_str(), g.country.as_str(), g.timezone.as_str()), ("5.6.7.8", "China", "Asia/Shanghai"));
        let g = parse_any_geo(" 9.9.9.9\n", "custom").unwrap();
        assert_eq!((g.ip.as_str(), g.country_code.as_str()), ("9.9.9.9", ""));
        assert!(parse_any_geo("<html>blocked</html>", "custom").is_err());
    }

    #[test]
    fn parses_hysteria2_uris_and_deduplicates_options() {
        let basic = parse_one(
            "hy2://secret%40pass@example.com:8443/?sni=cdn.example.com&insecure=1&obfs=salamander&obfs-password=obfs123&pinSHA256=AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99#%E6%96%B0%E5%8A%A0%E5%9D%A1%20SG",
            &ProxyKind::Socks5,
        )
        .expect("parses full hy2 URI");
        assert_eq!(basic.kind, ProxyKind::Hy2);
        assert_eq!(basic.host, "example.com");
        assert_eq!(basic.port, 8443);
        assert_eq!(basic.username, "");
        assert_eq!(basic.password, "secret@pass");
        assert_eq!(basic.name, "新加坡 SG");
        assert!(basic.capabilities.udp);
        assert_eq!(basic.provider_options.get("hy2_sni").map(String::as_str), Some("cdn.example.com"));
        assert_eq!(basic.provider_options.get("hy2_insecure").map(String::as_str), Some("true"));
        assert_eq!(basic.provider_options.get("hy2_obfs").map(String::as_str), Some("salamander"));
        assert_eq!(basic.provider_options.get("hy2_obfs_password").map(String::as_str), Some("obfs123"));
        assert_eq!(
            basic.provider_options.get("hy2_pin_sha256").map(String::as_str),
            Some("aabbccddeeff00112233445566778899aabbccddeeff00112233445566778899")
        );

        let userpass = parse_one("HYSTERIA2://alice:bob@[2001:db8::1]:9443#v6", &ProxyKind::Socks5)
            .expect("parses hysteria2 IPv6 URI");
        assert_eq!(userpass.kind, ProxyKind::Hy2);
        assert_eq!(userpass.host, "2001:db8::1");
        assert_eq!(userpass.port, 9443);
        assert_eq!(userpass.username, "alice");
        assert_eq!(userpass.password, "bob");
        assert_eq!(userpass.name, "v6");

        let default_port = parse_one("hy2://pw@hy2.test", &ProxyKind::Socks5)
            .expect("parses default port 443");
        assert_eq!(default_port.port, 443);

        let diff_sni = parse_one("hy2://secret%40pass@example.com:8443/?sni=other.example.com", &ProxyKind::Socks5)
            .expect("parses second sni");
        assert!(!basic.same_proxy(&diff_sni));
    }

    #[test]
    fn ipv6_host_port_and_reqwest_proxy_bracket_bare_and_preserve_bracketed_literals() {
        assert_eq!(format_host_port("2001:db8::4", 8080), "[2001:db8::4]:8080");
        assert_eq!(format_host_port("::1", 1080), "[::1]:1080");
        assert_eq!(
            format_host_port("[2001:db8::4]", 8080),
            "[2001:db8::4]:8080"
        );
        assert_eq!(format_host_port("127.0.0.1", 8080), "127.0.0.1:8080");
        assert_eq!(
            format_host_port("proxy.example.com", 443),
            "proxy.example.com:443"
        );

        for kind in [ProxyKind::Http, ProxyKind::Https, ProxyKind::Socks5] {
            let mut bare = entry("127.0.0.1:8080");
            bare.kind = kind.clone();
            bare.host = "2001:db8::4".into();
            bare.port = 8080;
            assert_eq!(bare.host_port(), "[2001:db8::4]:8080");
            assert!(
                reqwest_proxy(&bare).is_ok(),
                "bare IPv6 {kind:?} must build a valid reqwest::Proxy"
            );

            let mut authed = bare.clone();
            authed.username = "u ser".into();
            authed.password = "p@ss:1".into();
            assert!(
                reqwest_proxy(&authed).is_ok(),
                "authed bare IPv6 {kind:?} must build a valid reqwest::Proxy"
            );

            let mut bracketed = bare;
            bracketed.host = "[2001:db8::4]".into();
            assert_eq!(bracketed.host_port(), "[2001:db8::4]:8080");
            assert!(
                reqwest_proxy(&bracketed).is_ok(),
                "pre-bracketed IPv6 {kind:?} must not double-bracket"
            );
        }

        let mut hy2 = entry("127.0.0.1:443");
        hy2.kind = ProxyKind::Hy2;
        hy2.host = "2001:db8::4".into();
        hy2.port = 443;
        assert!(reqwest_proxy(&hy2).is_err());

        let parsed = parse_one("socks5://[2001:db8::4]:1080", &ProxyKind::Http)
            .expect("parses bracketed IPv6 URI without auth");
        assert_eq!(parsed.host, "2001:db8::4");
        assert_eq!(parsed.port, 1080);
        assert_eq!(parsed.name, "[2001:db8::4]:1080");
        assert_eq!(parsed.to_proxy_server_arg(), "socks5://[2001:db8::4]:1080");

        let parsed_auth = parse_one("http://alice:p%40ss@[2001:db8::4]:8080", &ProxyKind::Socks5)
            .expect("parses bracketed IPv6 URI with auth");
        assert_eq!(parsed_auth.host, "2001:db8::4");
        assert_eq!(parsed_auth.username, "alice");
        assert_eq!(parsed_auth.password, "p@ss");
    }

    #[tokio::test]
    async fn tcp_probe_accepts_bare_ipv6_loopback_host() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let Ok(listener) = tokio::net::TcpListener::bind("[::1]:0").await else {
            return;
        };
        let port = listener.local_addr().unwrap().port();
        let _root = crate::store::test_root("proxy-probe-ipv6");
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 256];
            let _ = sock.read(&mut buf).await;
            let _ = sock.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
        });
        let mut p = entry("127.0.0.1:8080");
        p.kind = ProxyKind::Http;
        p.host = "::1".into();
        p.port = port;
        probe(&p).await.expect("bare ::1 HTTP proxy probe must succeed");
        server.await.unwrap();
    }
}
