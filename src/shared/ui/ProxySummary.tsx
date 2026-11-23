import type { ProxyEntry, ProxyTestSnapshot } from "../../entities/proxy";
import { useT } from "../i18n";
import { proxyLocation, proxyOptionLabel, proxySummaryLabel } from "../lib/proxyLocation";
import { CountryFlag } from "./CountryFlag";

export { proxyLocation };
export { proxyOptionLabel, proxySummaryLabel };

export function ProxyLocation({ location, unknown, wrap = false }: { location: ReturnType<typeof proxyLocation>; unknown?: string; wrap?: boolean }) {
  if (!location) return <span className="shrink-0 text-text-soft-400">{unknown ?? "—"}</span>;
  return <span className={`inline-flex min-w-0 items-center gap-1.5 ${wrap ? "max-w-full flex-wrap" : ""}`}>
    <CountryFlag cc={location.code} height={14} />
    <span className="shrink-0 rounded-chip-sm bg-bg-weak-50 px-1 py-0.5 text-micro font-medium text-text-sub-600">{location.code}</span>
    <span className={wrap ? "break-words whitespace-normal" : "truncate"} title={location.label}>{location.label}</span>
  </span>;
}

export function ProxySummary({ proxy, snapshot, wrap = false }: { proxy: ProxyEntry; snapshot?: ProxyTestSnapshot; wrap?: boolean }) {
  const t = useT();
  const location = proxyLocation(proxy, snapshot);
  const label = proxySummaryLabel(proxy);
  return <span className={`flex min-w-0 items-center gap-1.5 ${wrap ? "max-w-full flex-wrap" : ""}`} title={`${location?.label ?? t("proxyRow.unknownLocation")} ${label}`}>
    <ProxyLocation location={location} unknown={t("proxyRow.unknownLocation")} wrap={wrap} />
    <span className={wrap ? "min-w-0 break-words whitespace-normal" : "min-w-0 truncate"}>{label}</span>
  </span>;
}
