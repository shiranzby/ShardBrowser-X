import type { ChainPolicy } from "../../../shared/model/proxyChain.ts";
import type { ProxyEntry } from "../model/types.ts";

/** Returns a shallow copy with `folder` set and legacy `provider_options.folder` stripped so clearing a folder never falls back to a stale slot. */
export function withProxyFolder(entry: ProxyEntry, folder: string): ProxyEntry {
  const nextFolder = folder.trim();
  let provider_options = entry.provider_options;
  if (provider_options && Object.prototype.hasOwnProperty.call(provider_options, "folder")) {
    const rest = { ...provider_options };
    delete rest.folder;
    provider_options = rest;
  }
  return {
    ...entry,
    folder: nextFolder,
    ...(provider_options !== entry.provider_options ? { provider_options } : {}),
  };
}

/** Returns a shallow copy with `proxy_chain_policy` updated while preserving credentials, options, and folder. */
export function withProxyChainPolicy(entry: ProxyEntry, policy: ChainPolicy): ProxyEntry {
  return { ...entry, proxy_chain_policy: policy };
}

/** Preserves requested ID order while separating allowed vs permission-refused proxies. */
export function partitionEditableProxies(
  proxies: readonly ProxyEntry[],
  ids: readonly string[],
  refusalOf: (id: string) => string | null,
): { allowed: ProxyEntry[]; refused: { entry: ProxyEntry; reason: string }[] } {
  const byId = new Map(proxies.map((p) => [p.id, p]));
  const allowed: ProxyEntry[] = [];
  const refused: { entry: ProxyEntry; reason: string }[] = [];
  const seen = new Set<string>();
  for (const id of ids) {
    if (seen.has(id)) continue;
    seen.add(id);
    const entry = byId.get(id);
    if (!entry) continue;
    const reason = refusalOf(id);
    if (reason !== null) refused.push({ entry, reason });
    else allowed.push(entry);
  }
  return { allowed, refused };
}

/** Applies persisted entries for succeeded IDs and rolls back failed IDs to their pre-edit snapshot without touching unrelated rows. */
export function reconcileBulkProxySave(
  current: readonly ProxyEntry[],
  prevById: ReadonlyMap<string, ProxyEntry>,
  savedById: ReadonlyMap<string, ProxyEntry>,
  failedIds: ReadonlySet<string>,
): ProxyEntry[] {
  return current.map((p) => {
    const saved = savedById.get(p.id);
    if (saved) return saved;
    if (failedIds.has(p.id)) return prevById.get(p.id) ?? p;
    return p;
  });
}
