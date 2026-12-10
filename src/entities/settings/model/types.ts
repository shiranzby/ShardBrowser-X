import type { ProxyChainRoute } from "../../../shared/model/proxyChain";

export type Settings = {
  /** Copied into new profiles; changing these never edits existing profiles. */
  profile_defaults?: ProfileDefaults;
  browser_path: string | null;
  theme: string;
  geo_checker?: string | null;
  /** #157: an own geo service (http/https), asked before the built-in ones. */
  geo_custom_url?: string | null;
  /** #157: host[:port] a proxy test connects to (example.com:443 when empty). */
  probe_host?: string | null;
  /** #157: host[:port] of the STUN server for the UDP test (Google's when empty). */
  stun_server?: string | null;
  /** #162: the shortcut for the in-browser "Change IP" ("Ctrl+Shift+U"); none, the button alone. */
  change_ip_hotkey?: string | null;
  screen_resolution_mode?: string | null;
  api_enabled?: boolean;
  api_port?: number;
  /** Shard Helper: offer to fill forms a generated identity fits. */
  helper_enabled?: boolean;
  /** Which field kinds it reacts to. Empty means all of them. */
  helper_triggers?: string[];
  /** Profile's camera is ShardBrowser's rather than the machine's. */
  camera_enabled?: boolean;
  /** The profile's name in the address bar and the window title. */
  show_profile_name?: boolean;
  /** A password can be set on a profile (#127); off by default. Protected ones stay so when it goes off. */
  profile_passwords?: boolean;
  /** Hide to the tray on close instead of quitting. */
  minimize_to_tray?: boolean;
  /** Combine opened browser profile windows into one Windows taskbar icon group. */
  merge_taskbar_icons?: boolean;
  /** Appended to every launch, one per line. Applied last, so a repeat wins. */
  extra_args?: string;
  /** Ask the Web Store about linked extensions every 5 h (off when absent). */
  ext_update_check?: boolean;
  /** #154: the saved proxy the launcher reaches the Web Store through; none, it does not. */
  store_proxy?: string | null;
  /** First hop used to connect a profile's existing proxy. Missing means off. */
  proxy_chain?: ProxyChainSettings;
};

export type ProfileDefaults = {
  startup_url: string;
  language: string;
  ui_language: "system" | "profile";
  timezone: string;
  webrtc: "auto" | "tcp_only" | "block";
  noise_canvas: "real" | "auto";
  noise_webgl: "real" | "auto";
  noise_audio: "real" | "auto";
  noise_client_rects: "real" | "auto";
  noise_sensors: "real" | "auto";
  noise_fonts: "real" | "auto";
};

export const defaultProfileDefaults = (): ProfileDefaults => ({
  startup_url: "https://www.browserscan.net/zh/", language: "zh-CN", ui_language: "profile",
  timezone: "auto", webrtc: "auto", noise_canvas: "real", noise_webgl: "real",
  noise_audio: "real", noise_client_rects: "real", noise_sensors: "real", noise_fonts: "real",
});

export type ProxyChainSettings = {
  /** An unreadable saved chain must be explicitly repaired before use. */
  invalid?: boolean;
  enabled: boolean;
  mode: "direct" | "system" | "selected" | "http" | "https" | "socks5" | "hy2";
  selected_proxy_id?: string | null;
  host: string;
  port: number;
  username: string;
  /** A saved credential exists; its plaintext is never returned by settings_get. */
  password_saved: boolean;
  /** Write intent: absent keeps it, a nonempty value replaces it, null clears it. */
  password?: string | null;
  hy2_sni?: string;
  hy2_insecure?: boolean;
  hy2_obfs?: string;
  hy2_obfs_password_saved?: boolean;
  hy2_obfs_password?: string | null;
  hy2_pin_sha256?: string;
};

export const defaultProxyChain = (): ProxyChainSettings => ({
  enabled: false, mode: "direct", host: "", port: 0, username: "", password_saved: false,
  hy2_sni: "", hy2_insecure: false, hy2_obfs: "", hy2_obfs_password_saved: false, hy2_pin_sha256: "",
});

export type ProxyChainTestKind = "local" | "system" | "windows" | "profile";
export type ProxyChainStage = {
  state: "not_tested" | "ok" | "failed";
  latency_ms?: number | null;
  error_code?: string | null;
  error_message?: string | null;
  /** Safe fields from a typed proxy reply, never a raw response or credential. */
  error_details?: {
    protocol: "http" | "socks5" | "hy2";
    phase: "authentication" | "connect";
    response_code: number;
    target?: string;
  } | null;
};

export type ProxyChainTestResult = {
  kind: ProxyChainTestKind;
  /** This test verified the prepared route; missing in older results. */
  route_ready?: boolean | null;
  route?: ProxyChainRoute | null;
  first_hop_error_code?: string | null;
  proxy_kind?: "http" | "https" | "socks5" | "hy2" | null;
  proxy_address?: string | null;
  source?: string | null;
  resolved_for?: string | null;
  profile_proxy_address?: string | null;
  profile_name?: string | null;
  local_network?: ProxyChainStage | null;
  system_proxy: ProxyChainStage;
  profile_proxy: ProxyChainStage;
  exit_ip?: string | null;
  /** Live lookup on this test's route, never a cached or first-hop substitute. */
  exit_geo?: {
    ip: string;
    country: string;
    country_code: string;
    region: string;
    city: string;
    isp: string;
    timezone: string;
    latitude: number;
    longitude: number;
    provider: string;
  } | null;
  exit_error?: string | null;
  exit_error_code?: string | null;
  /** Fixed provider names and failure categories; no response bodies or URLs. */
  exit_error_details?: {
    provider: string;
    phase?: string;
    http_status?: number;
  }[] | null;
  total_ms?: number | null;
  tested_at: string;
};

export type ProxyChainDetection = {
  state: "ok" | "manual_required" | "failed";
  kind?: "http" | "socks5" | null;
  host?: string | null;
  port?: number | null;
  source: string;
  has_bypass?: boolean;
  resolved_for?: string | null;
  error_code?: string | null;
  error_message?: string | null;
};

/** Where profiles, user-data, extensions and the trash live. */
export type DataRootInfo = {
  path: string;
  /** False while the data still sits in the config dir. */
  custom: boolean;
  migrating: boolean;
  portable: boolean;
};

export type RecoveryCopy = {
  team: string;
  profile_id: string;
  attempt: string;
  path: string;
  bytes: number;
};

export type SnapshotEntry = {
  root: "config" | "data" | string;
  path: string;
  bytes: number;
  sha256: string;
};

export type CredentialRecovery = {
  /** Stable status for encrypted credentials after a user/computer change. */
  status?: "reentry_required_after_user_change" | string;
  /** Why the encrypted values cannot be copied between Windows identities. */
  reason?: "windows_dpapi" | string;
  /** The user action required after a user/computer change. */
  action?: "reenter_credentials" | string;
};

export type SnapshotManifest = {
  format: number;
  product: string;
  created_at: number;
  config_root: string;
  data_root: string;
  /** DPAPI credentials remain usable only for the creating Windows user. */
  credential_scope?: "same_windows_user_only" | string;
  /** Portable data is a verified directory copy with atomic publication. */
  portable_boundary?: "directory_copy_with_reentry" | string;
  /** Structured DPAPI recovery state. */
  credential_recovery?: CredentialRecovery;
  entries: SnapshotEntry[];
  warnings: string[];
};

export type SnapshotResult = {
  path: string;
  files: number;
  bytes: number;
  manifest: SnapshotManifest;
};

export type SnapshotInspection = {
  path: string;
  files: number;
  verified: number;
  missing: number;
  changed: number;
  bytes: number;
  warnings: string[];
  credential_recovery?: CredentialRecovery;
};

/** Progress of a data-root move, as `data-migration` events carry it. */
export type MigrationProgress = {
  phase: "scan" | "copy" | "verify" | "cleanup" | "done";
  done: number;
  total: number;
  percent: number;
  current: string;
};

export type MigrationResult = {
  files: number;
  cleanup_errors: string[];
};

/** The kinds the engine publishes. `label` is a translation key, not text —
 *  the settings page renders it through t(). */
export const HELPER_KINDS: { value: string; label: string }[] = [
  { value: "first_name",  label: "helperKinds.firstName" },
  { value: "last_name",   label: "helperKinds.lastName" },
  { value: "full_name",   label: "helperKinds.fullName" },
  { value: "email",       label: "helperKinds.email" },
  { value: "username",    label: "helperKinds.username" },
  { value: "phone",       label: "helperKinds.phone" },
  { value: "country",     label: "helperKinds.country" },
  { value: "city",        label: "helperKinds.city" },
  { value: "postal_code", label: "helperKinds.postalCode" },
  { value: "street",      label: "helperKinds.street" },
  { value: "birth_date",  label: "helperKinds.birthDate" },
  { value: "birth_day",   label: "helperKinds.birthDay" },
  { value: "birth_month", label: "helperKinds.birthMonth" },
  { value: "birth_year",  label: "helperKinds.birthYear" },
  { value: "gender",      label: "helperKinds.gender" },
];

export type ApiInfo = {
  enabled: boolean;
  port: number;
  base_url: string;
  token: string;
};
