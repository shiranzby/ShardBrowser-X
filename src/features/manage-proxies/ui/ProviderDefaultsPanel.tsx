import { useCallback, useEffect, useRef, useState } from "react";
import { Button } from "@proxyshard/shardx-ui-kit";
import { providerDefaultsGet, providerDefaultsSave, providerDeleteCustom, type ProviderDefaults, type ProviderUpdate } from "../../../entities/proxy";
import { useT } from "../../../shared/i18n";
import { confirmModal } from "../../../shared/model/confirm";
import { GeoNamesLocationFields } from "./GeoNamesLocationFields";
import { ProviderFormFields } from "./ProviderFormFields";
import { allProviderMethods, customGatewayAvailable, ProviderMethodSelect, providerMethod, providerMethods, type ProviderMethod } from "./ProviderMethodSelect";
import { ProviderSessionFields } from "./ProviderSessionFields";
import { ProviderAdvancedOptions, ProviderWebsiteLink, TNB_DEFAULT_GATEWAY, TNB_DEFAULT_EXTRACT_SERVER, extractServerUrl, providerWebsiteUrl, type ProviderAdvancedInput } from "./ProviderEndpointFields";
import { TnbGeoFields } from "./TnbGeoFields";
import { tnbGeoDefaults } from "./TnbExtractForm";

/** Auto-saved provider defaults: never rewrites existing proxy bindings. */
type Provider = "1024proxy" | "tnbproxy" | "custom";
type PanelProps = {
  provider?: "all" | Provider;
  customProviderId?: string;
  preferredMethod?: ProviderMethod;
  expandAdvancedToken?: number;
  onSaved?: (value: ProviderDefaults) => void;
};

type SecretDraft = Pick<ProviderUpdate, "password" | "tnb_proxy_password" | "custom_proxy_password" | "relay_extract_url" | "custom_extract_url">;

const RELAY_DEFAULT_GATEWAY = "us.1024proxy.io:3000";

function normalizeTnbDefaults(v: ProviderDefaults): ProviderDefaults {
  return {
    ...v,
    tnb_relay: v.tnb_relay || TNB_DEFAULT_GATEWAY,
    tnb_server: v.tnb_server || TNB_DEFAULT_EXTRACT_SERVER,
  };
}

function factoryResetPatch(active: Provider, create: boolean): Partial<ProviderDefaults> {
  if (active === "tnbproxy") {
    return {
      name: "TNBProxy",
      folder: "",
      country: "",
      state: "",
      city: "",
      use_system_proxy: true,
      extract_route: "system",
      extract_first_hop_proxy_id: "",
      connection_method: "account",
      early_rotation: false,
      session_type: "sticky",
      session_minutes: 180,
      generation_count: 10,
      tnb_kind: "socks5",
      tnb_plan: "advanced_traffic",
      tnb_relay: TNB_DEFAULT_GATEWAY,
      tnb_server: TNB_DEFAULT_EXTRACT_SERVER,
    };
  }
  if (active === "1024proxy") {
    return {
      name: "1024Proxy",
      folder: "",
      country: "",
      state: "",
      city: "",
      use_system_proxy: true,
      extract_route: "system",
      extract_first_hop_proxy_id: "",
      connection_method: "account",
      session_type: "sticky",
      session_minutes: 120,
      generation_count: 10,
      relay_kind: "socks5",
      relay: RELAY_DEFAULT_GATEWAY,
    };
  }
  return {
    ...(create ? { name: "", custom_name: "", custom_server: "" } : {}),
    folder: "",
    country: "",
    state: "",
    city: "",
    use_system_proxy: true,
    extract_route: "system",
    extract_first_hop_proxy_id: "",
    session_type: "sticky",
    session_minutes: 120,
    generation_count: 10,
    custom_kind: "socks5",
    custom_website: "",
  };
}

function blankCustomDraft(base: ProviderDefaults): ProviderDefaults {
  return {
    ...base,
    name: "",
    custom_name: "",
    folder: "",
    country: "",
    state: "",
    city: "",
    use_system_proxy: true,
    extract_route: "system",
    extract_first_hop_proxy_id: "",
    connection_method: undefined,
    early_rotation: false,
    session_type: "sticky",
    session_minutes: 120,
    generation_count: 10,
    custom_server: "",
    custom_extract_url_saved: false,
    custom_plan: "",
    custom_kind: "socks5",
    custom_website: "",
    custom_whitelist: "",
    custom_api_username: "",
    custom_api_password_saved: false,
    custom_proxy_username: "",
    custom_proxy_password_saved: false,
    unavailable_credentials: [],
  };
}

export function ProviderDefaultsPanel({ provider = "all", customProviderId, preferredMethod, expandAdvancedToken, onSaved }: PanelProps) {
  return <div data-provider-defaults>
    {provider === "all"
      ? <ProviderRegistry onSaved={onSaved} />
      : <ProviderFields key={customProviderId ?? provider} provider={provider} customProviderId={customProviderId} preferredMethod={preferredMethod} expandAdvancedToken={expandAdvancedToken} onSaved={onSaved} />}
  </div>;
}

function ProviderRegistry({ onSaved }: Pick<PanelProps, "onSaved">) {
  const t = useT();
  const [cache, setCache] = useState<Record<string, ProviderDefaults>>({});
  const [selected, setSelected] = useState<string>("tnbproxy");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [loadAttempt, setLoadAttempt] = useState(0);
  const flushRef = useRef<(() => Promise<void>) | null>(null);

  useEffect(() => {
    let live = true;
    void Promise.all([
      providerDefaultsGet({ tnb: true }),
      providerDefaultsGet(),
    ]).then(async ([tnbVal, relayVal]) => {
      if (!live) return;
      const initialCache: Record<string, ProviderDefaults> = {
        tnbproxy: normalizeTnbDefaults(tnbVal),
        "1024proxy": relayVal,
      };
      const customEntries = relayVal.custom_providers ?? [];
      if (customEntries.length > 0 || relayVal.custom_server || relayVal.custom_extract_url_saved) {
        const fetched = await Promise.all([
          ...(relayVal.custom_server || relayVal.custom_extract_url_saved
            ? [providerDefaultsGet({ legacyCustom: true }).then((v) => ["custom", v] as const).catch(() => null)]
            : []),
          ...customEntries.map(({ id }) =>
            providerDefaultsGet({ customProviderId: id }).then((v) => [id, v] as const).catch(() => null),
          ),
        ]);
        if (!live) return;
        for (const item of fetched) {
          if (item) initialCache[item[0]] = item[1];
        }
      }
      setCache((prev) => ({ ...prev, ...initialCache }));
      setError(false);
    }).catch(() => {
      if (live) setError(true);
    });
    return () => { live = false; };
  }, [loadAttempt]);

  const baseDefaults = cache["1024proxy"] ?? cache["tnbproxy"] ?? null;
  const items = baseDefaults?.custom_providers ?? cache[selected]?.custom_providers ?? [];
  const current = items.find((item) => item.id === selected);
  const customId = selected === "tnbproxy" || selected === "1024proxy" || selected === "custom" ? undefined : selected;

  const select = async (id: string) => {
    if (id === selected) return;
    await flushRef.current?.();
    if (!cache[id] && id !== "tnbproxy" && id !== "1024proxy") {
      try {
        const loaded = await providerDefaultsGet(
          id === "custom" ? { legacyCustom: true } : { customProviderId: id },
        );
        setCache((prev) => ({ ...prev, [id]: loaded }));
      } catch {
        setError(true);
        return;
      }
    }
    setSelected(id);
    if (baseDefaults) setError(false);
  };

  const addCustom = async () => {
    if (!baseDefaults) return;
    await flushRef.current?.();
    const id = crypto.randomUUID();
    setCache((prev) => ({ ...prev, [id]: blankCustomDraft(baseDefaults) }));
    setSelected(id);
    setError(false);
  };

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
      setCache((prev) => {
        const next: Record<string, ProviderDefaults> = {};
        for (const [key, entry] of Object.entries(prev)) {
          if (key === current.id) continue;
          next[key] = { ...entry, custom_providers: entry.custom_providers.filter((item) => item.id !== current.id) };
        }
        return next;
      });
      setSelected("tnbproxy");
    } catch { setError(true); }
    finally { setBusy(false); }
  };

  const tab = (id: string, name: string) => (
    <Button key={id} type="button" disabled={busy} variant={selected === id ? "primary" : "neutral"} mode={selected === id ? "filled" : "ghost"} size="xsmall" role="tab" aria-selected={selected === id} data-provider-tab={id} onClick={() => void select(id)}>
      {name}
    </Button>
  );

  const selectedDefaults = cache[selected];
  const hasReadyTab = Boolean(baseDefaults && selectedDefaults);

  return <div className="flex min-w-0 flex-col gap-3">
    <div className="flex min-w-0 items-center gap-2 border-b border-stroke-soft-200 pb-2">
      <div className="flex min-w-0 items-center gap-1 overflow-x-auto" role="tablist" aria-label={t("provider.managementTitle")}>
        {tab("tnbproxy", t("tnb.provider"))}
        {tab("1024proxy", t("provider.name1024"))}
        {(baseDefaults?.custom_server || baseDefaults?.custom_extract_url_saved) && tab("custom", baseDefaults.custom_name || t("provider.custom"))}
        {items.map(({ id, name }) => tab(id, name))}
        {customId && !current && tab(customId, t("provider.newCustom"))}
      </div>
      <Button type="button" variant="neutral" mode="stroke" size="xsmall" disabled={busy || !baseDefaults} onClick={() => void addCustom()}>
        {t("provider.addCustom")}
      </Button>
    </div>
    {error && <div className="flex flex-wrap items-center gap-2">
      <p role="alert" className="m-0 text-help text-error-text">{baseDefaults ? t("provider.deleteFailed") : t("provider.defaultsUnreadable")}</p>
      {!baseDefaults && <Button type="button" variant="neutral" mode="stroke" size="xsmall" onClick={() => {
        setError(false);
        setLoadAttempt((attempt) => attempt + 1);
      }}>{t("listStates.retry")}</Button>}
    </div>}
    {hasReadyTab && <ProviderFields
      key={selected}
      initialValue={selectedDefaults}
      provider={selected === "1024proxy" || selected === "tnbproxy" ? selected : "custom"}
      customProviderId={customId}
      create={Boolean(customId && !current)}
      onDelete={current ? remove : undefined}
      flushRef={flushRef}
      onSaved={(saved) => {
        setCache((prev) => {
          const nextCache: Record<string, ProviderDefaults> = {
            ...prev,
            [selected]: selected === "tnbproxy" ? normalizeTnbDefaults(saved) : saved,
          };
          for (const key of Object.keys(nextCache)) {
            if (key === selected) continue;
            nextCache[key] = {
              ...nextCache[key],
              custom_providers: saved.custom_providers,
              ...(selected === "custom" ? {
                custom_name: saved.custom_name,
                custom_server: saved.custom_server,
                custom_extract_url_saved: saved.custom_extract_url_saved,
              } : {}),
            };
          }
          return nextCache;
        });
        if (customId) setSelected(customId);
        onSaved?.(saved);
      }} />}
  </div>;
}

function ProviderFields({
  initialValue, provider: active, customProviderId, create = false, preferredMethod, expandAdvancedToken = 0,
  onSaved, onDelete, flushRef,
}: {
  initialValue?: ProviderDefaults;
  provider: Provider;
  customProviderId?: string;
  create?: boolean;
  preferredMethod?: ProviderMethod;
  expandAdvancedToken?: number;
  onSaved?: PanelProps["onSaved"];
  onDelete?: () => void;
  flushRef?: React.MutableRefObject<(() => Promise<void>) | null>;
}) {
  const t = useT();
  const [value, setValue] = useState<ProviderDefaults | null>(() => initialValue ?? null);
  const valueRef = useRef<ProviderDefaults | null>(initialValue ?? null);
  const [savedMethods, setSavedMethods] = useState<readonly ProviderMethod[]>(() => {
    if (create || !initialValue) return allProviderMethods;
    const available = providerMethods(initialValue, active);
    return available.length ? available : allProviderMethods;
  });
  const [configuringBothMethods, setConfiguringBothMethods] = useState(false);
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const expandRequested = useRef<{ token: number; method?: ProviderMethod }>({ token: expandAdvancedToken, method: preferredMethod });
  expandRequested.current = { token: expandAdvancedToken, method: preferredMethod };
  const [secrets, setSecrets] = useState<SecretDraft>({});
  const secretsRef = useRef<SecretDraft>({});
  const [saving, setSaving] = useState(false);
  const [resetting, setResetting] = useState(false);
  const [queuedSave, setQueuedSave] = useState(false);
  const [saved, setSaved] = useState(false);
  const [resetNotice, setResetNotice] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<"provider.notFound" | "provider.defaultsUnreadable" | null>(null);
  const [loadAttempt, setLoadAttempt] = useState(0);
  const tnb = active === "tnbproxy";
  const legacyCustom = active === "custom" && !customProviderId;
  const custom = active === "custom";

  const editSeqRef = useRef(0);
  const createdRef = useRef(!create);
  if (!create) createdRef.current = true;
  const hasLocalEditsRef = useRef(false);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const savingRef = useRef(false);
  const saveAgainRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => { mountedRef.current = false; };
  }, []);

  useEffect(() => {
    if (!expandAdvancedToken) return;
    setAdvancedOpen(true);
    if (preferredMethod && valueRef.current) {
      const updated = { ...valueRef.current, connection_method: preferredMethod };
      valueRef.current = updated;
      setValue(updated);
    }
  }, [expandAdvancedToken, preferredMethod]);

  useEffect(() => {
    if (initialValue || create) return;
    let live = true;
    void providerDefaultsGet({ customProviderId, create, tnb, legacyCustom }).then((v) => {
      if (!live || hasLocalEditsRef.current) return;
      const requestedMethod = expandRequested.current.token > 0 ? expandRequested.current.method : undefined;
      const base = tnb ? normalizeTnbDefaults(v) : v;
      const next = requestedMethod ? { ...base, connection_method: requestedMethod } : base;
      valueRef.current = next;
      setValue(next);
      if (expandRequested.current.token > 0) setAdvancedOpen(true);
      const available = providerMethods(v, active);
      setSavedMethods(create || !available.length ? allProviderMethods : available);
      setLoadError(null);
    }).catch((error) => {
      if (live) setLoadError(String(error).includes("provider_not_found") ? "provider.notFound" : "provider.defaultsUnreadable");
    });
    return () => { live = false; };
  }, [active, customProviderId, create, tnb, legacyCustom, loadAttempt, initialValue]);

  const methods = configuringBothMethods ? allProviderMethods : savedMethods;
  const method = providerMethod(value, active, methods);

  const metaRef = useRef({ active, customProviderId, create, tnb, legacyCustom, custom, savedMethods, configuringBothMethods });
  metaRef.current = { active, customProviderId, create, tnb, legacyCustom, custom, savedMethods, configuringBothMethods };

  const errorText = useCallback((error: unknown) => {
    const code = String(error);
    if (code.includes("provider_defaults_invalid")) return t("provider.defaultsInvalid");
    if (code.includes("provider_invalid_extract_url")) return t("provider.invalidExtractUrl");
    if (code.includes("provider_invalid_relay")) return t("provider.invalidGateway");
    if (code.includes("provider_credentials_unavailable")) return t("provider.credentialsUnavailable");
    if (code.includes("provider_defaults_busy")) return t("provider.defaultsBusy");
    if (code.includes("provider_defaults_unreadable")) return t("provider.defaultsUnreadable");
    if (code.includes("provider_not_found")) return t("provider.notFound");
    return t("provider.saveFailed");
  }, [t]);

  const canAutoCreate = (val: ProviderDefaults, curMethod: ProviderMethod, curSecrets: SecretDraft) => {
    if (curMethod === "api") return Boolean(curSecrets.custom_extract_url?.trim());
    return customGatewayAvailable(val);
  };

  const performSave = useCallback(async (forceSave = false) => {
    if (timerRef.current) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    if (!forceSave && !hasLocalEditsRef.current) {
      setQueuedSave(false);
      return;
    }
    if (savingRef.current) {
      saveAgainRef.current = true;
      return;
    }
    const curVal = valueRef.current;
    if (!curVal) return;
    const curSecrets = secretsRef.current;
    const meta = metaRef.current;
    const curMethods = meta.configuringBothMethods ? allProviderMethods : meta.savedMethods;
    const curMethod = providerMethod(curVal, meta.active, curMethods);
    const effectiveCreate = meta.create && !createdRef.current;
    if (effectiveCreate && !canAutoCreate(curVal, curMethod, curSecrets) && !forceSave) {
      setQueuedSave(false);
      return;
    }
    const seqAtStart = editSeqRef.current;
    savingRef.current = true;
    saveAgainRef.current = false;
    if (mountedRef.current) {
      setSaving(true);
      setQueuedSave(false);
      setSaveError(null);
      setResetNotice(false);
    }
    try {
      const editedName = meta.custom && !meta.customProviderId ? curVal.custom_name : curVal.name;
      const fallbackName = meta.custom ? (editedName.trim() || t("provider.custom")) : editedName;
      const payload: ProviderUpdate = {
        ...curVal,
        ...(meta.custom ? { name: fallbackName, custom_name: fallbackName } : {}),
        ...curSecrets,
        connection_method: curMethod,
        relay_kind: meta.active === "1024proxy" ? curVal.relay_kind : undefined,
        tnb_server: meta.tnb ? extractServerUrl(curVal.tnb_server) : curVal.tnb_server,
      };
      const next = await providerDefaultsSave(payload, {
        customProviderId: meta.customProviderId,
        create: effectiveCreate,
        tnb: meta.tnb,
        legacyCustom: meta.legacyCustom,
      });
      createdRef.current = true;
      const stale = editSeqRef.current !== seqAtStart || saveAgainRef.current;
      if (mountedRef.current) {
        const available = providerMethods(next, meta.active);
        setSavedMethods(available.length ? available : allProviderMethods);
        setConfiguringBothMethods(false);
        const remaining: SecretDraft = {};
        for (const key of Object.keys(secretsRef.current) as (keyof SecretDraft)[]) {
          if (secretsRef.current[key] !== curSecrets[key]) remaining[key] = secretsRef.current[key];
        }
        secretsRef.current = remaining;
        setSecrets(remaining);
        if (!stale) {
          hasLocalEditsRef.current = false;
          const normalizedNext = meta.active === "tnbproxy" ? normalizeTnbDefaults(next) : next;
          if (!valueRef.current || JSON.stringify(valueRef.current) !== JSON.stringify(normalizedNext)) {
            valueRef.current = normalizedNext;
            setValue(normalizedNext);
          }
          setSaved(true);
        }
      }
      if (!stale) onSaved?.(next);
    } catch (error) {
      if (mountedRef.current) setSaveError(errorText(error));
    } finally {
      savingRef.current = false;
      if (mountedRef.current) setSaving(false);
      if (saveAgainRef.current || editSeqRef.current !== seqAtStart) {
        saveAgainRef.current = false;
        void performSave(false);
      }
    }
  }, [errorText, onSaved, t]);

  useEffect(() => {
    if (!flushRef) return;
    flushRef.current = () => performSave(false);
    return () => {
      if (flushRef.current) flushRef.current = null;
    };
  }, [flushRef, performSave]);

  useEffect(() => () => {
    if (timerRef.current) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const scheduleSave = useCallback((delayMs: number) => {
    editSeqRef.current += 1;
    hasLocalEditsRef.current = true;
    setSaved(false);
    setResetNotice(false);
    setSaveError(null);
    setQueuedSave(true);
    if (timerRef.current) clearTimeout(timerRef.current);
    timerRef.current = setTimeout(() => {
      timerRef.current = null;
      void performSave(false);
    }, delayMs);
  }, [performSave]);

  const patch = (part: Partial<ProviderDefaults>, immediate = false) => {
    const cur = valueRef.current;
    if (!cur) return;
    const next = { ...cur, ...part };
    valueRef.current = next;
    setValue(next);
    scheduleSave(immediate ? 40 : 420);
  };

  const resetDefaults = async () => {
    const cur = valueRef.current;
    if (!cur || resetting) return;
    if (timerRef.current) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    setResetting(true);
    const defaultsPatch = factoryResetPatch(active, create);
    const resetValue: ProviderDefaults = { ...cur, ...defaultsPatch };
    editSeqRef.current += 1;
    hasLocalEditsRef.current = true;
    valueRef.current = resetValue;
    setValue(resetValue);
    try {
      await performSave(true);
      if (mountedRef.current) {
        setResetNotice(true);
        setSaved(false);
      }
    } finally {
      if (mountedRef.current) setResetting(false);
    }
  };

  const secretInput = (key: keyof SecretDraft, has: boolean): ProviderAdvancedInput => {
    const extraction = key === "relay_extract_url" || key === "custom_extract_url";
    const unavailable = value?.unavailable_credentials?.some((entry) => entry === key);
    const willClear = secrets[key] === "";
    const updateSecret = (next: string | undefined, immediate = false) => {
      const updated = { ...secretsRef.current, [key]: next };
      secretsRef.current = updated;
      setSecrets(updated);
      scheduleSave(immediate ? 40 : 420);
    };
    return {
      value: secrets[key] ?? "",
      placeholder: has && !unavailable && !willClear ? t(extraction ? "provider.keepExtractUrl" : "provider.keepPassword") : undefined,
      hint: key === "custom_extract_url" ? t("provider.customExtractUrlHint")
        : extraction ? t("provider.extractUrlFromConsole") : undefined,
      onChange: (next) => updateSecret(next || undefined, false),
      feedback: <>
        {unavailable && <p role="alert" className="m-0 text-help text-error-text">{t("provider.credentialsUnavailable")}</p>}
        {has && <Button type="button" variant="neutral" mode="ghost" size="3xsmall" className="self-start"
          onClick={() => updateSecret(willClear ? undefined : "", true)}>
          {extraction
            ? (willClear ? t("provider.willClearExtractUrl") : t("provider.clearExtractUrl"))
            : (willClear ? t("provider.willClear") : t("provider.clearPassword"))}
        </Button>}
      </>,
    };
  };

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
  const createReady = value ? canAutoCreate(value, method, secrets) : false;
  const effectiveRoute = value?.extract_route ?? (value?.use_system_proxy ? "system" : "direct");
  const effectiveFirstHopProxyId = value?.extract_first_hop_proxy_id ?? "";

  return <fieldset disabled={resetting} className="m-0 min-w-0 border-0 p-0">
    <div className="flex flex-col gap-4">
      <p className="m-0 text-help text-text-sub-600">{t("provider.defaultsHelp")}</p>
      {value && <>
        <div
          className="flex min-w-0 flex-col gap-3"
          role="tabpanel"
          data-provider-panel={active}
          onBlurCapture={(event) => {
            if (event.target instanceof HTMLInputElement && timerRef.current) {
              const nextTarget = event.relatedTarget as HTMLElement | null;
              if (nextTarget instanceof HTMLInputElement && event.currentTarget.contains(nextTarget)) return;
              void performSave(false);
            }
          }}
        >
          <div className="flex flex-wrap items-end justify-between gap-3">
            <div data-provider-method className="min-w-0 flex-1 sm:max-w-[24rem]">
              <ProviderMethodSelect methods={methods} value={method} disabled={resetting}
                onChange={(connection_method) => patch({ connection_method }, true)}
                onConfigure={custom ? (connection_method) => {
                  setConfiguringBothMethods(true);
                  patch({ connection_method }, true);
                } : undefined} />
            </div>
            {/^https?:\/\//i.test(websiteUrl) && (
              <div className="flex shrink-0 items-center gap-1.5">
                <span className="text-secondary text-text-soft-400">{t("provider.website")}</span>
                <ProviderWebsiteLink url={websiteUrl} />
              </div>
            )}
          </div>
          <ProviderFormFields
            name={custom && !customRecord ? value.custom_name : value.name}
            namePlaceholder={custom ? t("provider.custom") : t("provider.namePlaceholder")}
            onNameChange={(name) => patch(custom
              ? { custom_name: name, ...(customRecord ? { name } : {}) } : { name })}
            folder={value.folder}
            onFolderChange={(folder) => patch({ folder }, true)}
            extractRoute={effectiveRoute}
            extractFirstHopProxyId={effectiveFirstHopProxyId}
            onExtractRouteChange={(extract_route) => patch({ extract_route, use_system_proxy: extract_route === "system" }, true)}
            onExtractFirstHopProxyIdChange={(extract_first_hop_proxy_id) => patch({ extract_first_hop_proxy_id }, true)}
            protocol={custom ? value.custom_kind : value[protocolKey]}
            onProtocolChange={(kind) => patch(custom ? {
              custom_kind: kind,
              ...(value.custom_server ? { custom_server: value.custom_server.replace(/^[a-z][\w+.-]*:\/\//i, `${kind}://`) } : {}),
            } : { [protocolKey]: kind }, true)}
            disabled={resetting}
            locationFields={tnb
              ? <TnbGeoFields
                  server={extractServerUrl(value.tnb_server)}
                  route={effectiveRoute}
                  firstHopProxyId={effectiveRoute === "first_hop" ? effectiveFirstHopProxyId : undefined}
                  value={tnbGeoDefaults(value)}
                  disabled={resetting}
                  onChange={(geo) => patch({ country: geo.country?.code ?? "", state: geo.region?.code ?? "", city: geo.city?.code ?? "" }, true)} />
              : <GeoNamesLocationFields value={{ country: value.country, state: value.state, city: value.city }}
                  onChange={(geo) => patch(geo, true)} disabled={resetting} />}
            sessionFields={<ProviderSessionFields
              alternate={alternateSession}
              mode={sessionType}
              minutes={String(Math.min(value.session_minutes, maxMinutes))}
              count={api && active === "1024proxy" ? "" : String(value.generation_count)}
              maxMinutes={maxMinutes}
              disabled={resetting}
              parametersDisabled={!localSessionParameters}
              countDisabled={api && active === "1024proxy"}
              fixedCount={singleGateway}
              earlyRotation={value.early_rotation}
              onEarlyRotation={tnb ? (early_rotation) => patch({ early_rotation }, true) : undefined}
              onMode={(session_type) => patch({ session_type }, true)}
              onMinutes={(minutes) => patch({ session_minutes: Math.min(maxMinutes, Math.max(1, Number(minutes) || 1)) })}
              onCount={(count) => patch({ generation_count: Math.min(1000, Math.max(1, Number(count) || 1)) })}
            />}
          />
          {singleGateway && <p className="m-0 text-help text-text-sub-600">{t("provider.singleGateway")}</p>}
          <ProviderAdvancedOptions
            provider={active}
            disabled={resetting}
            open={create || configuringBothMethods || advancedOpen || undefined}
            gateway={value[gatewayKey] ?? ""}
            onGatewayChange={(gateway) => patch({ [gatewayKey]: custom && gateway ? `${value.custom_kind}://${gateway}` : gateway })}
            website={custom ? value.custom_website : undefined}
            onWebsiteChange={custom ? (custom_website) => patch({ custom_website }) : undefined}
            access={api ? {
              method: "api",
              server: tnb
                ? {
                    value: value.tnb_server,
                    // Each extraction server has its own location inventory.
                    onChange: (tnb_server) => patch({ tnb_server, country: "", state: "", city: "" }, true),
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
        <div className="flex flex-wrap items-center gap-3">
          <Button type="button" variant="neutral" mode="stroke" size="xsmall" isLoading={resetting} onClick={() => void resetDefaults()}>
            {t("provider.resetDefaults")}
          </Button>
          {onDelete && <Button type="button" variant="neutral" mode="ghost" size="xsmall" onClick={onDelete}>{t("provider.deleteCustom")}</Button>}
          <span role="status" className="min-h-[18px] text-help text-text-sub-600">
            {saving || queuedSave ? t("provider.saving")
              : resetNotice ? t("provider.resetDone")
              : saved ? t("provider.saved")
              : create && !createReady ? t("provider.autoSaveHint")
              : ""}
          </span>
        </div>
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
