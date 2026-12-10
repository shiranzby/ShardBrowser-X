import { Button, Input, Switch } from "@proxyshard/shardx-ui-kit";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { proxyBulkParse, readHy2Options, useProfileCountByProxy, useProxy } from "../../entities/proxy";
import type { ProxyChainSettings } from "../../entities/settings";
import { useT } from "../i18n";
import { clip } from "../lib/clipboard";
import { NumField } from "./NumField";
import { proxyPickerOption } from "./ProxySummary";
import { SelectField } from "./SelectField";

type FirstHopMode = ProxyChainSettings["mode"];
type FirstHopFieldsProps = {
  config: ProxyChainSettings;
  onChange: (patch: Partial<ProxyChainSettings>) => void;
  disabled?: boolean;
};

export function isManualFirstHop(config: ProxyChainSettings) {
  return config.enabled && (config.mode === "http" || config.mode === "https" || config.mode === "socks5" || config.mode === "hy2");
}

/** Shared global first-hop choice. A library reference never copies credentials into settings. */
export function FirstHopSourceField({
  config,
  onChange,
  disabled = false,
  sourceAction,
  nodeAction,
}: FirstHopFieldsProps & {
  sourceAction?: ReactNode;
  nodeAction?: ReactNode;
}) {
  const t = useT();
  const proxies = useProxy((s) => s.proxies);
  const snapshots = useProxy((s) => s.snapshots);
  const proxyStatus = useProxy((s) => s.status);
  const bindingCounts = useProfileCountByProxy();
  useEffect(() => { void useProxy.getState().init(); }, []);
  const chooseMode = (mode: FirstHopMode) => onChange({ mode, enabled: mode !== "direct" });
  return <div className="flex min-w-0 flex-col gap-2" data-global-first-hop>
    <p className="m-0 text-help text-text-sub-600">{t("proxyChain.firstSource")}</p>
    <div className="flex min-w-0 items-center gap-2">
      <div className="min-w-0 flex-1">
        <SelectField aria-label={t("proxyChain.mode")}
          value={config.enabled ? config.mode : "direct"} disabled={disabled}
          options={[
            { value: "direct", label: t("proxyChain.modeDirect") },
            { value: "system", label: t("proxyChain.modeSystem") },
            { value: "selected", label: t("proxyChain.modeSelected") },
            { value: "http", label: t("proxyChain.modeHttp") },
            { value: "https", label: t("proxyChain.modeHttps") },
            { value: "socks5", label: t("proxyChain.modeSocks") },
            { value: "hy2", label: t("proxyChain.modeHy2") },
          ]}
          onChange={chooseMode} />
      </div>
      {config.enabled && config.mode === "system" && sourceAction && <div className="shrink-0">{sourceAction}</div>}
    </div>
    {config.enabled && config.mode === "selected" && proxyStatus === "loading" && <p className="m-0 text-help text-text-sub-600">{t("proxyChain.loadingFirst")}</p>}
    {config.enabled && config.mode === "selected" && proxyStatus !== "loading" && (
      <div className="flex min-w-0 items-center gap-2">
        <div className="min-w-0 flex-1">
          <SelectField aria-label={t("proxyChain.selectedFirst")}
            disabled={disabled} value={config.selected_proxy_id ?? ""}
            isSearchable searchPlaceholder={t("proxySelect.searchPlaceholder")} listMaxWidth={560}
            options={[{ value: "", label: t("proxyChain.selectFirst") }, ...proxies.map((p) => {
              const count = bindingCounts[p.id] ?? 0;
              return {
                value: p.id,
                ...proxyPickerOption(p, snapshots[p.id], t("proxyRow.unknownLocation")),
                hint: count === 1 ? t("proxyRow.usedByOne") : count > 1 ? t("proxyRow.usedByMany", { n: count }) : undefined,
              };
            })]}
            onChange={(selected_proxy_id: string) => onChange({ selected_proxy_id })} />
        </div>
        {nodeAction && <div className="shrink-0">{nodeAction}</div>}
      </div>
    )}
    {config.enabled && config.mode === "selected" && proxyStatus === "ready" && proxies.length === 0 && <p className="m-0 text-help text-warning-text">{t("proxyChain.noFirstProxy")}</p>}
    <p className="m-0 text-help text-text-sub-600">{t("proxyChain.defaultFirstHelp")}</p>
  </div>;
}

export function ManualFirstHopFields({ config, onChange, disabled, onPortInvalid }: FirstHopFieldsProps & {
  onPortInvalid: (invalid: boolean) => void;
}) {
  const t = useT();
  const [pasteError, setPasteError] = useState(false);
  const pasteRequest = useRef(0);
  useEffect(() => () => { pasteRequest.current++; }, [config.mode, disabled]);
  const paste = async () => {
    const request = ++pasteRequest.current;
    setPasteError(false);
    try {
      const kind = config.mode === "http" || config.mode === "https" || config.mode === "hy2" ? config.mode : "socks5";
      const entries = await proxyBulkParse(await clip.read(), kind);
      if (request !== pasteRequest.current) return;
      const entry = entries[0];
      if (entries.length !== 1 || !entry.host || !entry.port) {
        setPasteError(true);
        return;
      }
      if (entry.kind === "hy2") {
        const hy2 = readHy2Options(entry.provider_options);
        onChange({
          mode: "hy2", host: entry.host, port: entry.port,
          username: entry.username, password: entry.password || null,
          hy2_sni: hy2.sni,
          hy2_insecure: hy2.insecure,
          hy2_obfs: hy2.obfs,
          hy2_obfs_password: hy2.obfsPassword || null,
          hy2_pin_sha256: hy2.pinSha256,
        });
      } else {
        onChange({
          mode: entry.kind, host: entry.host, port: entry.port,
          username: entry.username, password: entry.password || null,
        });
      }
    } catch {
      if (request === pasteRequest.current) setPasteError(true);
    }
  };

  return <fieldset disabled={disabled} className="m-0 flex min-w-0 flex-col gap-2 border-0 p-0" data-manual-first-hop>
    <div className="flex flex-wrap items-center gap-2">
      <Button size="xsmall" variant="neutral" mode="stroke" onClick={() => void paste()}>{t("proxyChain.pasteProxy")}</Button>
      {pasteError && <span role="alert" className="text-help text-error-text">{t("proxyChain.pasteFailed")}</span>}
    </div>
    <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,0.55fr)] items-start gap-2">
      <Input label={t("proxyChain.host")} inputSize="xsmall" wrapperClassName="gap-[6px]" technical value={config.host}
        placeholder={t("proxyChain.hostPlaceholder")} onChange={(e) => onChange({ host: e.target.value })} />
      <NumField label={t("proxyChain.port")} value={config.port || null} min={1} max={65535}
        onClear={() => onChange({ port: 0 })} placeholder={t("proxyChain.portPlaceholder")}
        onChange={(port) => onChange({ port })} onInvalid={onPortInvalid} />
    </div>
    <div className="grid grid-cols-2 items-start gap-2">
      <Input label={t("proxyChain.username")} inputSize="xsmall" technical value={config.username}
        placeholder={t("proxyChain.usernamePlaceholder")} autoComplete="off" onChange={(e) => onChange({ username: e.target.value })} />
      <Input label={t("proxyChain.password")} inputSize="xsmall" secret type="password" autoComplete="new-password"
        value={config.password ?? ""} placeholder={t("proxyChain.passwordPlaceholder")}
        onChange={(e) => onChange({ password: e.target.value || undefined })} />
    </div>
    {config.password === null && config.password_saved ? (
      <div className="flex flex-wrap items-center gap-2">
        <p className="m-0 text-help text-text-sub-600">{t("proxyChain.passwordCleared")}</p>
        <Button variant="neutral" mode="ghost" size="xsmall" onClick={() => onChange({ password: undefined })}>{t("proxyChain.keepPassword")}</Button>
      </div>
    ) : config.password_saved ? (
      <div className="flex flex-wrap items-center gap-2">
        <p className="m-0 text-help text-text-sub-600">{t("proxyChain.passwordSaved")}</p>
        <Button variant="neutral" mode="ghost" size="xsmall" onClick={() => onChange({ password: null })}>{t("proxyChain.clearPassword")}</Button>
      </div>
    ) : <p className="m-0 text-help text-text-sub-600">{t("proxyChain.passwordHelp")}</p>}
    {config.mode === "hy2" && (
      <div className="flex flex-col gap-2 rounded-surface border border-stroke-soft-200 p-2.5" data-manual-hy2-fields>
        <div className="grid grid-cols-2 items-center gap-2">
          <Input
            label={t("hy2.sniLabel")}
            inputSize="xsmall"
            wrapperClassName="gap-[6px]"
            technical
            value={config.hy2_sni ?? ""}
            placeholder={config.host || "example.com"}
            onChange={(e) => onChange({ hy2_sni: e.target.value })}
          />
          <div className="flex items-center justify-between gap-2 pt-4">
            <span className="text-secondary text-text-strong-950">{t("hy2.insecureLabel")}</span>
            <Switch
              aria-label={t("hy2.insecureLabel")}
              checked={Boolean(config.hy2_insecure)}
              onChange={(hy2_insecure) => onChange({ hy2_insecure })}
            />
          </div>
        </div>
        <div className="grid grid-cols-2 items-start gap-2">
          <SelectField
            label={t("hy2.obfsLabel")}
            value={(config.hy2_obfs ?? "").toLowerCase() === "salamander" ? "salamander" : ""}
            onChange={(hy2_obfs) => onChange({ hy2_obfs })}
            options={[
              { value: "" as const, label: t("hy2.obfsNone") },
              { value: "salamander" as const, label: t("hy2.obfsSalamander") },
            ]}
          />
          {(config.hy2_obfs ?? "").toLowerCase() === "salamander" ? (
            <Input
              label={t("hy2.obfsPasswordLabel")}
              inputSize="xsmall"
              wrapperClassName="gap-[6px]"
              secret
              type="password"
              autoComplete="new-password"
              value={config.hy2_obfs_password ?? ""}
              placeholder={t("proxyChain.passwordPlaceholder")}
              onChange={(e) => onChange({ hy2_obfs_password: e.target.value || undefined })}
            />
          ) : (
            <Input
              label={t("hy2.certSha256Label")}
              inputSize="xsmall"
              wrapperClassName="gap-[6px]"
              technical
              value={config.hy2_pin_sha256 ?? ""}
              placeholder="sha256/..."
              onChange={(e) => onChange({ hy2_pin_sha256: e.target.value })}
            />
          )}
        </div>
        {((config.hy2_obfs ?? "").toLowerCase() === "salamander" || Boolean(config.hy2_obfs_password_saved)) && (
          config.hy2_obfs_password === null && config.hy2_obfs_password_saved ? (
            <div className="flex flex-wrap items-center gap-2">
              <p className="m-0 text-help text-text-sub-600">{t("hy2.obfsPasswordCleared")}</p>
              <Button variant="neutral" mode="ghost" size="xsmall" onClick={() => onChange({ hy2_obfs_password: undefined })}>{t("hy2.keepObfsPassword")}</Button>
            </div>
          ) : config.hy2_obfs_password_saved ? (
            <div className="flex flex-wrap items-center gap-2">
              <p className="m-0 text-help text-text-sub-600">{t("hy2.obfsPasswordSaved")}</p>
              <Button variant="neutral" mode="ghost" size="xsmall" onClick={() => onChange({ hy2_obfs_password: null })}>{t("hy2.clearObfsPassword")}</Button>
            </div>
          ) : null
        )}
        {(config.hy2_obfs ?? "").toLowerCase() === "salamander" && (
          <Input
            label={t("hy2.certSha256Label")}
            inputSize="xsmall"
            wrapperClassName="gap-[6px]"
            technical
            value={config.hy2_pin_sha256 ?? ""}
            placeholder="sha256/..."
            onChange={(e) => onChange({ hy2_pin_sha256: e.target.value })}
          />
        )}
      </div>
    )}
  </fieldset>;
}
