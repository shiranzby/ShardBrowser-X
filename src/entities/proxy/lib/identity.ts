import type { ProxyEntry } from "../model/types";
import { sameHy2Options } from "./hysteria2";

type Identity = Pick<ProxyEntry, "kind" | "host" | "port" | "username" | "password" | "provider_options">;

/// The same proxy, as the backend decides it on import (`same_proxy` in
/// proxy.rs): one kind, host, port, user and password (plus Hysteria 2 options).
export const sameProxy = (a: Identity, b: Identity): boolean =>
  a.kind === b.kind
  && a.host === b.host
  && a.port === b.port
  && a.username === b.username
  && a.password === b.password
  && (a.kind !== "hy2" || sameHy2Options(a.provider_options, b.provider_options));
