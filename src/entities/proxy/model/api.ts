import { invoke } from "../../../shared/api/invoke";
import type { ProxyEntry, ProxyTestSnapshot } from "./types";

export const proxyList = () => invoke<ProxyEntry[]>("proxy_list");
export const proxySave = (entry: ProxyEntry) => invoke<ProxyEntry>("proxy_save", { entry });

/** A blank entry for the "new proxy" dialog. */
export const emptyProxy = (): ProxyEntry => ({
  id: "",
  name: "",
  kind: "socks5",
  host: "",
  port: 1080,
  username: "",
  password: "",
  provider_id: "manual",
  credential_ref: "",
  provider_options: {},
  capabilities: {},
  folder: "",
  country: "",
  notes: "",
});
export type ProxyTestRouteOverride = {
  route: TnbExtractRequest["route"];
  first_hop_proxy_id?: string;
};

export const proxyDelete = (id: string) => invoke("proxy_delete", { id });
export const proxyFullTest = (entry: ProxyEntry, routeOverride?: ProxyTestRouteOverride) =>
  invoke<ProxyTestSnapshot>("proxy_full_test", routeOverride ? { entry, routeOverride } : { entry });
export const proxyLastTest = (id: string) => invoke<ProxyTestSnapshot | null>("proxy_last_test", { id });
export const proxyHistory = (id: string) => invoke<ProxyTestSnapshot[]>("proxy_history", { id });
export const proxyBulkParse = (text: string, kind: ProxyEntry["kind"]) => invoke<ProxyEntry[]>("proxy_bulk_parse", { text, kind });
export const proxyBulkSave = (entries: any[]) => invoke<number>("proxy_bulk_save", { entries });
export const proxyBulkImport = (text: string, kind: string) => invoke<number>("proxy_bulk_import", { text, kind });

export type ProxyFolder = { name: string; parent: string };
export type ProxyFolderState = { folders: ProxyFolder[] };
export const proxyFoldersList = () => invoke<ProxyFolderState>("proxy_folder_list");
export const proxyFolderAdd = (name: string, parent = "") => invoke<ProxyFolderState>("proxy_folder_add", { name, parent });
export const proxyFolderRename = (oldName: string, newName: string) =>
  invoke<ProxyFolderState>("proxy_folder_rename", { old: oldName, new: newName });
export const proxyFolderDelete = (name: string) => invoke<ProxyFolderState>("proxy_folder_delete", { name });
export const proxyFolderSetParent = (name: string, parent: string) =>
  invoke<ProxyFolderState>("proxy_folder_set_parent", { name, parent });

export type TnbExtractRequest = {
  server: string; plan_name: string; provider_name?: string; kind: ProxyEntry["kind"]; count: number;
  geo: string; ttl: number; pre: boolean; route: "direct" | "system" | "first_hop";
  first_hop_proxy_id?: string;
  pool?: string; isp?: string; asn?: string; ip?: string; sid?: string; use_api_credentials?: boolean; use_proxy_credentials?: boolean;
};
export type TnbExtractResult = { entries: ProxyEntry[]; route: TnbExtractRequest["route"]; server: string; requested_count: number };
export const tnbProxyExtract = (request: TnbExtractRequest) => invoke<TnbExtractResult>("tnbproxy_extract", { request });

export type TnbLocation = { code: string; label: string };
export type TnbLocationsRequest = {
  server: string; route: TnbExtractRequest["route"]; level: "country" | "state" | "city";
  first_hop_proxy_id?: string;
  country?: string; state?: string;
};
export type TnbLocationsResult = { items: TnbLocation[]; supported: boolean; source: string };
export const tnbProxyLocations = (request: TnbLocationsRequest) => invoke<TnbLocationsResult>("tnbproxy_locations", { request });

export type CustomProviderSummary = { id: string; name: string };
type ProviderCredentialKey = "password" | "tnb_api_password" | "tnb_proxy_password" | "custom_api_password" | "custom_proxy_password" | "relay_extract_url" | "custom_extract_url";
export type ProviderDefaults = {
  custom_providers: CustomProviderSummary[];
  unavailable_credentials?: ProviderCredentialKey[];
  name: string;
  folder: string;
  country: string;
  state: string;
  city: string;
  use_system_proxy: boolean;
  extract_route?: TnbExtractRequest["route"];
  extract_first_hop_proxy_id?: string;
  connection_method?: "account" | "api";
  session_type: "sticky" | "rotating" | "per_request";
  session_minutes: number;
  generation_count: number;
  early_rotation?: boolean;
  relay: string;
  relay_kind: ProxyEntry["kind"];
  relay_extract_url_saved?: boolean;
  username: string;
  username_template: string;
  password_saved: boolean;
  tnb_server: string;
  tnb_relay: string;
  tnb_plan: string;
  tnb_kind: ProxyEntry["kind"];
  tnb_api_username: string;
  tnb_api_password_saved: boolean;
  tnb_proxy_username: string;
  tnb_proxy_password_saved: boolean;
  custom_name: string;
  custom_server: string;
  custom_extract_url_saved?: boolean;
  custom_plan: string;
  custom_kind: ProxyEntry["kind"];
  custom_website: string;
  custom_whitelist: string;
  custom_api_username: string;
  custom_api_password_saved: boolean;
  custom_proxy_username: string;
  custom_proxy_password_saved: boolean;
};
export type ProviderUpdate = Omit<ProviderDefaults, "custom_providers" | "unavailable_credentials" | "relay_kind" | "relay_extract_url_saved" | "custom_extract_url_saved" | "password_saved" | "tnb_api_password_saved" | "tnb_proxy_password_saved" | "custom_api_password_saved" | "custom_proxy_password_saved"> &
  Partial<Pick<ProviderDefaults, "relay_kind"> & Record<ProviderCredentialKey, string>>;
type ProviderDefaultsScope = { customProviderId?: string; create?: boolean; tnb?: boolean; legacyCustom?: boolean };
export const providerDefaultsGet = (scope: ProviderDefaultsScope = {}) => invoke<ProviderDefaults>("proxy_provider_defaults_get", scope);
export const providerDefaultsSave = (value: ProviderUpdate, scope: ProviderDefaultsScope = {}) => invoke<ProviderDefaults>("proxy_provider_defaults_save", { value, ...scope });
export const providerDeleteCustom = (customProviderId: string) => invoke<void>("proxy_provider_delete_custom", { customProviderId });
export type ProviderSessionType = "sticky" | "rotating" | "per_request";
export const providerGenerate = (
  country: string,
  state: string,
  city: string,
  custom = false,
  customProviderId?: string,
  sessionMinutes?: number,
  sessionType?: ProviderSessionType,
  kind?: ProviderDefaults["relay_kind"],
) =>
  invoke<ProxyEntry>("proxy_provider_generate", {
    request: {
      country,
      state,
      city,
      custom,
      custom_provider_id: customProviderId,
      session_minutes: sessionMinutes,
      session_type: sessionType,
      kind,
    },
  });
export const providerGenerateMany = (
  country: string,
  state: string,
  city: string,
  count: number,
  sessionMinutes?: number,
  custom = false,
  customProviderId?: string,
  sessionType?: ProviderSessionType,
  kind?: ProviderDefaults["relay_kind"],
) =>
  invoke<ProxyEntry[]>("proxy_provider_generate_many", {
    request: {
      country,
      state,
      city,
      count,
      session_minutes: sessionMinutes,
      custom,
      custom_provider_id: customProviderId,
      session_type: sessionType,
      kind,
    },
  });
export const providerExtractCustom = (
  customProviderId: string | undefined,
  count: number,
  kind?: ProxyEntry["kind"],
  route?: TnbExtractRequest["route"],
  firstHopProxyId?: string,
) =>
  invoke<ProxyEntry[]>("proxy_provider_extract_custom", {
    customProviderId,
    count,
    kind,
    ...(route === undefined ? {} : { route }),
    ...(firstHopProxyId ? { firstHopProxyId } : {}),
  });

export const providerGenerateTnb = (
  request: { country: string; state: string; city: string; count: number; session_type: ProviderSessionType; session_minutes: number; kind: ProxyEntry["kind"] },
  options: { gateway?: string; early_rotation: boolean },
) =>
  invoke<ProxyEntry[]>("proxy_provider_generate_many", { request, tnbAccount: options });

export const providerExtract1024 = (
  apiUrl: string,
  kind: ProxyEntry["kind"],
  route: TnbExtractRequest["route"],
  count?: number,
  firstHopProxyId?: string,
) =>
  invoke<ProxyEntry[]>("proxy_provider_extract_1024", {
    apiUrl,
    kind,
    route,
    ...(count === undefined ? {} : { count }),
    ...(firstHopProxyId ? { firstHopProxyId } : {}),
  });

/** #162: the proxies with a change-IP link; the link itself stays on this computer. */
export const proxyRotationIds = () => invoke<string[]>("proxy_rotation_ids");
export const proxyRotationGet = (id: string) => invoke<string | null>("proxy_rotation_get", { id });
export const proxyRotationSet = (id: string, url: string | null) => invoke<void>("proxy_rotation_set", { id, url });
export type ChangeIpResult = {
  before: string | null;
  after: { ip: string; country_code: string; city: string } | null;
  changed: boolean;
};
export const proxyChangeIp = (id: string) => invoke<ChangeIpResult>("proxy_change_ip", { id });
