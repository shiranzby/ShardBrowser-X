import { memo, useCallback, useEffect, useRef, useState } from "react";
import { Badge, Button, Checkbox, IconButton, Input, Modal, Select, Switch, Textarea, Tooltip } from "@proxyshard/shardx-ui-kit";
import { RefreshIcon } from "../../../shared/icons";
import { CountryFlag } from "../../../shared/ui/CountryFlag";
import { ProxyKind } from "../../../shared/ui/ProxyAddress";
import { WindowedRows } from "../../../shared/ui/WindowedRows";
import { toast } from "../../../shared/model/toast";
import { proxyChainErrorText } from "../../../shared/lib/proxyChainError";
import { useT } from "../../../shared/i18n";
import type { ProxyEntry, BulkRowState } from "../../../entities/proxy";
import { proxyBulkParse, proxyBulkSave, proxyFullTest, proxyStatus, readHy2Options, sameProxy, tnbProxyExtract, useProxy, writeHy2Options, type ProxyTestRouteOverride, type TnbExtractRequest } from "../../../entities/proxy";
import { providerDefaultsGet, providerExtract1024, providerExtractCustom, providerGenerate, providerGenerateMany, providerGenerateTnb, type ProviderDefaults } from "../../../entities/proxy";
import { ProxyFolderSelect } from "../../../entities/proxy";
import { ProviderDefaultsPanel } from "./ProviderDefaultsPanel";
import { ProviderFormFields } from "./ProviderFormFields";
import { ProviderMethodSelect, providerMethod, providerMethods, type ProviderMethod } from "./ProviderMethodSelect";
import { ProviderAdvancedOptions, ProviderWebsiteLink, TNB_DEFAULT_EXTRACT_SERVER, TNB_DEFAULT_GATEWAY, extractServerUrl, providerWebsiteUrl } from "./ProviderEndpointFields";
import { ProviderSessionFields } from "./ProviderSessionFields";
import { GeoNamesLocationFields } from "./GeoNamesLocationFields";
import { TnbGeoFields, type TnbGeo } from "./TnbGeoFields";
import { NumField } from "../../../shared/ui/NumField";
import { SelectField } from "../../../shared/ui/SelectField";
import { ChainPolicyField } from "../../../shared/ui/ChainPolicyField";
import { tnbErrorText, tnbGeoDefaults, tnbRequest } from "./TnbExtractForm";

const EMPTY_LOCATION = { country: "", state: "", city: "" };

/// `onClose` gets the id of the proxy saved when it was the only one, for the
/// page to open in Peek (or not, when the setup checklist opened the importer).
export function ProxyBulkImporter({ open, initialSource = "custom", onAdded, onClose }: {
  open: boolean;
  initialSource?: string;
  onAdded?: (ids: string[]) => void;
  onClose: (added?: string) => void;
}) {
  const t = useT();
  const [text, setText] = useState("");
  const [kind, setKind] = useState<ProxyEntry["kind"]>("socks5");
  const [rows, setRows] = useState<BulkRowState[]>([]);
  const [extractedRoute, setExtractedRoute] = useState<TnbExtractRequest["route"] | null>(null);
  const [extractedFirstHopProxyId, setExtractedFirstHopProxyId] = useState("");
  const [previewTestRoute, setPreviewTestRoute] = useState<ProxyTestRouteOverride | null>(null);
  const [portInvalid, setPortInvalid] = useState(false);
  const [testingAll, setTestingAll] = useState(false);
  const [saving, setSaving] = useState(false);
  const [source, setSource] = useState(initialSource);
  const [methodOverride, setMethodOverride] = useState<ProviderMethod | null>(null);
  const [relayExtractUrl, setRelayExtractUrl] = useState("");
  const [relayCount, setRelayCount] = useState("");
  const [extractRoute, setExtractRoute] = useState<TnbExtractRequest["route"]>("system");
  const [extractFirstHopProxyId, setExtractFirstHopProxyId] = useState("");
  const [defaults, setDefaults] = useState<ProviderDefaults | null>(null);
  const [defaultsFailed, setDefaultsFailed] = useState(false);
  const [defaultsAttempt, setDefaultsAttempt] = useState(0);
  const [tnbDefaults, setTnbDefaults] = useState<ProviderDefaults | null>(null);
  const [tnbDefaultsAttempt, setTnbDefaultsAttempt] = useState(0);
  const [customDefaultsAttempt, setCustomDefaultsAttempt] = useState(0);
  const [tnbDefaultsFailed, setTnbDefaultsFailed] = useState(false);
  const [defaultsFocusToken, setDefaultsFocusToken] = useState(0);
  const defaultsDisclosure = useRef<HTMLDetailsElement>(null);
  const customId = source.startsWith("custom-provider:") ? source.slice("custom-provider:".length) : undefined;
  const legacyCustom = source === "custom-provider";
  const isCustomProvider = legacyCustom || Boolean(customId);
  const [customDefaults, setCustomDefaults] = useState<{ source: string; value: ProviderDefaults | null; missing?: boolean } | null>(null);
  const selectedCustom = customDefaults?.source === source ? customDefaults : null;
  const activeDefaults = source === "custom" ? null : isCustomProvider ? selectedCustom?.value ?? null : source === "tnb" ? tnbDefaults : defaults;
  const isTnb = source === "tnb";
  const isRelay = source === "1024proxy";
  const activeProvider = isTnb ? "tnbproxy" : isRelay ? "1024proxy" : "custom";
  const methods = providerMethods(activeDefaults, activeProvider);
  const configuredMethod = providerMethod(activeDefaults, activeProvider, methods);
  const method = methodOverride && methods.includes(methodOverride) ? methodOverride : configuredMethod;
  const usesApi = method === "api";
  const tnbAccount = isTnb && !usesApi;
  const tnbExtraction = isTnb && usesApi;
  const relayExtraction = isRelay && usesApi;
  const customExtraction = isCustomProvider && usesApi;
  const showExtractRoute = isTnb || relayExtraction || customExtraction;
  const [providerName, setProviderName] = useState("");
  const [providerFolder, setProviderFolder] = useState<string | null>(null);
  const destinationFolder = providerFolder ?? activeDefaults?.folder ?? "";
  const [tnbServerOverride, setTnbServerOverride] = useState<string | null>(null);
  const [tnbGatewayOverride, setTnbGatewayOverride] = useState<string>();
  const tnbServer = (tnbServerOverride ?? tnbDefaults?.tnb_server) || TNB_DEFAULT_EXTRACT_SERVER;
  const [tnbLocation, setTnbLocation] = useState<TnbGeo | null>(null);
  const tnbGeo = tnbLocation ?? (tnbServerOverride ? { country: null, region: null, city: null } : tnbGeoDefaults(tnbDefaults ?? EMPTY_LOCATION));
  const [locationOverride, setLocationOverride] = useState<typeof EMPTY_LOCATION | null>(null);
  const location = isTnb ? {
    country: tnbGeo.country?.code ?? "", state: tnbGeo.region?.code ?? "", city: tnbGeo.city?.code ?? "",
  } : locationOverride ?? (activeDefaults ? {
    country: activeDefaults.country, state: activeDefaults.state, city: activeDefaults.city,
  } : EMPTY_LOCATION);
  const { country, state, city } = location;
  const [batchCount, setBatchCount] = useState<string | null>(null);
  const [kindOverride, setKindOverride] = useState<ProxyEntry["kind"]>();
  const providerKind = kindOverride ?? (isTnb ? activeDefaults?.tnb_kind : isRelay ? activeDefaults?.relay_kind : activeDefaults?.custom_kind) ?? "socks5";
  const [sessionOverride, setSessionOverride] = useState<"sticky" | "rotating" | "per_request" | null>(null);
  const [minutesOverride, setMinutesOverride] = useState<string | null>(null);
  const [rotationOverride, setRotationOverride] = useState<boolean | null>(null);
  const alternateSession = isTnb ? "rotating" : "per_request";
  const sessionType = sessionOverride ?? ((activeDefaults?.session_type ?? "sticky") === "sticky" ? "sticky" : alternateSession);
  const maxMinutes = isTnb ? 180 : isRelay ? 120 : 1440;
  const minutesText = minutesOverride ?? String(Math.min(activeDefaults?.session_minutes ?? maxMinutes, maxMinutes));
  const sessionMinutes = sessionType === "sticky" ? Number(minutesText) : 0;
  const earlyRotation = rotationOverride ?? activeDefaults?.early_rotation ?? false;
  const supportsSession = isTnb || (isRelay && !usesApi);
  const canGenerateBatch = (tnbAccount || (isRelay && !usesApi)) && sessionType === "sticky";
  const invalidSession = supportsSession && sessionType === "sticky"
    && (!Number.isInteger(sessionMinutes) || sessionMinutes < 1 || sessionMinutes > maxMinutes);
  const countText = batchCount ?? String(activeDefaults?.generation_count ?? 10);
  const generationCount = canGenerateBatch || customExtraction || tnbExtraction ? Number(countText) : 1;
  const relayCountOverride = relayCount === "" ? undefined : Number(relayCount);
  const invalidCount = relayExtraction
    ? relayCountOverride !== undefined && (!/^\d+$/.test(relayCount) || relayCountOverride < 1 || relayCountOverride > 1000)
    : !Number.isInteger(generationCount) || generationCount < 1 || generationCount > 1000;
  const resetProviderDraft = () => {
    setMethodOverride(null);
    setDefaultsFocusToken(0);
    setRelayExtractUrl("");
    setRelayCount("");
    setExtractRoute("system");
    setExtractFirstHopProxyId("");
    setProviderName("");
    setProviderFolder(null);
    setTnbServerOverride(null);
    setTnbGatewayOverride(undefined);
    setTnbLocation(null);
    setLocationOverride(null);
    setBatchCount(null);
    setKindOverride(undefined);
    setSessionOverride(null);
    setMinutesOverride(null);
    setRotationOverride(null);
  };
  useEffect(() => {
    if (open && activeDefaults) {
      setExtractRoute(activeDefaults.extract_route ?? (activeDefaults.use_system_proxy ? "system" : "direct"));
      setExtractFirstHopProxyId(activeDefaults.extract_first_hop_proxy_id ?? "");
    }
  }, [open, source, activeDefaults?.extract_route, activeDefaults?.extract_first_hop_proxy_id, activeDefaults?.use_system_proxy]);
  useEffect(() => {
    setRelayExtractUrl("");
    if (!open) {
      rowsEpoch.current++;
      pending.current.clear();
      manualToggled.current.clear();
      setTestingAll(false);
      return;
    }
    setSource(initialSource);
    setExtractedRoute(null);
    setExtractedFirstHopProxyId("");
    setPreviewTestRoute(null);
    setDefaults(null);
    setDefaultsFailed(false);
    setTnbDefaults(null);
    setTnbDefaultsFailed(false);
    resetProviderDraft();
  }, [open, initialSource]);
  useEffect(() => {
    if (!open) return;
    let live = true;
    void providerDefaultsGet({ tnb: true }).then((v) => {
      if (!live) return;
      setTnbDefaults(v);
      setTnbDefaultsFailed(false);
    }).catch(() => { if (live) setTnbDefaultsFailed(true); });
    return () => { live = false; };
  }, [open, tnbDefaultsAttempt]);
  useEffect(() => {
    if (!open) return;
    let live = true;
    void providerDefaultsGet().then((value) => {
      if (live) {
        setDefaults((current) => current ?? value);
      }
    }).catch(() => {
      if (live) setDefaultsFailed(true);
    });
    return () => { live = false; };
  }, [open, defaultsAttempt]);
  useEffect(() => {
    if (!open || !isCustomProvider) return;
    setCustomDefaults(null);
    let live = true;
    const scope = { customProviderId: customId, legacyCustom };
    void providerDefaultsGet(scope).then((value) => {
      if (live) setCustomDefaults((current) => current?.source === source && current.value ? current : { source, value });
    }).catch((error) => {
      if (live) setCustomDefaults((current) => current?.source === source && current.value
        ? current
        : { source, value: null, missing: String(error).includes("provider_not_found") });
    });
    return () => { live = false; };
  }, [open, source, customId, isCustomProvider, legacyCustom, customDefaultsAttempt]);
  const previewRows = (
    entries: ProxyEntry[],
    route: TnbExtractRequest["route"] | null = null,
    firstHopProxyId = "",
    autoTest = false,
  ) => {
    const name = providerName.trim();
    const effectiveFirstHop = route === "first_hop" ? firstHopProxyId.trim() : "";
    const epoch = ++rowsEpoch.current;
    pending.current.clear();
    manualToggled.current.clear();
    const nextRouteOverride: ProxyTestRouteOverride | null = route
      ? { route, ...(effectiveFirstHop ? { first_hop_proxy_id: effectiveFirstHop } : {}) }
      : null;
    setExtractedRoute(route);
    setExtractedFirstHopProxyId(effectiveFirstHop);
    setPreviewTestRoute(nextRouteOverride);
    const nextRows: BulkRowState[] = entries.map((entry, index) => ({
      entry: {
        ...entry,
        folder: destinationFolder,
        name: name ? (entries.length === 1 ? name : `${name} ${index + 1}`) : entry.name,
      },
      selected: true,
      status: autoTest ? "testing" : "idle",
    }));
    rowsRef.current = nextRows;
    setRows(nextRows);
    if (autoTest && nextRows.length > 0) {
      void runTestBatch(nextRows.map((r) => r.entry), route, nextRouteOverride, epoch, true);
    } else {
      setTestingAll(false);
    }
  };
  const tagLocations = (entries: ProxyEntry[]) => entries.map((entry) => ({
    ...entry,
    country: country.trim().toUpperCase() || entry.country,
    provider_options: {
      ...(entry.provider_options ?? {}),
      ...(country.trim() ? { country: country.trim().toUpperCase() } : {}),
      ...(state.trim() ? { state: state.trim() } : {}),
      ...(city.trim() ? { city: city.trim() } : {}),
    },
  }));
  const generate = async () => {
    if (extraction.current || invalidCount || invalidSession || !activeDefaults) return;
    extraction.current = true; setExtracting(true); setExtractError(null);
    try {
      const count = generationCount;
      const entries = tnbAccount
        ? await providerGenerateTnb({
            country, state, city, count, kind: providerKind,
            session_type: sessionType, session_minutes: sessionMinutes,
          }, { gateway: tnbGatewayOverride, early_rotation: earlyRotation })
        : customExtraction
        ? await providerExtractCustom(
            customId,
            count,
            providerKind,
            extractRoute,
            extractRoute === "first_hop" ? extractFirstHopProxyId : undefined,
          )
        : count > 1
        ? await providerGenerateMany(
            country,
            state.trim(),
            city.trim(),
            count,
            sessionMinutes,
            isCustomProvider,
            customId,
            sessionType,
            providerKind,
          )
        : [await providerGenerate(
          country,
          state.trim(),
          city.trim(),
          isCustomProvider,
          customId,
          isRelay ? sessionMinutes : undefined,
          isRelay ? sessionType : undefined,
          providerKind,
        )];
      const usesRoute = isTnb || customExtraction;
      previewRows(
        isRelay ? entries : tagLocations(entries),
        usesRoute ? extractRoute : null,
        usesRoute && extractRoute === "first_hop" ? extractFirstHopProxyId : "",
        true,
      );
    } catch (e) {
      const error = String(e instanceof Error ? e.message : e);
      setExtractError(error.includes("provider_invalid_extract_url") ? t("provider.invalidExtractUrl")
        : error.includes("provider_invalid_relay") ? t("provider.invalidGateway")
        : error.includes("provider_defaults_invalid") ? t("provider.defaultsInvalid")
        : error.includes("provider_credentials_unavailable") || error.includes("tnb_credentials_unavailable") ? t("provider.credentialsUnavailable")
        : error.includes("provider_defaults_busy") ? t("provider.defaultsBusy")
        : error.includes("provider_defaults_unreadable") ? t("provider.defaultsUnreadable")
        : error.includes("provider_not_found") ? t("provider.notFound")
        : error.includes("provider_single_gateway") ? t("provider.singleGateway")
        : error.includes("provider_region_template_required") ? t("provider.templateRequired")
        : error.includes("provider_region_invalid") ? t("provider.regionInvalid")
        : customExtraction ? customExtractError(error) : t("provider.credentialsRequired"));
    }
    finally { extraction.current = false; setExtracting(false); }
  };
  const customExtractError = (error: string) => {
    switch (error) {
      case "tnb_api_credentials_required": return t("provider.credentialsRequired");
      case "tnb_credentials_unavailable": return t("provider.credentialsUnavailable");
      case "tnb_auth_required": return t("provider.authFailed");
      case "tnb_whitelist_required": return t("provider.extractAllowlist");
      case "provider_extract_quota": return t("provider.extractQuota");
      case "tnb_no_proxies": return t("provider.extractEmpty");
      case "tnb_route_failed": return t("tnb.errorRoute");
      case "tnb_timeout": return t("tnb.errorTimeout");
      case "tnb_response_too_large": return t("tnb.errorLarge");
      default: return t("provider.extractFailed");
    }
  };
  const [extracting, setExtracting] = useState(false);
  const [extractError, setExtractError] = useState<string | null>(null);
  const extraction = useRef(false);
  // A second press while the first is saving would save it again.
  const adding = useRef(false);
  // Closed while Add saved (Esc, the backdrop, Cancel): the proxies are
  // still added, but no Peek opens for a dialog the person already left.
  const openRef = useRef(open);
  openRef.current = open;

  const extract = async () => {
    if (extraction.current) return;
    if (!tnbDefaults) return;
    const firstHop = extractRoute === "first_hop" ? extractFirstHopProxyId.trim() : "";
    const request = tnbRequest({
      ...tnbGeo, server: extractServerUrl(tnbServer), plan_name: tnbDefaults.tnb_plan,
      provider_name: tnbDefaults.name, kind: providerKind, count: countText, ttl: String(sessionMinutes),
      pre: sessionType === "sticky" && earlyRotation, route: extractRoute,
      ...(firstHop ? { first_hop_proxy_id: firstHop } : {}),
    });
    if (!request) { setExtractError(t("tnb.errorInvalid")); return; }
    extraction.current = true;
    setExtracting(true);
    setExtractError(null);
    try {
      const result = await tnbProxyExtract(request);
      if (result.entries.length === 0) { setExtractError(t("tnb.errorEmpty")); return; }
      previewRows(result.entries, result.route, firstHop, true);
    } catch (e) { setExtractError(tnbErrorText(t, e)); }
    finally { extraction.current = false; setExtracting(false); }
  };

  const extractRelay = async () => {
    if (extraction.current || invalidCount || (!relayExtractUrl.trim() && !defaults?.relay_extract_url_saved)) return;
    const firstHop = extractRoute === "first_hop" ? extractFirstHopProxyId.trim() : "";
    extraction.current = true;
    setExtracting(true);
    setExtractError(null);
    try {
      const entries = await providerExtract1024(
        relayExtractUrl.trim(),
        providerKind,
        extractRoute,
        relayCountOverride,
        firstHop || undefined,
      );
      previewRows(tagLocations(entries), extractRoute, firstHop, true);
      setRelayExtractUrl("");
    } catch (error) {
      const key = String(error instanceof Error ? error.message : error);
      switch (key) {
        case "provider_invalid_extract_url": setExtractError(t("provider.invalidExtractUrl")); break;
        case "provider_invalid_extract_count": setExtractError(t("provider.generationCountRange")); break;
        case "provider_extract_count_from_link": setExtractError(t("provider.relayCountFromLinkError")); break;
        case "provider_credentials_unavailable": setExtractError(t("provider.credentialsUnavailable")); break;
        case "provider_defaults_unreadable": setExtractError(t("provider.defaultsUnreadable")); break;
        case "provider_extract_quota": setExtractError(t("provider.extractQuota")); break;
        case "tnb_whitelist_required": setExtractError(t("provider.extractAllowlist")); break;
        case "tnb_auth_required": setExtractError(t("provider.relayExtractLinkRejected")); break;
        case "tnb_no_proxies": setExtractError(t("provider.extractEmpty")); break;
        case "tnb_route_failed": setExtractError(t("tnb.errorRoute")); break;
        case "tnb_timeout": setExtractError(t("tnb.errorTimeout")); break;
        case "tnb_response_too_large": setExtractError(t("tnb.errorLarge")); break;
        default: setExtractError(t("provider.extractFailed"));
      }
    } finally { extraction.current = false; setExtracting(false); }
  };

  const parseText = async (value: string, defaultKind: ProxyEntry["kind"]) => {
    if (!value.trim()) { toast.err(t("proxyBulkImporter.nothingToParse")); return; }
    try {
      const parsed = await proxyBulkParse(value, defaultKind);
      if (parsed.length === 0) { toast.err(t("proxyBulkImporter.noValidLines")); return; }
      rowsEpoch.current++;
      pending.current.clear();
      manualToggled.current.clear();
      setTestingAll(false);
      setPortInvalid(false);
      setRows(parsed.map((e) => ({ entry: e, selected: true, status: "idle" })));
    } catch (e) { toast.fail({ title: t("proxyBulkImporter.previewFailed"), detail: e }); }
  };

  const enterManually = () => {
    rowsEpoch.current++;
    pending.current.clear();
    manualToggled.current.clear();
    setTestingAll(false);
    setPortInvalid(false);
    setRows([{ selected: true, status: "idle", entry: {
      id: crypto.randomUUID(), name: "", host: "", port: 0, kind,
      username: "", password: "", country: "", notes: "", provider_id: "manual", folder: "",
    } }]);
  };

  // Test results wait in a buffer and reach the rows once per frame: "Test
  // all" over 1,000 lines renders about once a frame, not once per result
  // over every row (PERF-19).
  const rowsRef = useRef(rows);
  rowsRef.current = rows;
  const rowsEpoch = useRef(0);
  const manualToggled = useRef<Set<number>>(new Set());
  const pending = useRef(new Map<number, Partial<BulkRowState>>());
  const frame = useRef(0);
  const put = useCallback((idx: number, patch: Partial<BulkRowState>, epoch: number) => {
    if (epoch !== rowsEpoch.current) return;
    pending.current.set(idx, { ...pending.current.get(idx), ...patch });
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      const batch = pending.current;
      pending.current = new Map();
      if (batch.size === 0) return;
      setRows((rs) => rs.map((r, i) => (batch.has(i) ? { ...r, ...batch.get(i) } : r)));
    });
  }, []);
  useEffect(() => () => cancelAnimationFrame(frame.current), []);

  const runTestRow = useCallback(async (
    idx: number,
    entry: ProxyEntry,
    route: TnbExtractRequest["route"] | null,
    routeOverride: ProxyTestRouteOverride | null,
    epoch: number,
    autoUncheckFailed: boolean,
  ) => {
    if (epoch !== rowsEpoch.current) return;
    put(idx, { status: "testing" }, epoch);
    try {
      const testedEntry = route === "first_hop"
        ? { ...entry, proxy_chain_policy: "enabled" as const }
        : entry;
      const snap = await proxyFullTest(testedEntry, routeOverride ?? undefined);
      if (epoch !== rowsEpoch.current || rowsRef.current[idx]?.entry.id !== entry.id) return;
      const ok = proxyStatus(snap) === "ok";
      const failDetail = proxyChainErrorText(t, snap.chain_error)
        || snap.chain_error?.message
        || snap.geo_error
        || snap.content?.error
        || undefined;
      put(idx, {
        status: ok ? "ok" : "fail",
        error: ok ? undefined : failDetail,
        tcp_ms: snap.tcp_ms,
        udp_ms: snap.udp_ms,
        country: snap.country_code || rowsRef.current[idx]?.country,
        entry: { ...entry, country: snap.country_code || entry.country },
        ...(!ok && autoUncheckFailed && !manualToggled.current.has(idx) ? { selected: false } : {}),
      }, epoch);
    } catch (e) {
      if (epoch !== rowsEpoch.current || rowsRef.current[idx]?.entry.id !== entry.id) return;
      put(idx, {
        status: "fail",
        error: String(e),
        ...(autoUncheckFailed && !manualToggled.current.has(idx) ? { selected: false } : {}),
      }, epoch);
    }
  }, [put, t]);

  const runTestBatch = useCallback(async (
    entries: ProxyEntry[],
    route: TnbExtractRequest["route"] | null,
    routeOverride: ProxyTestRouteOverride | null,
    epoch: number,
    autoUncheckFailed: boolean,
  ) => {
    setTestingAll(true);
    const CONCURRENCY = 5;
    let cursor = 0;
    try {
      await Promise.all(
        Array.from({ length: Math.min(CONCURRENCY, entries.length) }, async () => {
          while (cursor < entries.length) {
            if (epoch !== rowsEpoch.current) break;
            const i = cursor++;
            const entry = entries[i];
            if (!entry) break;
            await runTestRow(i, entry, route, routeOverride, epoch, autoUncheckFailed);
          }
        }),
      );
    } finally {
      if (epoch === rowsEpoch.current) setTestingAll(false);
    }
  }, [runTestRow]);

  const testOne = useCallback(async (idx: number) => {
    const epoch = rowsEpoch.current;
    const entry = rowsRef.current[idx]?.entry;
    if (!entry) return;
    await runTestRow(idx, entry, extractedRoute, previewTestRoute, epoch, false);
  }, [extractedRoute, previewTestRoute, runTestRow]);

  const toggle = useCallback((idx: number) => {
    manualToggled.current.add(idx);
    const queued = pending.current.get(idx);
    if (queued && "selected" in queued) {
      const { selected: _ignored, ...rest } = queued;
      pending.current.set(idx, rest);
    }
    setRows((rs) => rs.map((x, j) => (j === idx ? { ...x, selected: !x.selected } : x)));
  }, []);

  const testAll = async () => {
    const epoch = rowsEpoch.current;
    await runTestBatch(rowsRef.current.map((r) => r.entry), extractedRoute, previewTestRoute, epoch, false);
  };

  // Every paste goes through the preview first, one line too, so a proxy
  // can be tested before it is added. One proxy added opens in Peek, as New
  // profile does (CRAFT-26); several say how many in a toast.
  const saveSelected = async () => {
    if (adding.current) return;
    const entries = rows.filter((r) => r.selected).map((r) => {
      const entry = r.entry;
      return source === "custom" && rows.length === 1
        ? {
          ...entry,
          name: entry.name.trim() || `${entry.host.trim()}:${entry.port}`,
          host: entry.host.trim(),
          country: entry.country.trim().toUpperCase(),
          provider_options: { ...(entry.provider_options ?? {}), folder: entry.folder?.trim() ?? "" },
        }
        : entry;
    });
    if (entries.length === 0) { toast.err(t("proxyBulkImporter.nothingSelected")); return; }
    adding.current = true;
    setSaving(true);
    try {
      const n = await proxyBulkSave(entries);
      rowsEpoch.current++;
      pending.current.clear();
      setTestingAll(false);
      await useProxy.getState().reload();
      // The entry keeps the id it was parsed with; one the save skipped (an
      // identical proxy was already there) opens that proxy instead. Never
      // by host, port and user alone: several proxies can share them and
      // differ by password (a session in it).
      const { proxies } = useProxy.getState();
      const savedIds = entries
        .map((entry) => (proxies.find((p) => p.id === entry.id) ?? proxies.find((p) => sameProxy(p, entry)))?.id)
        .filter((id): id is string => Boolean(id));
      onAdded?.(savedIds);
      const added = entries.length === 1 ? savedIds[0] : undefined;
      // Several, one not in the list read back, or the dialog already gone:
      // say how many, rather than end with nothing to show for it.
      if (!added || !openRef.current) toast.ok(n === 1 ? t("proxyBulkImporter.importedOne", { n }) : t("proxyBulkImporter.importedMany", { n }));
      if (openRef.current) onClose(added);
    } catch (e) { toast.fail({ title: t("proxyBulkImporter.addFailed"), detail: e }); }
    finally {
      adding.current = false;
      setSaving(false);
    }
  };

  const allSel = rows.length > 0 && rows.every((r) => r.selected);
  const selCount = rows.filter((r) => r.selected).length;
  const single = source === "custom" && rows.length === 1 ? rows[0] : null;
  const singleHy2 = single?.entry.kind === "hy2" ? readHy2Options(single.entry.provider_options) : null;
  const invalid = single !== null && (
    portInvalid || !single.entry.port || !single.entry.host.trim()
    || Boolean(singleHy2 && singleHy2.obfs === "salamander" && !singleHy2.obfsPassword)
  );
  const actionLabel = tnbExtraction || relayExtraction || customExtraction
    ? t("tnb.extract") : source === "custom" ? t("proxyBulkImporter.parse") : t("provider.generate");
  const action = tnbExtraction ? extract : relayExtraction ? extractRelay
    : source === "custom" ? () => void parseText(text, kind) : generate;
  const providerWebsite = providerWebsiteUrl(isTnb ? "tnbproxy" : isRelay ? "1024proxy" : "custom", activeDefaults?.custom_website);
  const gateway = isTnb ? (tnbGatewayOverride ?? tnbDefaults?.tnb_relay) || TNB_DEFAULT_GATEWAY : isRelay ? defaults?.relay : activeDefaults?.custom_server;
  const accountName = isTnb ? tnbDefaults?.tnb_proxy_username : isRelay ? defaults?.username : activeDefaults?.custom_proxy_username;
  const hasPassword = isTnb ? tnbDefaults?.tnb_proxy_password_saved : isRelay ? defaults?.password_saved : activeDefaults?.custom_proxy_password_saved;
  const passwordKey = isTnb ? "tnb_proxy_password" : isRelay ? "password" : "custom_proxy_password";
  const accountUnavailable = activeDefaults?.unavailable_credentials?.includes(passwordKey);
  const missingAccount = !usesApi && !!activeDefaults
    && (accountUnavailable || ((isTnb || isRelay) && (!accountName?.trim() || !hasPassword)));
  const missingRelayLink = relayExtraction && !!defaults && !relayExtractUrl.trim() && !defaults.relay_extract_url_saved;
  const customLinkUnavailable = activeDefaults?.unavailable_credentials?.includes("custom_extract_url");
  const missingCustomLink = customExtraction && !!activeDefaults && (!activeDefaults.custom_extract_url_saved || customLinkUnavailable);
  const missingCustomGateway = isCustomProvider && !usesApi && !!activeDefaults && !methods.includes("account");
  const providerInputHelp = missingCustomLink
    ? t(customLinkUnavailable ? "provider.credentialsUnavailable" : "provider.customExtractUrlHint")
    : missingCustomGateway ? t("provider.invalidGateway")
      : missingAccount ? t(accountUnavailable ? "provider.credentialsUnavailable" : "provider.credentialsRequired") : null;
  const missingInput = (source !== "custom" && !activeDefaults)
    || missingAccount
    || missingRelayLink
    || missingCustomLink
    || missingCustomGateway;
  const providerDisabled = extracting || !activeDefaults;
  const changeSingle = (patch: Partial<ProxyEntry>) => {
    setRows(([row]) => [{ selected: row.selected, status: "idle", entry: { ...row.entry, ...patch } }]);
  };

  return (
    <Modal
      open={open}
      onClose={() => { if (!extraction.current) onClose(); }}
      title={t("proxyBulkImporter.title")}
      size="lg"
      // Pasted lines or parsed rows: Esc and the backdrop ask first (IFACE-08).
      dirty={text.trim() !== "" || rows.length > 0 || source !== initialSource}
      footer={
        <div className="flex items-center justify-end gap-2">
          {/* Cancel cannot stop a save that has started (Esc and the backdrop close without a Peek). */}
          <Button variant="neutral" mode="stroke" size="xsmall" disabled={extracting || saving} onClick={() => onClose()}>{t("proxyBulkImporter.cancel")}</Button>
          {rows.length === 0 ? (
            <Button variant="primary" mode="filled" size="xsmall" aria-label={actionLabel} disabled={saving || extracting || invalidSession || invalidCount || missingInput} isLoading={extracting} onClick={action}>
              {actionLabel}
            </Button>
          ) : (
            <Button variant="primary" mode="filled" size="xsmall" disabled={saving || invalid || selCount === 0} isLoading={saving} onClick={saveSelected}>
              {selCount === 1 ? t("proxyBulkImporter.importCountOne") : t("proxyBulkImporter.importCount", { n: selCount })}
            </Button>
          )}
        </div>
      }
    >
      <div className="flex min-h-0 flex-col gap-3">
        {rows.length === 0 ? (
          <>
            <Select label={t("tnb.source")} size="xsmall" value={source} disabled={extracting} onChange={(next) => {
              if (next === source) return;
              setSource(next);
              setCustomDefaults(null);
              resetProviderDraft();
              setExtractError(null);
            }} options={[
              { value: "custom", label: t("tnb.custom") },
              { value: "tnb", label: t("tnb.provider") },
              { value: "1024proxy", label: t("provider.name1024") },
              ...(defaults?.custom_server || defaults?.custom_extract_url_saved ? [{ value: "custom-provider", label: defaults.custom_name || t("provider.custom") }] : []),
              ...(defaults?.custom_providers ?? []).map(({ id, name }) => ({ value: `custom-provider:${id}`, label: name })),
            ]} />
            {source !== "custom" ? <>
              <details ref={defaultsDisclosure} className="text-secondary" data-provider-defaults-disclosure>
                <summary className="cursor-pointer py-1 text-text-sub-600">{t("provider.defaultsTitle")}</summary>
                <div className="py-3">
                  <ProviderDefaultsPanel
                    key={source}
                    customProviderId={customId}
                    provider={source === "tnb" ? "tnbproxy" : source === "1024proxy" ? "1024proxy" : "custom"}
                    preferredMethod={method}
                    expandAdvancedToken={defaultsFocusToken}
                    onSaved={(v) => {
                    if (isCustomProvider) {
                      setCustomDefaults({ source, value: v });
                      setDefaults((current) => current && ({
                        ...current,
                        custom_providers: v.custom_providers,
                        ...(legacyCustom ? {
                          custom_name: v.custom_name,
                          custom_server: v.custom_server,
                          custom_extract_url_saved: v.custom_extract_url_saved,
                        } : {}),
                      }));
                      return;
                    }
                    if (isRelay) {
                      setDefaults(v);
                      setDefaultsFailed(false);
                      return;
                    }
                    setTnbDefaults(v);
                    setTnbDefaultsFailed(false);
                  }} />
                </div>
              </details>
              <div className="flex min-w-0 flex-col gap-3" data-provider-batch={source} data-tnb-form={isTnb || undefined}>
                {(methods.length > 0 || /^https?:\/\//i.test(providerWebsite)) && (
                  <div className="flex flex-wrap items-end justify-between gap-3">
                    {methods.length > 0 && <div data-provider-method className="min-w-0 flex-1 sm:max-w-[24rem]">
                      <ProviderMethodSelect methods={methods} value={method} disabled={providerDisabled} onChange={(next) => {
                        setMethodOverride(next);
                        setExtractError(null);
                      }} />
                    </div>}
                    {/^https?:\/\//i.test(providerWebsite) && (
                      <div className="flex shrink-0 items-center gap-1.5">
                        <span className="text-secondary text-text-soft-400">{t("provider.website")}</span>
                        <ProviderWebsiteLink url={providerWebsite} />
                      </div>
                    )}
                  </div>
                )}
                {providerInputHelp && <div className="flex flex-wrap items-center gap-2">
                  <p role="status" className="m-0 text-help text-text-sub-600">{providerInputHelp}</p>
                  <Button type="button" size="xsmall" variant="neutral" mode="stroke" onClick={() => {
                    const disclosure = defaultsDisclosure.current;
                    if (!disclosure) return;
                    disclosure.open = true;
                    setDefaultsFocusToken((token) => token + 1);
                    disclosure.querySelector("summary")?.focus();
                  }}>{t("provider.defaultsTitle")}</Button>
                </div>}
                <ProviderFormFields
                  name={providerName} namePlaceholder={activeDefaults?.name || undefined} onNameChange={setProviderName}
                  folder={destinationFolder} onFolderChange={setProviderFolder}
                  protocol={providerKind} onProtocolChange={setKindOverride} disabled={providerDisabled}
                  extractRoute={showExtractRoute ? extractRoute : undefined}
                  extractFirstHopProxyId={showExtractRoute ? extractFirstHopProxyId : undefined}
                  onExtractRouteChange={showExtractRoute ? setExtractRoute : undefined}
                  onExtractFirstHopProxyIdChange={showExtractRoute ? setExtractFirstHopProxyId : undefined}
                  locationFields={isTnb
                    ? <TnbGeoFields server={extractServerUrl(tnbServer)} route={extractRoute}
                        firstHopProxyId={extractRoute === "first_hop" ? extractFirstHopProxyId : undefined}
                        value={tnbGeo} disabled={providerDisabled} onChange={setTnbLocation} />
                    : <GeoNamesLocationFields value={location} onChange={setLocationOverride} disabled={providerDisabled} />}
                  sessionFields={<ProviderSessionFields alternate={alternateSession}
                    mode={sessionType === "sticky" ? "sticky" : alternateSession}
                    minutes={minutesText} count={relayExtraction ? relayCount : countText} maxMinutes={maxMinutes} disabled={providerDisabled}
                    parametersDisabled={!supportsSession} fixedCount={!usesApi && !canGenerateBatch}
                    countPlaceholder={relayExtraction ? t("provider.relayCountFromLink") : undefined}
                    earlyRotation={earlyRotation} onEarlyRotation={isTnb ? setRotationOverride : undefined}
                    invalidCount={invalidCount} onMode={setSessionOverride} onMinutes={setMinutesOverride}
                    onCount={relayExtraction ? (count) => { setRelayCount(count); setExtractError(null); } : setBatchCount} />}
                />
                {tnbExtraction && <p className="m-0 text-help text-text-sub-600">{t("tnb.apiModeHint")}</p>}
                <ProviderAdvancedOptions provider={activeProvider} disabled={providerDisabled}
                  gateway={gateway ?? ""} onGatewayChange={isTnb ? setTnbGatewayOverride : undefined}
                  access={usesApi ? {
                    method: "api",
                    server: tnbExtraction ? {
                      value: tnbServer,
                      onChange: (server) => {
                        setTnbServerOverride(server);
                        setTnbLocation(null);
                        setExtractError(null);
                      },
                    } : relayExtraction ? {
                      value: relayExtractUrl,
                      hint: t("provider.relayExtractHelp"),
                      placeholder: defaults?.relay_extract_url_saved ? t("provider.keepExtractUrl") : undefined,
                      onChange: (next) => { setRelayExtractUrl(next); setExtractError(null); },
                    } : {
                      value: "",
                      placeholder: activeDefaults?.custom_extract_url_saved && !customLinkUnavailable
                        ? t("provider.savedExtractUrl") : undefined,
                    },
                  } : {
                    method: "account",
                    username: { value: accountName ?? "" },
                    password: { value: "", placeholder: hasPassword && !accountUnavailable ? t("provider.keepPassword") : undefined },
                  }}>
                  {tnbExtraction && <p className="m-0 text-help text-text-sub-600">{t("tnb.whitelist")}</p>}
                  {relayExtraction && <p className="m-0 text-help text-text-sub-600">{t("provider.relayExtractAllowlist")}</p>}
                </ProviderAdvancedOptions>
                {relayExtraction && <p className="m-0 text-help text-text-sub-600">
                  {missingRelayLink ? t("provider.relayExtractHelp") : t("provider.relayExtractLocationHelp")}
                </p>}
                {!usesApi && !canGenerateBatch && <p className="m-0 text-help text-text-sub-600">{t("provider.singleGateway")}</p>}
                {((isRelay && defaultsFailed && !defaults) || (isTnb && tnbDefaultsFailed) || (selectedCustom && !activeDefaults))
                  && <div className="flex flex-wrap items-center gap-2">
                    <p role="alert" className="m-0 text-help text-error-text">{t(selectedCustom?.missing ? "provider.notFound" : "provider.defaultsUnreadable")}</p>
                    {(isRelay || isTnb || (selectedCustom && !selectedCustom.missing)) && <Button type="button" variant="neutral" mode="stroke" size="xsmall" onClick={() => {
                      if (isRelay) {
                        setDefaultsFailed(false);
                        setDefaultsAttempt((attempt) => attempt + 1);
                      } else if (isTnb) {
                        setTnbDefaultsFailed(false);
                        setTnbDefaultsAttempt((attempt) => attempt + 1);
                      } else {
                        setCustomDefaultsAttempt((attempt) => attempt + 1);
                      }
                    }}>{t("listStates.retry")}</Button>}
                  </div>}
                {extractError && <p role="alert" className="m-0 text-help text-error-text">{extractError}</p>}
              </div>
            </> : <>
            <Select
              label={t("proxyBulkImporter.defaultTypeLabel")}
              size="xsmall"
              value={kind}
              onChange={(v) => setKind(v as ProxyEntry["kind"])}
              options={[
                { value: "socks5", label: "SOCKS5" },
                { value: "http", label: "HTTP" },
                { value: "https", label: "HTTPS" },
                { value: "hy2", label: t("hy2.protocolLabel") },
              ]}
            />
            <Textarea
              label={t("proxyBulkImporter.pasteLabel")}
              rows={12}
              className="mono"
              value={text}
              onChange={(e) => setText(e.target.value)}
              onPaste={(e) => {
                const pasted = e.clipboardData.getData("text");
                if (!pasted.trim()) return;
                e.preventDefault();
                const input = e.currentTarget;
                const merged = input.value.slice(0, input.selectionStart) + pasted + input.value.slice(input.selectionEnd);
                setText(merged);
                void parseText(merged, kind);
              }}
              placeholder={t("proxyBulkImporter.pastePlaceholder")}
            />
            <div className="flex flex-wrap items-center justify-between gap-2">
              <p className="m-0 text-secondary text-text-soft-400">{t("proxyBulkImporter.duplicatesNote")}</p>
              <Button variant="neutral" mode="stroke" size="3xsmall" onClick={enterManually}>{t("proxyBulkImporter.enterManually")}</Button>
            </div>
            </>}
          </>
        ) : (
          <>
            {extractedRoute && (() => {
              const previewParams = {
                n: rows.length,
                route: extractedRoute === "first_hop"
                  ? (() => {
                      const hop = useProxy.getState().proxies.find((p) => p.id === extractedFirstHopProxyId);
                      return hop ? `${t("tnb.firstHop")} (${hop.name || `${hop.host}:${hop.port}`})` : t("tnb.firstHop");
                    })()
                  : extractedRoute === "system" ? t("tnb.system") : t("tnb.direct"),
              };
              return (
                <p className="m-0 text-secondary text-text-sub-600" data-tnb-preview={tnbExtraction || undefined}>
                  {usesApi ? t("tnb.preview", previewParams) : t("provider.accountPreviewRoute", previewParams)}
                </p>
              );
            })()}
            {single && <fieldset disabled={saving || testingAll || single.status === "testing"} className="m-0 grid min-w-0 grid-cols-2 gap-3 border-0 p-0">
              <div className="col-span-2">
                <ProxyFolderSelect value={single.entry.folder ?? ""} onChange={(folder) => changeSingle({ folder })} />
              </div>
              <div className="col-span-2">
                <ChainPolicyField
                  value={single.entry.proxy_chain_policy ?? "inherit"}
                  onChange={(proxy_chain_policy) => changeSingle({ proxy_chain_policy })}
                />
              </div>
              <Input inputSize="xsmall" wrapperClassName="col-span-2" label={t("proxyEditor.nameLabel")} value={single.entry.name} placeholder={single.entry.host && single.entry.port ? `${single.entry.host}:${single.entry.port}` : t("proxyBulkImporter.namePlaceholder")} onChange={(e) => changeSingle({ name: e.target.value })} />
              <SelectField label={t("proxyEditor.typeLabel")} value={single.entry.kind} onChange={(kind) => changeSingle({ kind })} options={[
                { value: "socks5" as const, label: "SOCKS5" },
                { value: "http" as const, label: "HTTP" },
                { value: "https" as const, label: "HTTPS" },
                { value: "hy2" as const, label: t("hy2.protocolLabel") },
              ]} />
              <Input inputSize="xsmall" label={t("proxyEditor.countryLabel")} value={single.entry.country} onChange={(e) => changeSingle({ country: e.target.value })} />
              <Input inputSize="xsmall" label={t("proxyEditor.hostLabel")} value={single.entry.host} onChange={(e) => changeSingle({ host: e.target.value })} required />
              <NumField label={t("proxyEditor.portLabel")} value={single.entry.port || null} onClear={() => changeSingle({ port: 0 })} min={1} max={65535} onInvalid={setPortInvalid} onChange={(port) => changeSingle({ port })} />
              <Input inputSize="xsmall" label={t("proxyEditor.usernameLabel")} value={single.entry.username} onChange={(e) => changeSingle({ username: e.target.value })} />
              <Input inputSize="xsmall" label={t("proxyEditor.passwordLabel")} type="password" secret autoComplete="new-password" value={single.entry.password} onChange={(e) => changeSingle({ password: e.target.value })} />
              {singleHy2 && (
                <div className="col-span-2 grid grid-cols-2 gap-3 rounded-surface border border-stroke-soft-200 p-3" data-hy2-fields>
                  <Input inputSize="xsmall" label={t("hy2.sniLabel")} className="mono" placeholder={single.entry.host || "example.com"} value={singleHy2.sni} onChange={(e) => changeSingle({ provider_options: writeHy2Options(single.entry.provider_options, { sni: e.target.value }) })} />
                  <div className="flex items-center justify-between gap-2 pt-4">
                    <span className="text-secondary text-text-strong-950">{t("hy2.insecureLabel")}</span>
                    <Switch aria-label={t("hy2.insecureLabel")} checked={singleHy2.insecure} onChange={(insecure) => changeSingle({ provider_options: writeHy2Options(single.entry.provider_options, { insecure }) })} />
                  </div>
                  <SelectField
                    label={t("hy2.obfsLabel")}
                    value={singleHy2.obfs}
                    onChange={(obfs) => changeSingle({ provider_options: writeHy2Options(single.entry.provider_options, { obfs }) })}
                    options={[
                      { value: "" as const, label: t("hy2.obfsNone") },
                      { value: "salamander" as const, label: t("hy2.obfsSalamander") },
                    ]}
                  />
                  {singleHy2.obfs === "salamander" ? (
                    <Input inputSize="xsmall" label={t("hy2.obfsPasswordLabel")} type="password" secret autoComplete="new-password" value={singleHy2.obfsPassword} onChange={(e) => changeSingle({ provider_options: writeHy2Options(single.entry.provider_options, { obfsPassword: e.target.value }) })} />
                  ) : (
                    <Input inputSize="xsmall" label={t("hy2.certSha256Label")} className="mono" placeholder="sha256/..." value={singleHy2.pinSha256} onChange={(e) => changeSingle({ provider_options: writeHy2Options(single.entry.provider_options, { pinSha256: e.target.value }) })} />
                  )}
                  {singleHy2.obfs === "salamander" && (
                    <Input wrapperClassName="col-span-2" inputSize="xsmall" label={t("hy2.certSha256Label")} className="mono" placeholder="sha256/..." value={singleHy2.pinSha256} onChange={(e) => changeSingle({ provider_options: writeHy2Options(single.entry.provider_options, { pinSha256: e.target.value }) })} />
                  )}
                </div>
              )}
            </fieldset>}
            <div className="flex items-center gap-3 pb-1.5">
              <Checkbox
                checked={allSel}
                label={t("proxyBulkImporter.selectedCount", { n: selCount, total: rows.length })}
                onChange={(e) => {
                  rowsRef.current.forEach((_, idx) => manualToggled.current.add(idx));
                  setRows((rs) => rs.map((r) => ({ ...r, selected: e.target.checked })));
                }}
              />
              <div className="ml-auto flex gap-1.5">
                <Button variant="neutral" mode="stroke" size="3xsmall" disabled={saving || single?.status === "testing"} onClick={() => {
                  rowsEpoch.current++;
                  pending.current.clear();
                  manualToggled.current.clear();
                  setTestingAll(false);
                  setRows([]);
                  setExtractedRoute(null);
                  setExtractedFirstHopProxyId("");
                  setPreviewTestRoute(null);
                }}>{t("proxyBulkImporter.back")}</Button>
                <Button
                  variant="neutral"
                  mode="stroke"
                  size="3xsmall"
                  leftIcon={<RefreshIcon className="size-3.5" />}
                  onClick={testAll}
                  disabled={saving || testingAll || invalid || single?.status === "testing"}
                  isLoading={testingAll}
                >
                  {testingAll ? t("proxyBulkImporter.testingAll") : t("proxyBulkImporter.testAll")}
                </Button>
                <Tooltip content={t("proxyBulkImporter.keepWorkingHint")}>
                  <Button
                    variant="neutral"
                    mode="stroke"
                    size="3xsmall"
                    onClick={() => {
                      rowsRef.current.forEach((_, idx) => manualToggled.current.add(idx));
                      setRows((rs) =>
                        rs.map((r) => ({ ...r, selected: r.status === "ok" }))
                      );
                    }}
                  >
                    {t("proxyBulkImporter.keepWorkingOnly")}
                  </Button>
                </Tooltip>
              </div>
            </div>
            <WindowedRows
              className="max-h-[380px] overflow-y-auto py-2  overflow-x-hidden tile"
              count={rows.length}
              estimate={37}
              row={(i) => (
                <ImportRow key={`${rows[i].entry.host}:${rows[i].entry.port}:${i}`} r={rows[i]} i={i} onToggle={toggle} onTest={testOne} disabled={invalid} />
              )}
            />
          </>
        )}
      </div>
    </Modal>
  );
}

/// One parsed line. Memoized: a flush of results renders only the lines that changed.
const ImportRow = memo(function ImportRow({ r, i, onToggle, onTest, disabled }: {
  r: BulkRowState;
  disabled: boolean;
  i: number;
  onToggle: (i: number) => void;
  onTest: (i: number) => void;
}) {
  const t = useT();
  return (
    <div
      // A click anywhere on the row toggles its box, once (owner).
      onClick={(e) => { if (!(e.target as HTMLElement).closest("label,input,button,a,select")) onToggle(i); }}
      data-filled={r.status === "ok" || r.status === "fail" ? "" : undefined}
      className={`import-cols row-line row-line-hover relative cursor-pointer px-cell py-1.5 text-secondary${r.status === "ok" ? " bg-success-alpha-16/20" : r.status === "fail" ? " bg-error-alpha-16/20 opacity-85" : ""}`}
    >
      <Checkbox
        checked={r.selected}
        aria-label={t("proxyBulkImporter.selectRow", { host: `${r.entry.host}:${r.entry.port}` })}
        onChange={() => onToggle(i)}
      />
      {/* Owner feedback 5n: the same 12 px, muted look every
          other type+address pairing uses, not a colored badge —
          type and address stay one look everywhere they show. */}
      <ProxyKind kind={r.entry.kind} />
      <Tooltip content={`${r.entry.host}:${r.entry.port}${r.entry.username ? " @" + r.entry.username : ""}`}>
        <span className="min-w-0 overflow-hidden text-ellipsis whitespace-nowrap text-mono text-text-sub-600">
          {r.entry.host}:{r.entry.port}
          {r.entry.username && <span className="text-text-soft-400">, {r.entry.username}</span>}
        </span>
      </Tooltip>
      <div className="inline-flex items-center justify-end gap-1.5">
        {r.status === "idle" && <span className="text-text-soft-400">{t("proxyBulkImporter.notTested")}</span>}
        {r.status === "testing" && <span className="text-text-soft-400">{t("proxyBulkImporter.testingRow")}</span>}
        {r.status === "ok" && (
          <>
            {r.tcp_ms != null && (
              <span className="text-mono text-text-sub-600 tabular-nums" data-preview-latency>{r.tcp_ms} ms</span>
            )}
            <Tooltip content={t("proxyBulkImporter.tcpTime", { ms: String(r.tcp_ms) })}><Badge color="success" size="small">{t("proxyBulkImporter.active")}</Badge></Tooltip>
            {(r.entry.kind === "socks5" || r.entry.kind === "hy2") && r.udp_ms != null && (
              <Tooltip content={t("proxyBulkImporter.udpRelayWorks", { ms: r.udp_ms })}><Badge color="primary" size="small">UDP</Badge></Tooltip>
            )}
            {r.country && (
              <>
                <CountryFlag cc={r.country} />
                <span className="text-text-sub-600">{r.country}</span>
              </>
            )}
          </>
        )}
        {r.status === "fail" && (
          <Tooltip content={r.error}><Badge color="error" size="small">{t("proxyBulkImporter.failed")}</Badge></Tooltip>
        )}
      </div>
      <IconButton variant="neutral" mode="stroke" size="3xsmall" onClick={() => onTest(i)} disabled={disabled || r.status === "testing"} icon={<RefreshIcon className="size-3.5" />} label={t("proxyBulkImporter.testRow")} />
    </div>
  );
});
