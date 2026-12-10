import type { ProviderDefaults, TnbExtractRequest } from "../../../entities/proxy";
import { extractServerUrl } from "./ProviderEndpointFields";
import type { TnbGeo } from "./TnbGeoFields";

export type TnbDraft = Omit<TnbExtractRequest, "count" | "ttl" | "geo"> & TnbGeo & {
  count: string;
  ttl: string;
};

const TNB_MAX_SESSION_MINUTES = 180;

export function tnbGeoDefaults(defaults: Pick<ProviderDefaults, "country" | "state" | "city">): TnbGeo {
  const location = (code: string) => code.trim() ? { code: code.trim(), label: code.trim() } : null;
  const country = location(defaults.country);
  const region = country && location(defaults.state);
  return { country, region, city: region && location(defaults.city) };
}

/** UI validation keeps a bad request editable; the backend validates it again. */
export function tnbRequest(draft: TnbDraft): TnbExtractRequest | null {
  const count = Number(draft.count), ttl = Number(draft.ttl);
  if (!/^\d+$/.test(draft.count) || !Number.isInteger(count) || count < 1 || count > 1000) return null;
  if (!/^\d+$/.test(draft.ttl) || !Number.isInteger(ttl) || ttl < 0 || ttl > TNB_MAX_SESSION_MINUTES) return null;
  const endpoint = extractServerUrl(draft.server);
  let server: URL;
  try { server = new URL(endpoint); } catch { return null; }
  if (!["http:", "https:"].includes(server.protocol) || server.username || server.password || server.search || server.hash || !["/", "/gen"].includes(server.pathname)) return null;
  if (!/^[A-Za-z0-9_-]{1,64}$/.test(draft.plan_name.trim())) return null;
  const optional = [draft.country?.code, draft.region?.code, draft.city?.code, draft.pool, draft.isp, draft.asn, draft.ip, draft.sid];
  if (optional.some((s) => s !== undefined && (s.length > 256 || /\p{Cc}/u.test(s)))) return null;
  const country = draft.country?.code, region = draft.region?.code, city = draft.city?.code;
  if ((region && !country) || (city && !region)) return null;
  if ([country, region, city].filter(Boolean).join("_").length > 256) return null;
  const firstHop = draft.route === "first_hop" ? draft.first_hop_proxy_id?.trim() : undefined;
  return {
    server: endpoint, plan_name: draft.plan_name.trim(), provider_name: draft.provider_name?.trim() || undefined, kind: draft.kind,
    count, ttl, pre: ttl > 0 && draft.pre, route: draft.route,
    ...(firstHop ? { first_hop_proxy_id: firstHop } : {}),
    use_api_credentials: !!draft.use_api_credentials, use_proxy_credentials: !!draft.use_proxy_credentials,
    // TNB's public export formatter keeps selected levels and normalizes hyphens.
    geo: [country, region, city].filter((code): code is string => !!code).map((code) => code.replace(/-/g, "_")).join("_"),
    ...Object.fromEntries((["pool", "isp", "asn", "ip", "sid"] as const).map((key) => [key, draft[key]?.trim() || undefined])),
  };
}

export function tnbErrorText(t: (key: string) => string, error: unknown): string {
  switch (String(error instanceof Error ? error.message : error)) {
    case "tnb_api_credentials_required": case "tnb_proxy_credentials_required": return t("provider.credentialsRequired");
    case "tnb_credentials_unavailable": return t("provider.credentialsUnavailable");
    case "tnb_auth_required": return t("provider.authFailed");
    case "tnb_invalid_request": return t("tnb.errorInvalid");
    case "tnb_timeout": return t("tnb.errorTimeout");
    case "tnb_route_failed": return t("tnb.errorRoute");
    case "tnb_http_status": return t("tnb.errorHttp");
    case "tnb_whitelist_required": return t("tnb.errorWhitelist");
    case "tnb_response_too_large": return t("tnb.errorLarge");
    case "tnb_invalid_response": return t("tnb.errorResponse");
    case "tnb_no_proxies": return t("tnb.errorEmpty");
    case "tnb_busy": return t("tnb.errorBusy");
    default: return t("tnb.errorRequest");
  }
}
