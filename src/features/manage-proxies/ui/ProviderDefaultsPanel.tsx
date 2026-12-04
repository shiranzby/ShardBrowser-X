import { useEffect, useRef, useState } from "react";
import { Button } from "@proxyshard/shardx-ui-kit";
import { providerDefaultsGet, providerDefaultsSave, providerDeleteCustom, type ProviderDefaults, type ProviderUpdate } from "../../../entities/proxy";
import { useT } from "../../../shared/i18n";
import { confirmModal } from "../../../shared/model/confirm";
import { GeoNamesLocationFields } from "./GeoNamesLocationFields";
import { ProviderFormFields } from "./ProviderFormFields";
import { allProviderMethods, ProviderMethodSelect, providerMethod, providerMethods, type ProviderMethod } from "./ProviderMethodSelect";
import { ProviderSessionFields } from "./ProviderSessionFields";
import { ProviderAdvancedOptions, TNB_DEFAULT_GATEWAY, TNB_DEFAULT_EXTRACT_SERVER, extractServerUrl, providerWebsiteUrl, type ProviderAdvancedInput } from "./ProviderEndpointFields";
import { TnbGeoFields } from "./TnbGeoFields";
import { tnbGeoDefaults } from "./TnbExtractForm";

/** Explicit save: provider defaults never change existing proxy bindings. */
type Provider = "1024proxy" | "tnbproxy" | "custom";
type PanelProps = {
  provider?: "all" | Provider;
  customProviderId?: string;
  preferredMethod?: ProviderMethod;
  expandAdvancedToken?: number;
  onSaved?: (value: ProviderDefaults) => void;
};
export function ProviderDefaultsPanel({ provider = "all", customProviderId, preferredMethod, expandAdvancedToken, onSaved }: PanelProps) {
  return <div data-provider-defaults>
    {provider === "all"
      ? <ProviderRegistry onSaved={onSaved} />
      : <ProviderFields key={customProviderId ?? provider} provider={provider} customProviderId={customProviderId} preferredMethod={preferredMethod} expandAdvancedToken={expandAdvancedToken} onSaved={onSaved} />}
  </div>;
}

function ProviderRegistry({ onSaved }: Pick<PanelProps, "onSaved">) {
  const t = useT();
  const [defaults, setDefaults] = useState<ProviderDefaults | null>(null);
  const [selected, setSelected] = useState<string>("tnbproxy");
  const [dirty, setDirty] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [loadAttempt, setLoadAttempt] = useState(0);
  useEffect(() => {
    let live = true;
    void providerDefaultsGet().then((value) => { if (live) setDefaults(value); })
      .catch(() => { if (live) setError(true); });
    return () => { live = false; };
  }, [loadAttempt]);
  const select = async (id: string) => {
    if (id === selected) return;
    if (dirty) {
      const ok = await confirmModal({
        title: t("provider.managementTitle"),
        message: t("provider.discardChanges"),
        confirmLabel: t("unsaved.dontSave"),
        danger: true,
      });
      if (!ok) return;
    }
    setSelected(id);
    setDirty(false);
    if (defaults) setError(false);
  };
  const items = defaults?.custom_providers ?? [];
  const current = items.find((item) => item.id === selected);
  const customId = selected === "tnbproxy" || selected === "1024proxy" || selected === "custom" ? undefined : selected;
  const remove = async () => {
    if (!current) return;
    const ok = await confirmModal({
      title: t("commands.delete"),
      message: t("provider.deleteConfirm", { name: current.name }),
      confirmLabel: t("commands.delete"),
      danger: true,
    });
    if (!ok) return;
    setBusy(true);
    setError(false);
    try {
      await providerDeleteCustom(current.id);
      setDefaults((value) => value && ({ ...value, custom_providers: value.custom_providers.filter((item) => item.id !== current.id) }));
      setSelected("tnbproxy");
      setDirty(false);
    } catch { setError(true); }
    finally { setBusy(false); }
  };
  const tab = (id: string, name: string) => <Button key={id} type="button" disabled={busy} variant={selected === id ? "primary" : "neutral"} mode={selected === id ? "filled" : "ghost"} size="xsmall" role="tab" aria-selected={selected === id} data-provider-tab={id} onClick={() => void select(id)}>{name}</Button>;
  return <div className="flex min-w-0 flex-col gap-3">
    <div className="flex min-w-0 items-center gap-2 border-b border-stroke-soft-200 pb-2">
      <div className="flex min-w-0 items-center gap-1 overflow-x-auto" role="tablist" aria-label={t("provider.managementTitle")}>
        {tab("tnbproxy", t("tnb.provider"))}
        {tab("1024proxy", t("provider.name1024"))}
        {(defaults?.custom_server || defaults?.custom_extract_url_saved) && tab("custom", defaults.custom_name || t("provider.custom"))}
        {items.map(({ id, name }) => tab(id, name))}
        {customId && !current && tab(customId, t("provider.newCustom"))}
      </div>
      <Button type="button" variant="neutral" mode="stroke" size="xsmall" disabled={busy || !defaults} onClick={() => void select(crypto.randomUUID())}>{t("provider.addCustom")}</Button>
    </div>
    {error && <div className="flex flex-wrap items-center gap-2">
      <p role="alert" className="m-0 text-help text-error-text">{defaults ? t("provider.deleteFailed") : t("provider.defaultsUnreadable")}</p>
      {!defaults && <Button type="button" variant="neutral" mode="stroke" size="xsmall" onClick={() => {
        setError(false);
        setLoadAttempt((attempt) => attempt + 1);
      }}>{t("listStates.retry")}</Button>}
    </div>}
    {defaults && <ProviderFields key={selected} provider={selected === "1024proxy" || selected === "tnbproxy" ? selected : "custom"} customProviderId={customId}
      create={Boolean(customId && !current)} onDirty={setDirty} onBusy={setBusy} onDelete={current ? remove : undefined}
      onSaved={(saved) => {
        setDefaults((value) => {
          if (!value || selected === "1024proxy") return saved;
          return {
            ...value,
            custom_providers: saved.custom_providers,
            ...(selected === "custom" ? {
              custom_name: saved.custom_name,
              custom_server: saved.custom_server,
              custom_extract_url_saved: saved.custom_extract_url_saved,
            } : {}),
          };
        });
        // A new custom provider uses its generated UUID as the create key.
        // Keep that key selected after the first save so the form switches
        // from create mode to the persisted provider instead of remaining on
        // an unsaved "new provider" tab.
        if (customId) setSelected(customId);
        onSaved?.(saved);
      }} />}
  </div>;
}

function ProviderFields({ provider: active, customProviderId, create = false, preferredMethod, expandAdvancedToken = 0, onSaved, onDirty, onBusy, onDelete }: {
  provider: Provider; customProviderId?: string; create?: boolean; preferredMethod?: ProviderMethod; expandAdvancedToken?: number; onSaved?: PanelProps["onSaved"];
  onDirty?: (dirty: boolean) => void; onBusy?: (busy: boolean) => void; onDelete?: () => void;
}) {
  const t = useT();
  const [value, setValue] = useState<ProviderDefaults | null>(null);
  const [savedMethods, setSavedMethods] = useState<readonly ProviderMethod[]>(allProviderMethods);
  const [configuringBothMethods, setConfiguringBothMethods] = useState(false);
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const expandRequested = useRef<{ token: number; method?: ProviderMethod }>({ token: expandAdvancedToken, method: preferredMethod });
  expandRequested.current = { token: expandAdvancedToken, method: preferredMethod };
  const [secrets, setSecrets] = useState<Pick<ProviderUpdate, "password" | "tnb_proxy_password" | "custom_proxy_password" | "relay_extract_url" | "custom_extract_url">>({});
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<"provider.notFound" | "provider.defaultsUnreadable" | null>(null);
  const [loadAttempt, setLoadAttempt] = useState(0);
  const tnb = active === "tnbproxy";
  const legacyCustom = active === "custom" && !customProviderId;
  useEffect(() => {
    if (!expandAdvancedToken) return;
    setAdvancedOpen(true);
    if (preferredMethod) {
      setValue((current) => current ? { ...current, connection_method: preferredMethod } : current);
    }
  }, [expandAdvancedToken, preferredMethod]);
  useEffect(() => {
    let live = true;
    void providerDefaultsGet({ customProviderId, create, tnb, legacyCustom }).then((v) => {
      if (live) {
        const requestedMethod = expandRequested.current.token > 0 ? expandRequested.current.method : undefined;
        const next = tnb ? {
          ...v,
          tnb_relay: v.tnb_relay || TNB_DEFAULT_GATEWAY,
          tnb_server: v.tnb_server || TNB_DEFAULT_EXTRACT_SERVER,
        } : v;
        setValue(requestedMethod ? { ...next, connection_method: requestedMethod } : next);
        if (expandRequested.current.token > 0) setAdvancedOpen(true);
        const available = providerMethods(v, active);
        setSavedMethods(create || !available.length ? allProviderMethods : available);
        setLoadError(null);
      }
    }).catch((error) => {
      if (live) setLoadError(String(error).includes("provider_not_found") ? "provider.notFound" : "provider.defaultsUnreadable");
    });
    return () => { live = false; };
  }, [active, customProviderId, create, tnb, legacyCustom, loadAttempt]);
  const edited = () => { setSaved(false); onDirty?.(true); };
  const patch = (part: Partial<ProviderDefaults>) => { setValue((v) => v ? { ...v, ...part } : v); edited(); };
  const errorText = (error: unknown) => {
    const code = String(error);
    if (code.includes("provider_defaults_invalid")) return t("provider.defaultsInvalid");
    if (code.includes("provider_invalid_extract_url")) return t("provider.invalidExtractUrl");
    if (code.includes("provider_invalid_relay")) return t("provider.invalidGateway");
    if (code.includes("provider_credentials_unavailable")) return t("provider.credentialsUnavailable");
    if (code.includes("provider_defaults_busy")) return t("provider.defaultsBusy");
    if (code.includes("provider_defaults_unreadable")) return t("provider.defaultsUnreadable");
    if (code.includes("provider_not_found")) return t("provider.notFound");
    return t("provider.saveFailed");
  };
  const save = async () => {
    if (!value || busy) return;
    setBusy(true); onBusy?.(true); setSaveError(null); setSaved(false);
    try {
      const next = await providerDefaultsSave({
        ...value,
        ...secrets,
        connection_method: method,
        relay_kind: active === "1024proxy" ? value.relay_kind : undefined,
        tnb_server: tnb ? extractServerUrl(value.tnb_server) : value.tnb_server,
      }, { customProviderId, create, tnb, legacyCustom });
      const available = providerMethods(next, active);
      setValue(next); setSavedMethods(available.length ? available : allProviderMethods); setConfiguringBothMethods(false);
      setSecrets({}); setSaved(true); onDirty?.(false); onSaved?.(next);
    }
    catch (error) { setSaveError(errorText(error)); }
    finally { setBusy(false); onBusy?.(false); }
  };
  const secretInput = (key: keyof typeof secrets, has: boolean): ProviderAdvancedInput => {
    const extraction = key === "relay_extract_url" || key === "custom_extract_url";
    const unavailable = value?.unavailable_credentials?.some((entry) => entry === key);
    const willClear = secrets[key] === "";
    const updateSecret = (next: string | undefined) => {
      setSecrets((v) => ({ ...v, [key]: next }));
      edited();
    };
    return {
      value: secrets[key] ?? "",
      placeholder: has && !unavailable && !willClear ? t(extraction ? "provider.keepExtractUrl" : "provider.keepPassword") : undefined,
      hint: key === "custom_extract_url" ? t("provider.customExtractUrlHint")
        : extraction ? t("provider.extractUrlFromConsole") : undefined,
      onChange: (next) => updateSecret(next || undefined),
      feedback: <>
        {unavailable && <p role="alert" className="m-0 text-help text-error-text">{t("provider.credentialsUnavailable")}</p>}
        {has && <Button type="button" variant="neutral" mode="ghost" size="3xsmall" className="self-start"
          onClick={() => updateSecret(willClear ? undefined : "")}>
          {extraction
            ? (willClear ? t("provider.willClearExtractUrl") : t("provider.clearExtractUrl"))
            : (willClear ? t("provider.willClear") : t("provider.clearPassword"))}
        </Button>}
      </>,
    };
  };
  const custom = active === "custom";
  const methods = configuringBothMethods ? allProviderMethods : savedMethods;
  const method = providerMethod(value, active, methods);
  const api = method === "api";
  const alternateSession = tnb ? "rotating" : "per_request";
  const sessionType = value?.session_type === "sticky" ? "sticky" : alternateSession;
  const singleGateway = !api && (custom || sessionType !== "sticky");
  const customRecord = custom && Boolean(customProviderId);
  const websiteUrl = providerWebsiteUrl(active, value?.custom_website);
  const gatewayKey = custom ? "custom_server" : tnb ? "tnb_relay" : "relay";
  const protocolKey = tnb ? "tnb_kind" : "relay_kind";
  const usernameKey = custom ? "custom_proxy_username" : tnb ? "tnb_proxy_username" : "username";
  const passwordKey = custom ? "custom_proxy_password" : tnb ? "tnb_proxy_password" : "password";
  const passwordSavedKey = custom ? "custom_proxy_password_saved" : tnb ? "tnb_proxy_password_saved" : "password_saved";
  const maxMinutes = tnb ? 180 : custom ? 1440 : 120;
  const localSessionParameters = tnb || (!custom && !api);
  return <fieldset disabled={busy} className="m-0 min-w-0 border-0 p-0">
    <div className="flex flex-col gap-4">
      <p className="m-0 text-help text-text-sub-600">{t("provider.defaultsHelp")}</p>
      {value && <>
        <div key={active} className="flex min-w-0 flex-col gap-3" role="tabpanel" data-provider-panel={active}>
          <div data-provider-method className="max-w-full sm:max-w-[24rem]">
            <ProviderMethodSelect methods={methods} value={method} disabled={busy}
              onChange={(connection_method) => patch({ connection_method })}
              onConfigure={custom ? (connection_method) => {
                setConfiguringBothMethods(true);
                patch({ connection_method });
              } : undefined} />
          </div>
          <ProviderFormFields
            name={custom && !customRecord ? value.custom_name : value.name}
            onNameChange={(name) => patch(custom
              ? { custom_name: name, ...(customRecord ? { name } : {}) } : { name })}
            website={custom ? value.custom_website : websiteUrl}
            onWebsiteChange={custom ? (custom_website) => patch({ custom_website }) : undefined}
            folder={value.folder}
            onFolderChange={(folder) => patch({ folder })}
            useSystemProxy={value.use_system_proxy}
            onUseSystemProxyChange={(use_system_proxy) => patch({ use_system_proxy })}
            protocol={custom ? value.custom_kind : value[protocolKey]}
            onProtocolChange={(kind) => patch(custom ? {
              custom_kind: kind,
              ...(value.custom_server ? { custom_server: value.custom_server.replace(/^[a-z][\w+.-]*:\/\//i, `${kind}://`) } : {}),
            } : { [protocolKey]: kind })}
            disabled={busy}
            locationFields={tnb
              ? <TnbGeoFields server={extractServerUrl(value.tnb_server)} route={value.use_system_proxy ? "system" : "direct"} value={tnbGeoDefaults(value)} disabled={busy}
                  onChange={(geo) => patch({ country: geo.country?.code ?? "", state: geo.region?.code ?? "", city: geo.city?.code ?? "" })} />
              : <GeoNamesLocationFields value={{ country: value.country, state: value.state, city: value.city }}
                  onChange={patch} disabled={busy} />}
            sessionFields={<ProviderSessionFields
              alternate={alternateSession}
              mode={sessionType}
              minutes={String(Math.min(value.session_minutes, maxMinutes))}
              count={api && active === "1024proxy" ? "" : String(value.generation_count)}
              maxMinutes={maxMinutes}
              disabled={busy}
              parametersDisabled={!localSessionParameters}
              countDisabled={api && active === "1024proxy"}
              fixedCount={singleGateway}
              earlyRotation={value.early_rotation}
              onEarlyRotation={tnb ? (early_rotation) => patch({ early_rotation }) : undefined}
              onMode={(session_type) => patch({ session_type })}
              onMinutes={(minutes) => patch({ session_minutes: Math.min(maxMinutes, Math.max(1, Number(minutes) || 1)) })}
              onCount={(count) => patch({ generation_count: Math.min(1000, Math.max(1, Number(count) || 1)) })}
            />}
          />
          {singleGateway && <p className="m-0 text-help text-text-sub-600">{t("provider.singleGateway")}</p>}
          <ProviderAdvancedOptions provider={active} disabled={busy} open={create || configuringBothMethods || advancedOpen || undefined}
            gateway={value[gatewayKey] ?? ""}
            onGatewayChange={(gateway) => patch({ [gatewayKey]: custom && gateway ? `${value.custom_kind}://${gateway}` : gateway })}
            access={api ? {
              method: "api",
              server: tnb
                ? {
                    value: value.tnb_server,
                    // Each extraction server has its own location inventory.
                    onChange: (tnb_server) => patch({ tnb_server, country: "", state: "", city: "" }),
                  }
                : custom
                  ? secretInput("custom_extract_url", !!value.custom_extract_url_saved)
                  : secretInput("relay_extract_url", !!value.relay_extract_url_saved),
            } : {
              method: "account",
              username: { value: value[usernameKey], onChange: (username) => patch({ [usernameKey]: username }) },
              password: secretInput(passwordKey, value[passwordSavedKey]),
            }} />
        </div>
        <div className="flex items-center gap-3"><Button variant="neutral" mode="stroke" size="xsmall" isLoading={busy} onClick={() => void save()}>{t("provider.saveDefaults")}</Button>{onDelete && <Button variant="neutral" mode="ghost" size="xsmall" onClick={onDelete}>{t("provider.deleteCustom")}</Button>}{saved && <span role="status" className="text-help text-text-sub-600">{t("provider.saved")}</span>}</div>
      </>}
      {loadError && <div className="flex flex-wrap items-center gap-2">
        <p role="alert" className="m-0 text-help text-error-text">{t(loadError)}</p>
        {loadError !== "provider.notFound" && <Button type="button" variant="neutral" mode="stroke" size="xsmall" onClick={() => {
          setLoadError(null);
          setLoadAttempt((attempt) => attempt + 1);
        }}>{t("listStates.retry")}</Button>}
      </div>}
      {saveError && <p role="alert" className="m-0 text-help text-error-text">{saveError}</p>}
    </div>
  </fieldset>;

}
