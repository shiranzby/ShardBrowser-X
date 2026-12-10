import type { ProxyEntry } from "../model/types";

export const HY2_OPT = {
  sni: "hy2_sni",
  insecure: "hy2_insecure",
  obfs: "hy2_obfs",
  obfsPassword: "hy2_obfs_password",
  pinSha256: "hy2_pin_sha256",
} as const;

export type Hy2Options = {
  sni: string;
  insecure: boolean;
  obfs: "" | "salamander";
  obfsPassword: string;
  pinSha256: string;
};

export function readHy2Options(opts?: Record<string, string>): Hy2Options {
  const obfsRaw = (opts?.[HY2_OPT.obfs] ?? "").trim().toLowerCase();
  const insecureRaw = (opts?.[HY2_OPT.insecure] ?? "").trim().toLowerCase();
  return {
    sni: (opts?.[HY2_OPT.sni] ?? "").trim(),
    insecure: insecureRaw === "true" || insecureRaw === "1" || insecureRaw === "yes",
    obfs: obfsRaw === "salamander" ? "salamander" : "",
    obfsPassword: opts?.[HY2_OPT.obfsPassword] ?? "",
    pinSha256: normalizePinSha256(opts?.[HY2_OPT.pinSha256] ?? ""),
  };
}

export function writeHy2Options(
  opts: Record<string, string> | undefined,
  patch: Partial<Hy2Options>,
): Record<string, string> {
  const cur = readHy2Options(opts);
  const next: Hy2Options = { ...cur, ...patch };
  const out: Record<string, string> = { ...(opts ?? {}) };
  setOrDelete(out, HY2_OPT.sni, next.sni.trim());
  if (next.insecure) {
    out[HY2_OPT.insecure] = "true";
  } else {
    delete out[HY2_OPT.insecure];
  }
  const obfs = next.obfs === "salamander" ? "salamander" : "";
  setOrDelete(out, HY2_OPT.obfs, obfs);
  if (obfs === "salamander" && next.obfsPassword) {
    out[HY2_OPT.obfsPassword] = next.obfsPassword;
  } else {
    delete out[HY2_OPT.obfsPassword];
  }
  setOrDelete(out, HY2_OPT.pinSha256, normalizePinSha256(next.pinSha256));
  return out;
}

export function sameHy2Options(a?: Record<string, string>, b?: Record<string, string>): boolean {
  const ha = readHy2Options(a);
  const hb = readHy2Options(b);
  return (
    ha.sni === hb.sni &&
    ha.insecure === hb.insecure &&
    ha.obfs === hb.obfs &&
    ha.obfsPassword === hb.obfsPassword &&
    ha.pinSha256 === hb.pinSha256
  );
}

export function normalizePinSha256(raw: string): string {
  const cleaned = raw.trim().replace(/^sha-?256\//i, "").replace(/[:\-\s]/g, "").toLowerCase();
  return cleaned;
}

function setOrDelete(map: Record<string, string>, key: string, val: string) {
  if (val) map[key] = val;
  else delete map[key];
}

function decodePct(s: string): string {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

export function parseHy2Uri(raw: string): Omit<ProxyEntry, "id"> | null {
  const line = raw.trim();
  const hashIdx = line.indexOf("#");
  const main = (hashIdx >= 0 ? line.slice(0, hashIdx) : line).trim();
  const frag = hashIdx >= 0 ? decodePct(line.slice(hashIdx + 1).trim()) : "";
  const m = /^(?:hy2|hysteria2):\/\/(.*)$/i.exec(main);
  if (!m) return null;
  const rest = m[1];
  const qIdx = rest.indexOf("?");
  const authority = (qIdx >= 0 ? rest.slice(0, qIdx) : rest).replace(/\/+$/, "");
  const query = qIdx >= 0 ? rest.slice(qIdx + 1) : "";

  const atIdx = authority.lastIndexOf("@");
  let hp = authority;
  let username = "";
  let password = "";
  if (atIdx >= 0) {
    const auth = authority.slice(0, atIdx);
    hp = authority.slice(atIdx + 1);
    const colonIdx = auth.indexOf(":");
    if (colonIdx >= 0) {
      username = decodePct(auth.slice(0, colonIdx));
      password = decodePct(auth.slice(colonIdx + 1));
    } else {
      password = decodePct(auth);
    }
  }

  let host = "";
  let port: number | null = null;
  if (hp.startsWith("[")) {
    const close = hp.indexOf("]");
    if (close < 0) return null;
    host = hp.slice(1, close);
    const tail = hp.slice(close + 1);
    if (tail) {
      if (!tail.startsWith(":")) return null;
      const p = Number(tail.slice(1));
      if (!Number.isInteger(p) || p < 1 || p > 65535) return null;
      port = p;
    }
  } else {
    const colon = hp.lastIndexOf(":");
    if (colon > 0 && !hp.slice(0, colon).includes(":")) {
      host = hp.slice(0, colon);
      const p = Number(hp.slice(colon + 1));
      if (!Number.isInteger(p) || p < 1 || p > 65535) return null;
      port = p;
    } else {
      host = hp;
    }
  }
  if (!host) return null;

  const hy2Patch: Partial<Hy2Options> = {};
  let mportFirst: number | null = null;
  if (query) {
    const params = new URLSearchParams(query);
    for (const [rawKey, value] of params.entries()) {
      const k = rawKey.toLowerCase();
      if (k === "sni" || k === "peer") hy2Patch.sni = value.trim();
      else if (k === "insecure") hy2Patch.insecure = ["1", "true", "yes"].includes(value.trim().toLowerCase());
      else if (k === "obfs") hy2Patch.obfs = value.trim().toLowerCase() === "salamander" ? "salamander" : "";
      else if (k === "obfs-password" || k === "obfs_password") hy2Patch.obfsPassword = value;
      else if (k === "pinsha256") hy2Patch.pinSha256 = normalizePinSha256(value);
      else if (k === "mport" || k === "ports") {
        const first = Number(value.split(/[,\-]/)[0]?.trim());
        if (Number.isInteger(first) && first >= 1 && first <= 65535) mportFirst ??= first;
      }
    }
  }
  const finalPort = port ?? mportFirst ?? 443;
  const provider_options = writeHy2Options({}, hy2Patch);
  return {
    name: frag || `${host}:${finalPort}`,
    kind: "hy2",
    host,
    port: finalPort,
    username,
    password,
    country: "",
    notes: "",
    provider_options,
    capabilities: { udp: true },
  };
}
