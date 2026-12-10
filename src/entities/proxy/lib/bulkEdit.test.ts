import test from "node:test";
import assert from "node:assert/strict";
import { partitionEditableProxies, reconcileBulkProxySave, withProxyChainPolicy, withProxyFolder } from "./bulkEdit.ts";
import type { ProxyEntry } from "../model/types.ts";

const makeProxy = (id: string, over: Partial<ProxyEntry> = {}): ProxyEntry => ({
  id,
  name: `Proxy ${id}`,
  kind: "socks5",
  host: `${id}.example`,
  port: 1080,
  username: "u",
  password: "p",
  country: "US",
  notes: "",
  folder: "",
  provider_options: {},
  ...over,
});

test("withProxyFolder updates folder and strips legacy provider_options.folder while keeping HY2 options", () => {
  const legacy = makeProxy("a", {
    kind: "hy2",
    folder: "Old",
    provider_options: { folder: "Old", hy2_sni: "sni.example", hy2_obfs: "salamander" },
  });
  const moved = withProxyFolder(legacy, "  Clients  ");
  assert.equal(moved.folder, "Clients");
  assert.equal("folder" in (moved.provider_options ?? {}), false);
  assert.deepEqual(moved.provider_options, { hy2_sni: "sni.example", hy2_obfs: "salamander" });

  const cleared = withProxyFolder(legacy, "");
  assert.equal(cleared.folder, "");
  assert.equal("folder" in (cleared.provider_options ?? {}), false);
  assert.equal(legacy.provider_options?.folder, "Old");
});

test("withProxyChainPolicy updates policy cleanly without mutating credentials or folder", () => {
  const original = makeProxy("a", { folder: "Clients", username: "acct", password: "secret", proxy_chain_policy: "inherit" });
  const updated = withProxyChainPolicy(original, "prefer_first_hop");
  assert.equal(updated.proxy_chain_policy, "prefer_first_hop");
  assert.equal(updated.folder, "Clients");
  assert.equal(updated.username, "acct");
  assert.equal(updated.password, "secret");
  assert.equal(original.proxy_chain_policy, "inherit");
});

test("partitionEditableProxies preserves order and separates permitted vs refused entries", () => {
  const proxies = [makeProxy("a"), makeProxy("b"), makeProxy("c")];
  const res = partitionEditableProxies(proxies, ["c", "missing", "a", "c"], (id) => (id === "c" ? "Missing permission" : null));
  assert.deepEqual(res.allowed.map((p) => p.id), ["a"]);
  assert.deepEqual(res.refused.map((r) => [r.entry.id, r.reason]), [["c", "Missing permission"]]);
});

test("reconcileBulkProxySave commits saved entries and rolls back failed ones", () => {
  const prevA = makeProxy("a", { folder: "Old" });
  const prevB = makeProxy("b", { folder: "Old" });
  const unrelated = makeProxy("c", { folder: "Other" });
  const optimistic = [makeProxy("a", { folder: "New" }), makeProxy("b", { folder: "New" }), unrelated];
  const savedA = makeProxy("a", { folder: "New", country: "JP" });

  const next = reconcileBulkProxySave(
    optimistic,
    new Map([["a", prevA], ["b", prevB]]),
    new Map([["a", savedA]]),
    new Set(["b"]),
  );
  assert.equal(next[0].country, "JP");
  assert.equal(next[0].folder, "New");
  assert.equal(next[1].folder, "Old");
  assert.equal(next[2], unrelated);
});
