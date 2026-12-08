import type { ProxyEntry } from "../model/types.ts";
import { HY2_OPT, readHy2Options } from "./hysteria2.ts";

/** Canonical `host:port` formatting with `[ipv6]:port` brackets for raw IPv6 literals. */
export function formatProxyHostPort(host: string, port: number): string {
  const trimmed = host.trim();
  const formattedHost = trimmed.includes(":") && !(trimmed.startsWith("[") && trimmed.endsWith("]"))
    ? `[${trimmed}]`
    : trimmed;
  return `${formattedHost}:${port}`;
}

/** Whether exporting with full credentials includes any password or HY2 obfs-password. */
export function proxyHasExportCredentials(
  p: Pick<ProxyEntry, "kind" | "username" | "password" | "provider_options">,
): boolean {
  if (p.username || p.password) return true;
  if (p.kind !== "hy2") return false;
  return Boolean(readHy2Options(p.provider_options).obfsPassword || p.provider_options?.[HY2_OPT.obfsPassword]);
}

/** Export one proxy line in bulk-import format (`hy2://...` preserves IPv6 brackets and options). */
export function formatProxyExportLine(
  p: Pick<ProxyEntry, "name" | "kind" | "host" | "port" | "username" | "password" | "provider_options">,
  includeCredentials: boolean,
): string {
  const hostPort = formatProxyHostPort(p.host, p.port);
  let auth = "";
  if (includeCredentials) {
    if (p.kind === "hy2") {
      if (p.username && p.password) auth = `${encodeURIComponent(p.username)}:${encodeURIComponent(p.password)}@`;
      else if (p.username) auth = `${encodeURIComponent(p.username)}:@`;
      else if (p.password) auth = `${encodeURIComponent(p.password)}@`;
    } else if (p.username || p.password) {
      auth = `${encodeURIComponent(p.username)}:${encodeURIComponent(p.password)}@`;
    }
  }

  let query = "";
  if (p.kind === "hy2") {
    const hy2 = readHy2Options(p.provider_options);
    const params: string[] = [];
    if (hy2.sni) params.push(`sni=${encodeURIComponent(hy2.sni)}`);
    if (hy2.insecure) params.push("insecure=1");
    if (hy2.obfs === "salamander") {
      params.push("obfs=salamander");
      if (includeCredentials && hy2.obfsPassword) params.push(`obfs-password=${encodeURIComponent(hy2.obfsPassword)}`);
    }
    if (hy2.pinSha256) params.push(`pinSHA256=${encodeURIComponent(hy2.pinSha256)}`);
    if (params.length > 0) query = `/?${params.join("&")}`;
  }

  const base = `${p.kind}://${auth}${hostPort}${query}`;
  const cleanName = (p.name ?? "").replace(/[\r\n]+/g, " ").trim();
  const bareHostPort = `${p.host.trim()}:${p.port}`;
  const named = Boolean(cleanName && cleanName !== bareHostPort && cleanName !== hostPort);
  return named ? `${base}  # ${cleanName}` : base;
}
