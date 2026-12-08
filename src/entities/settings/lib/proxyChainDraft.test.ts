import test from "node:test";
import assert from "node:assert/strict";
import { reconcileSavedProxyChain, scrubProxyChainSecrets } from "./proxyChainDraft.ts";
import { defaultProxyChain, type ProxyChainSettings } from "../model/types.ts";

test("scrubProxyChainSecrets removes both proxy password and hy2_obfs_password", () => {
  const dirty: ProxyChainSettings = {
    ...defaultProxyChain(),
    enabled: true,
    mode: "hy2",
    host: "hy2.example",
    port: 8443,
    password: "p1",
    password_saved: false,
    hy2_obfs: "salamander",
    hy2_obfs_password: "o1",
    hy2_obfs_password_saved: false,
  };
  const clean = scrubProxyChainSecrets(dirty);
  assert.equal("password" in clean, false);
  assert.equal("hy2_obfs_password" in clean, false);
  assert.equal(dirty.hy2_obfs_password, "o1");
  assert.equal(scrubProxyChainSecrets(undefined), undefined);
});

test("reconcileSavedProxyChain syncs hy2_obfs_password_saved and keeps concurrent draft edits", () => {
  const base = {
    ...defaultProxyChain(),
    enabled: true,
    mode: "hy2" as const,
    host: "hy2.example",
    port: 8443,
    hy2_obfs: "salamander",
  };

  // 1. Saving a new hy2_obfs_password sets hy2_obfs_password_saved=true and scrubs write intent.
  const first = reconcileSavedProxyChain(
    { ...base, password: "p1", hy2_obfs_password: "o1" },
    { ...base, password: "p1", hy2_obfs_password: "o1" },
  );
  assert.equal(first.confirmed.password_saved, true);
  assert.equal(first.confirmed.hy2_obfs_password_saved, true);
  assert.equal("hy2_obfs_password" in first.confirmed, false);
  assert.equal("hy2_obfs_password" in first.desired!, false);
  assert.equal(first.desired?.hy2_obfs_password_saved, true);

  // 2. Concurrent typing during an in-flight save preserves the newer replacement draft.
  const concurrent = reconcileSavedProxyChain(
    { ...base, hy2_obfs_password: "o1", hy2_obfs_password_saved: false },
    { ...base, hy2_obfs_password: "o2-typed-later", hy2_obfs_password_saved: false },
  );
  assert.equal(concurrent.confirmed.hy2_obfs_password_saved, true);
  assert.equal("hy2_obfs_password" in concurrent.confirmed, false);
  assert.equal(concurrent.desired?.hy2_obfs_password, "o2-typed-later");

  // 3. Clearing via null sets hy2_obfs_password_saved=false and scrubs the null clear marker.
  const cleared = reconcileSavedProxyChain(
    { ...base, hy2_obfs_password: null, hy2_obfs_password_saved: true },
    { ...base, hy2_obfs_password: null, hy2_obfs_password_saved: true },
  );
  assert.equal(cleared.confirmed.hy2_obfs_password_saved, false);
  assert.equal("hy2_obfs_password" in cleared.confirmed, false);
  assert.equal("hy2_obfs_password" in cleared.desired!, false);
});
