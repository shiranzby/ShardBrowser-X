import { Checkbox, Input, Select } from "@proxyshard/shardx-ui-kit";
import { useT } from "../../../shared/i18n";
import type { ProviderDefaults, TnbExtractRequest } from "../../../entities/proxy";
import { TnbGeoFields, type TnbGeo } from "./TnbGeoFields";
import { ProviderSessionFields } from "./ProviderSessionFields";

export type TnbDraft = Omit<TnbExtractRequest, "count" | "ttl" | "geo"> & TnbGeo & {
  count: string;
  ttl: string;
};

const TNB_MAX_SESSION_MINUTES = 180;

export function tnbDefaultTtl(defaults: Pick<ProviderDefaults, "session_type" | "session_minutes">): string {
  return defaults.session_type === "sticky" ? String(Math.min(defaults.session_minutes, TNB_MAX_SESSION_MINUTES)) : "0";
}

export const newTnbDraft = (): TnbDraft => ({
  server: "http://usdata.adv.tnbproxy.com:9090", plan_name: "advanced_traffic", provider_name: "", kind: "http",
  count: "1", ttl: String(TNB_MAX_SESSION_MINUTES), pre: false, route: "direct", country: null, region: null, city: null,
  pool: "", isp: "", asn: "", ip: "", sid: "",
});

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
  let server: URL;
  try { server = new URL(draft.server.trim()); } catch { return null; }
  if (!["http:", "https:"].includes(server.protocol) || server.username || server.password || server.search || server.hash || !["/", "/gen"].includes(server.pathname)) return null;
  if (!/^[A-Za-z0-9_-]{1,64}$/.test(draft.plan_name.trim())) return null;
  const optional = [draft.country?.code, draft.region?.code, draft.city?.code, draft.pool, draft.isp, draft.asn, draft.ip, draft.sid];
  if (optional.some((s) => s !== undefined && (s.length > 256 || /\p{Cc}/u.test(s)))) return null;
  const country = draft.country?.code, region = draft.region?.code, city = draft.city?.code;
  if ((region && !country) || (city && !region)) return null;
  if ([country, region, city].filter(Boolean).join("_").length > 256) return null;
  return {
    server: draft.server.trim(), plan_name: draft.plan_name.trim(), provider_name: draft.provider_name?.trim() || undefined, kind: draft.kind,
    count, ttl, pre: draft.pre, route: draft.route,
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

export function TnbExtractForm({ value, onChange, disabled, error }: {
  value: TnbDraft;
  onChange: (next: TnbDraft) => void;
  disabled: boolean;
  error: string | null;
}) {
  const t = useT();
  const set = <K extends keyof TnbDraft>(key: K, next: TnbDraft[K]) => onChange({ ...value, [key]: next });
  const rotating = value.ttl === "0";
  return (
    <div className="flex flex-col gap-3" data-tnb-form>
      <Input label={t("tnb.server")} inputSize="xsmall" value={value.server} disabled={disabled} onChange={(e) => onChange({ ...value, server: e.target.value, country: null, region: null, city: null })} />
      <TnbGeoFields server={value.server} route={value.route} value={value} disabled={disabled} onChange={(geo) => onChange({ ...value, ...geo })} />
      <p className="m-0 text-secondary text-text-soft-400">{t("tnbGeo.hint")}</p>
      <ProviderSessionFields alternate="rotating" mode={rotating ? "rotating" : "sticky"}
        minutes={value.ttl} count={value.count} maxMinutes={TNB_MAX_SESSION_MINUTES} disabled={disabled}
        onMode={(mode) => set("ttl", mode === "rotating" ? "0" : String(TNB_MAX_SESSION_MINUTES))}
        onMinutes={(minutes) => set("ttl", minutes)} onCount={(count) => set("count", count)} />
      <Select label={t("tnb.route")} size="xsmall" value={value.route} disabled={disabled} onChange={(v) => set("route", v as TnbDraft["route"])} options={[{ value: "direct", label: t("tnb.direct") }, { value: "first_hop", label: t("tnb.firstHop") }]} />
      <p className="m-0 text-secondary text-text-sub-600">{value.route === "first_hop" ? t("tnb.firstHopHint") : t("tnb.directHint")}</p>
      <p className="m-0 text-secondary text-text-sub-600">{t("tnb.whitelist")}</p>
      <div className="grid grid-cols-2 gap-3">
        <Checkbox label={t("provider.useApi")} checked={!!value.use_api_credentials} disabled={disabled} onCheckedChange={(v) => set("use_api_credentials", v)} />
        <Checkbox label={t("provider.useProxy")} checked={!!value.use_proxy_credentials} disabled={disabled} onCheckedChange={(v) => set("use_proxy_credentials", v)} />
      </div>
      <p className="m-0 text-help text-text-sub-600">{t("provider.authSeparation")}</p>
      <details>
        <summary className="cursor-pointer text-ui text-text-sub-600">{t("tnb.advanced")}</summary>
        <div className="mt-3 grid grid-cols-2 gap-3">
          <Input label={t("tnb.plan")} inputSize="xsmall" value={value.plan_name} disabled={disabled} onChange={(e) => set("plan_name", e.target.value)} />
          <Select label={t("tnb.protocol")} size="xsmall" value={value.kind} disabled={disabled} onChange={(v) => set("kind", v as TnbDraft["kind"])} options={[{ value: "http", label: "HTTP" }, { value: "socks5", label: "SOCKS5" }]} />
          <Input label={t("tnb.pool")} inputSize="xsmall" value={value.pool ?? ""} disabled={disabled} onChange={(e) => set("pool", e.target.value)} />
          <Input label={t("tnb.isp")} inputSize="xsmall" value={value.isp ?? ""} disabled={disabled} onChange={(e) => set("isp", e.target.value)} />
          <Input label={t("tnb.asn")} inputSize="xsmall" value={value.asn ?? ""} disabled={disabled} onChange={(e) => set("asn", e.target.value)} />
          <Input label={t("tnb.ip")} inputSize="xsmall" value={value.ip ?? ""} disabled={disabled} onChange={(e) => set("ip", e.target.value)} />
          <Input label={t("tnb.sid")} inputSize="xsmall" value={value.sid ?? ""} disabled={disabled} onChange={(e) => set("sid", e.target.value)} />
          <Checkbox label={t("tnb.pre")} checked={value.pre} disabled={disabled} onCheckedChange={(checked) => set("pre", checked)} />
        </div>
      </details>
      {error && <p role="alert" className="m-0 text-secondary text-error-text">{error}</p>}
    </div>
  );
}
