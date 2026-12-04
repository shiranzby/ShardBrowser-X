import { useEffect, useMemo } from "react";
import { useProxy, type TnbExtractRequest } from "../../../entities/proxy";
import { useT } from "../../../shared/i18n";
import { ProxySummary, proxyPickerOption } from "../../../shared/ui/ProxySummary";
import { SelectField } from "../../../shared/ui/SelectField";

/** Shared extraction-route selector (Direct / Windows system proxy / Saved first-hop proxy).
 *  Reveals a searchable saved proxy selector when `first_hop` is chosen. */
export function ExtractRouteField({
  route,
  firstHopProxyId,
  disabled,
  layout = "grid",
  onRouteChange,
  onFirstHopProxyIdChange,
}: {
  route: TnbExtractRequest["route"];
  firstHopProxyId: string;
  disabled?: boolean;
  layout?: "fields" | "grid";
  onRouteChange: (route: TnbExtractRequest["route"]) => void;
  onFirstHopProxyIdChange: (proxyId: string) => void;
}) {
  const t = useT();
  const proxies = useProxy((s) => s.proxies);
  const snapshots = useProxy((s) => s.snapshots);
  useEffect(() => {
    void useProxy.getState().init();
  }, []);

  const routeOptions = useMemo(
    () => [
      { value: "direct" as const, label: t("tnb.direct") },
      { value: "system" as const, label: t("tnb.system") },
      { value: "first_hop" as const, label: t("tnb.firstHop") },
    ],
    [t],
  );

  const firstHopOptions = useMemo(
    () => [
      { value: "", label: t("provider.extractFirstHopPlaceholder") },
      ...proxies.map((proxy) => ({
        value: proxy.id,
        ...proxyPickerOption(proxy, snapshots[proxy.id], t("proxyRow.unknownLocation")),
        triggerContent: <ProxySummary proxy={proxy} snapshot={snapshots[proxy.id]} />,
      })),
    ],
    [proxies, snapshots, t],
  );

  const selectedFirstHop = proxies.some((proxy) => proxy.id === firstHopProxyId)
    ? firstHopProxyId
    : "";

  const handleRouteChange = (next: TnbExtractRequest["route"]) => {
    onRouteChange(next);
    if (next === "first_hop" && !selectedFirstHop && proxies.length > 0) {
      onFirstHopProxyIdChange(proxies[0].id);
    }
  };

  const fields = (
    <>
      <SelectField
        label={t("tnb.route")}
        value={route}
        disabled={disabled}
        options={routeOptions}
        onChange={handleRouteChange}
      />
      {route === "first_hop" && (
        <SelectField
          label={t("provider.extractFirstHopProxy")}
          value={selectedFirstHop}
          disabled={disabled}
          isSearchable
          searchPlaceholder={t("proxySelect.searchPlaceholder")}
          listMaxWidth={560}
          options={firstHopOptions}
          onChange={onFirstHopProxyIdChange}
        />
      )}
    </>
  );

  if (layout === "fields") return fields;
  return (
    <div className="grid min-w-0 grid-cols-1 items-start gap-3 sm:grid-cols-2">
      {fields}
    </div>
  );
}
