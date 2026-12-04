import { FirstHopSourceField, isManualFirstHop, ManualFirstHopFields } from "../../../shared/ui/FirstHopSourceField";
import { ProviderDefaultsPanel } from "../../../features/manage-proxies/ui/ProviderDefaultsPanel";
import { useEffect, useRef, useState } from "react";
import { Button } from "@proxyshard/shardx-ui-kit";
import {
  defaultProxyChain, proxyChainTest,
  type ProxyChainSettings, type ProxyChainStage,
  type ProxyChainTestKind, type ProxyChainTestResult,
} from "../../../entities/settings";
import { useProfileCountByProxy, useProxy } from "../../../entities/proxy";
import { useSpace } from "../../../entities/space";
import { useT, appLocale } from "../../../shared/i18n";
import { explainError } from "../../../shared/lib/errors";
import { proxyChainErrorText } from "../../../shared/lib/proxyChainError";
import { fmtTs } from "../../../shared/lib/utils";
import { fmtCountry } from "../../../shared/lib/format";
import { SelectField } from "../../../shared/ui/SelectField";
import { ChainRouteSummary } from "../../../shared/ui/ChainRouteSummary";
import { proxyPickerOption } from "../../../shared/ui/ProxySummary";
import { SettingsGroup, type SettingsProps } from "../SettingRow";
import { holdSave } from "../useSettingsDraft";

const DEFAULT = defaultProxyChain();
type Busy = ProxyChainTestKind;

export function ProxySection({ s, setS }: SettingsProps) {
  const t = useT();
  const config = s.proxy_chain ?? DEFAULT;
  const proxies = useProxy((st) => st.proxies);
  const snapshots = useProxy((st) => st.snapshots);
  const proxyStatus = useProxy((st) => st.status);
  const bindingCounts = useProfileCountByProxy();
  const spaceEpoch = useSpace((st) => st.state?.epoch);
  useEffect(() => { void useProxy.getState().init(); }, []);
  const [proxyId, setProxyId] = useState("");
  const selected = proxies.find((p) => p.id === proxyId);
  const context = JSON.stringify([config, selected?.id, spaceEpoch]);
  const sequence = useRef(0);
  const [busy, setBusy] = useState<{ kind: Busy; context: string } | null>(null);
  const [result, setResult] = useState<{ value: ProxyChainTestResult; context: string } | null>(null);
  const [error, setError] = useState<{ text: string; context: string } | null>(null);
  // Neither a reply for an older draft nor one from another space may replace this page's facts.
  useEffect(() => () => { sequence.current++; }, [context]);
  const pending = busy?.context === context ? busy.kind : null;
  const shown = result?.context === context ? result.value : null;
  const failure = error?.context === context ? error.text : null;
  const patch = (value: Partial<ProxyChainSettings>) => {
    sequence.current++;
    setS({ ...s, proxy_chain: { ...config, ...value, invalid: false } });
  };

  const test = async (kind: ProxyChainTestKind) => {
    const request = ++sequence.current;
    setBusy({ kind, context });
    setError(null);
    setResult(null);
    try {
      const value = await proxyChainTest(
        kind,
        kind === "windows" ? DEFAULT : config,
        undefined,
        kind === "profile" ? selected?.id : undefined,
      );
      if (sequence.current === request) setResult({ value, context });
    } catch (e) {
      if (sequence.current === request) setError({ text: explainError(e) ?? String(e), context });
    } finally {
      if (sequence.current === request) setBusy(null);
    }
  };

  const firstHopTestButton = config.enabled ? (
    <Button variant="neutral" mode="stroke" size="xsmall" disabled={!!pending} isLoading={pending === "system"} onClick={() => void test("system")}>
      {t("proxyChain.testSystem")}
    </Button>
  ) : null;

  return (
    <div className="flex flex-col gap-[32px]">
      <SettingsGroup title={t("provider.defaultsTitle")}>
        <details data-provider-defaults-disclosure data-tour="provider-defaults" className="group/provider-defaults">
          <summary className="cursor-pointer list-none py-2 text-ui text-text-strong-950 [&::-webkit-details-marker]:hidden">
            <span className="inline-flex items-center gap-2">
              <span className="text-text-soft-400 transition-transform group-open/provider-defaults:rotate-90">›</span>
              {t("provider.defaultsTitle")}
            </span>
          </summary>
          <div className="py-4"><ProviderDefaultsPanel /></div>
        </details>
      </SettingsGroup>

      <SettingsGroup title={t("proxyChain.configTitle")} help={t("proxyChain.testsHelp")}>
        <div className="flex flex-wrap items-center justify-between gap-2 py-3">
          <p className="m-0 min-w-0 flex-1 text-help text-text-sub-600">{t("proxyChain.systemRoutingHelp")}</p>
          <div className="flex shrink-0 flex-wrap items-center gap-2">
            <Button variant="neutral" mode="stroke" size="xsmall" disabled={!!pending} isLoading={pending === "local"} onClick={() => void test("local")}>{t("proxyChain.testLocal")}</Button>
            <Button variant="neutral" mode="stroke" size="xsmall" disabled={!!pending} isLoading={pending === "windows"} onClick={() => void test("windows")}>{t("proxyChain.testWindows")}</Button>
          </div>
        </div>

        <div className="flex flex-col gap-3 border-t border-stroke-soft-200 py-3" data-setting="proxy-chain-mode">
          <div className="text-ui text-text-strong-950">{t("proxyChain.firstHopLabel")}</div>
          <div className="w-full max-w-[600px]">
            <FirstHopSourceField
              config={config}
              onChange={patch}
              sourceAction={config.mode === "system" ? firstHopTestButton : undefined}
              nodeAction={config.mode === "selected" ? firstHopTestButton : undefined}
            />
          </div>
          {isManualFirstHop(config) && (
            <div className="flex w-full max-w-[600px] flex-col gap-2 sm:flex-row sm:items-start">
              <div className="min-w-0 flex-1">
                <ManualFirstHopFields
                  config={config}
                  onChange={patch}
                  onPortInvalid={(bad) => holdSave("proxy_chain.port", bad ? t("numField.invalidRange", { min: 1, max: 65535 }) : null)}
                />
              </div>
              {firstHopTestButton && <div className="shrink-0 sm:pt-[24px]">{firstHopTestButton}</div>}
            </div>
          )}
          <p className="m-0 text-help text-text-sub-600" data-chain-tcp-note>{t("proxyChain.tcpOnly")}</p>
        </div>

        <div className="flex flex-col gap-2 border-t border-stroke-soft-200 py-3" data-setting="proxy-chain-saved-proxy">
          <div className="flex flex-col gap-1">
            <p id="proxy-chain-saved-proxy-title" className="m-0 text-ui text-text-strong-950">{t("proxyChain.savedProxy")}</p>
            <p id="proxy-chain-saved-proxy-help" className="m-0 text-help text-text-sub-600">{t("proxyChain.savedProxyHelp")}</p>
          </div>
          <div className="flex w-full max-w-[600px] items-center gap-2">
            <div className="min-w-0 flex-1">
              <SelectField
                aria-label={t("proxyChain.savedProxy")}
                aria-describedby="proxy-chain-saved-proxy-help"
                value={selected?.id ?? ""}
                placeholder={t("proxyChain.chooseSavedProxy")}
                isSearchable
                searchPlaceholder={t("proxySelect.searchPlaceholder")}
                listMaxWidth={560}
                options={[
                  { value: "", label: t("proxyChain.chooseSavedProxy") },
                  ...(proxyStatus === "loading" ? [] : proxies.map((p) => {
                    const count = bindingCounts[p.id] ?? 0;
                    const used = count === 1
                      ? t("proxyRow.usedByOne")
                      : count > 1 ? t("proxyRow.usedByMany", { n: count }) : undefined;
                    return {
                      value: p.id,
                      ...proxyPickerOption(p, snapshots[p.id], t("proxyRow.unknownLocation")),
                      hint: used,
                    };
                  })),
                ]}
                onChange={(id) => { sequence.current++; setProxyId(id); }}
              />
            </div>
            <div className="shrink-0">
              <Button variant="neutral" mode="stroke" size="xsmall" disabled={!!pending || !selected} isLoading={pending === "profile"} aria-describedby="proxy-chain-saved-proxy-title" onClick={() => void test("profile")}>
                {t("proxyChain.testSavedProxy")}
              </Button>
            </div>
          </div>
        </div>

        {failure && <p role="alert" className="m-0 pb-3 text-help text-error-text" data-chain-error>{failure}</p>}
        {shown && <ChainResult result={shown} />}
      </SettingsGroup>
    </div>
  );
}

function ChainResult({ result }: { result: ProxyChainTestResult }) {
  const t = useT();
  const windows = result.kind === "windows";
  const exitLabel = windows ? t("proxyChain.windowsExitIp")
    : result.kind === "system" ? t("proxyChain.systemExitIp")
    : result.kind === "local" ? t("proxyChain.localExitIp") : t("proxyChain.exitIp");
  const exitError = result.route_ready === true && (result.exit_error_code === "proxy_chain_profile_geo_failed" || result.exit_error_code === "proxy_chain_system_geo_failed") ? t("proxyChain.readyGeoUnknown")
    : result.exit_error_code === "proxy_chain_system_geo_failed" ? windows ? t("proxyChain.windowsGeoFailed") : t("proxyChain.systemGeoFailed")
    : result.exit_error_code === "proxy_chain_profile_geo_failed" ? t("proxyChain.profileGeoFailed")
    : result.exit_error_code === "proxy_chain_local_geo_failed" ? t("proxyChain.localGeoFailed") : result.exit_error;
  // A stale or mismatched Geo response must not lend a location to another IP.
  const geo = result.exit_ip && !exitError && result.exit_geo?.ip === result.exit_ip ? result.exit_geo : null;
  const location = geo ? [...new Set([
    geo.country_code ? fmtCountry(geo.country_code) : geo.country,
    geo.region, geo.city,
  ].map((part) => part.trim()).filter(Boolean))].join(", ") : "";
  const missingExit = exitError ? t("proxyChain.exitUnavailable") : t("proxyChain.stageUntested");
  const exitIp = exitError ? null : result.exit_ip;
  const stage = (value?: ProxyChainStage | null) => value?.state === "ok"
    ? value.latency_ms != null ? t("proxyChain.stageLatency", { ms: value.latency_ms }) : t("proxyChain.stageOk")
    : value?.state === "failed" ? t("proxyChain.stageFailed") : t("proxyChain.stageUntested");
  const time = result.tested_at.startsWith("@") ? fmtTs(result.tested_at) : new Date(result.tested_at).toLocaleString(appLocale());
  const rows = [
    { id: "local", label: t("proxyChain.localNetwork"), value: stage(result.local_network), detail: result.local_network },
    { id: "system", label: windows ? t("proxyChain.windowsProxy") : result.route ? t("proxyChain.firstRoute") : t("proxyChain.systemProxy"), value: stage(result.system_proxy), detail: result.system_proxy },
    { id: "profile", label: t("proxyChain.profileProxy"), value: stage(result.profile_proxy), detail: result.profile_proxy },
  ];
  return (
    <div data-chain-result role="status" aria-live="polite" className="pb-3 text-help text-text-sub-600">
      <ChainRouteSummary route={result.route} firstHopError={result.first_hop_error_code} />
      <dl className="m-0 flex flex-col gap-2">
        {result.proxy_kind && <div className="flex flex-wrap gap-2"><dt>{t("proxyChain.proxyType")}</dt><dd className="m-0">{result.proxy_kind.toUpperCase()}</dd></div>}
        {result.proxy_address && <div className="flex flex-wrap gap-2"><dt>{windows ? t("proxyChain.windowsProxyAddress") : t("proxyChain.firstProxyAddress")}</dt><dd className="mono m-0 break-all">{result.proxy_address}</dd></div>}
        {result.profile_proxy_address && <div className="flex flex-wrap gap-2"><dt>{t("proxyChain.profileProxyAddress")}</dt><dd className="mono m-0 break-all">{result.profile_proxy_address}</dd></div>}
        {result.resolved_for && <div className="break-all">{t("proxyChain.resolvedFor")}: {result.resolved_for}</div>}
        {result.source && !result.route && <div>{t("proxyChain.source", { source: result.source })}</div>}
        {result.profile_name && <div className="flex flex-wrap gap-2"><dt>{t("proxyChain.profile")}</dt><dd className="m-0 break-all">{result.profile_name}</dd></div>}
        {rows.map((row) => {
          const error = proxyChainErrorText(t, row.detail);
          return (
            <div key={row.id} data-chain-stage={row.id} className="flex flex-wrap gap-2">
              <dt>{row.label}</dt>
              <dd className={`m-0 min-w-0 ${row.detail?.state === "failed" ? "text-error-text" : "text-text-strong-950"}`}>
                {row.value}
                {error && <span className="block break-words">{error}</span>}
                {row.detail?.error_code && <code className="block break-all">{row.detail.error_code}</code>}
              </dd>
            </div>
          );
        })}
        <div data-chain-exit className="flex flex-wrap gap-2"><dt>{exitLabel}</dt><dd className="mono m-0 break-all">{exitIp || missingExit}</dd></div>
        <div data-chain-location className="flex flex-wrap gap-2"><dt>{t("proxyChain.exitLocation")}</dt><dd className="m-0 break-words">{location || (exitIp ? t("proxyChain.locationNotReturned") : missingExit)}</dd></div>
        {geo?.provider && <div data-chain-geo-source className="flex flex-wrap gap-2"><dt>{t("proxyChain.geoProvider")}</dt><dd className="m-0 break-all">{geo.provider}</dd></div>}
        {result.kind === "system" && <div data-chain-exit-scope>{t("proxyChain.systemExitHelp")}</div>}
        {exitError && <div className={result.route_ready === true ? "text-warning-text" : "text-error-text"} data-chain-exit-error>{exitError}</div>}
        {result.total_ms != null && <div className="flex flex-wrap gap-2"><dt>{t("proxyChain.totalLatency")}</dt><dd className="m-0">{t("proxyChain.milliseconds", { ms: result.total_ms })}</dd></div>}
        <div className="flex flex-wrap gap-2"><dt>{t("proxyChain.testedAt")}</dt><dd className="m-0">{time}</dd></div>
      </dl>
    </div>
  );
}
