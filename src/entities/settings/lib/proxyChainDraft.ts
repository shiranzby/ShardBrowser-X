import type { ProxyChainSettings } from "../model/types.ts";

/** Credential fields on proxy_chain are write intents, never confirmed values held in form state. */
export function scrubProxyChainSecrets<T extends ProxyChainSettings | undefined>(chain: T): T {
  if (!chain) return chain;
  const copy = { ...chain };
  delete copy.password;
  delete copy.hy2_obfs_password;
  return copy as T;
}

export function reconcileSavedProxyChain(
  sent: ProxyChainSettings,
  desired?: ProxyChainSettings,
): { confirmed: ProxyChainSettings; desired?: ProxyChainSettings } {
  const passwordSaved = sent.password === null
    ? false
    : typeof sent.password === "string" && sent.password.length > 0
      ? true
      : Boolean(sent.password_saved);
  const obfsPasswordSaved = sent.hy2_obfs_password === null
    ? false
    : typeof sent.hy2_obfs_password === "string" && sent.hy2_obfs_password.length > 0
      ? true
      : Boolean(sent.hy2_obfs_password_saved);

  const confirmed = scrubProxyChainSecrets({
    ...sent,
    password_saved: passwordSaved,
    hy2_obfs_password_saved: obfsPasswordSaved,
  });

  if (!desired) return { confirmed };

  const nextDesired: ProxyChainSettings = {
    ...desired,
    password_saved: passwordSaved,
    hy2_obfs_password_saved: obfsPasswordSaved,
  };
  if (nextDesired.password === sent.password) delete nextDesired.password;
  if (nextDesired.hy2_obfs_password === sent.hy2_obfs_password) delete nextDesired.hy2_obfs_password;

  return { confirmed, desired: nextDesired };
}
