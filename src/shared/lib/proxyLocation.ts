import type { ProxyEntry, ProxyTestSnapshot } from "../../entities/proxy";
import { fmtCountry } from "./format.ts";

export function proxyLocation(proxy: ProxyEntry, snapshot?: ProxyTestSnapshot) {
  const configured = proxy.provider_options ?? {};
  const observedCode = (snapshot?.country_code || "").trim().toUpperCase();
  const configuredCode = (proxy.country || configured.country || "").trim().toUpperCase();
  const code = /^[A-Z]{2}$/.test(observedCode) && observedCode !== "ZZ" ? observedCode : configuredCode;
  if (!/^[A-Z]{2}$/.test(code) || code === "ZZ") return null;
  const observed = observedCode === code ? snapshot : undefined;
  const configuredRegion = [configured.state, configured.city]
    .filter((part): part is string => Boolean(part?.trim()))
    .map((part) => part.trim());
  const region = observed
    ? [observed.region, observed.city].filter((part): part is string => Boolean(part?.trim()))
    : configuredRegion;
  return { code, label: [fmtCountry(code), ...region].filter(Boolean).join(" / ") };
}

export function proxySummaryLabel(proxy: ProxyEntry) {
  const host = proxy.host.includes(":") && !proxy.host.startsWith("[") ? `[${proxy.host}]` : proxy.host;
  const address = `${host}:${proxy.port}`;
  const rawName = (proxy.name || "").trim();
  // Strip duplicated trailing host:port (e.g. "TNBProxy host:port" -> "TNBProxy (SOCKS5 host:port)")
  const name = rawName.toLowerCase().endsWith(address.toLowerCase())
    ? rawName.slice(0, rawName.length - address.length).trim().replace(/[-\u00b7:|/,\s]+$/, "").trim()
    : rawName;
  if (!name || name.toLowerCase() === address.toLowerCase()) {
    return `${proxy.kind.toUpperCase()} ${address}`;
  }
  return `${name} (${proxy.kind.toUpperCase()} ${address})`;
}

export function proxyOptionLabel(proxy: ProxyEntry, snapshot?: ProxyTestSnapshot, unknownLocation = "Unknown location") {
  const location = proxyLocation(proxy, snapshot);
  const summary = proxySummaryLabel(proxy);
  return location ? `${location.code} ${location.label} ${summary}` : `${unknownLocation} ${summary}`;
}
