import type { ProxyEntry, ProxyTestSnapshot } from "../../entities/proxy";
import { useT } from "../i18n";
import { proxyLocation, proxyOptionLabel, proxySummaryLabel } from "../lib/proxyLocation";
import { CountryFlag } from "./CountryFlag";

export { proxyLocation };
export { proxyOptionLabel, proxySummaryLabel };

export function ProxyLocation({ location, unknown }: { location: ReturnType<typeof proxyLocation>; unknown?: string }) {
  if (!location) return <span className="min-w-0 truncate text-text-soft-400">{unknown ?? "—"}</span>;
  return <span className="inline-flex min-w-0 max-w-full items-center gap-1.5">
    <CountryFlag cc={location.code} height={14} />
    <span className="shrink-0 rounded-chip-sm bg-bg-weak-50 px-1 py-0.5 text-micro font-medium text-text-sub-600">{location.code}</span>
    <span className="min-w-0 truncate">{location.label}</span>
  </span>;
}

export function ProxySummary({ proxy, snapshot }: { proxy: ProxyEntry; snapshot?: ProxyTestSnapshot }) {
  const t = useT();
  const location = proxyLocation(proxy, snapshot);
  const label = proxySummaryLabel(proxy);
  return <span className="flex min-w-0 max-w-full items-center gap-1.5">
    <ProxyLocation location={location} unknown={t("proxyRow.unknownLocation")} />
    <span className="min-w-0 truncate">{label}</span>
  </span>;
}

/** Shared structured 2-line option rendering for proxy pickers:
 *  line 1 = flag + country code + geo (leaving trailing space for usage/refusal hint),
 *  line 2 = protocol + host:port (and custom name if distinct),
 *  closed trigger = crisp 1-line inline ProxySummary. */
export function proxyPickerOption(proxy: ProxyEntry, snapshot: ProxyTestSnapshot | undefined, unknownLocation: string) {
  const location = proxyLocation(proxy, snapshot);
  const summary = proxySummaryLabel(proxy);
  const content = <ProxyLocation location={location} unknown={unknownLocation} />;
  const triggerContent = <ProxySummary proxy={proxy} snapshot={snapshot} />;
  const description = <span className="mono">{summary}</span>;
  return {
    label: proxyOptionLabel(proxy, snapshot, unknownLocation),
    content,
    triggerContent,
    description,
    keywords: [proxy.name, proxy.host, proxy.country, proxy.kind, location?.code ?? "", location?.label ?? ""].filter(Boolean),
  };
}
