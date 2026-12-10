import test from "node:test";
import assert from "node:assert/strict";
import { partitionCloneableProfiles } from "./batchClone.ts";

test("partitionCloneableProfiles preserves order, deduplicates IDs, and separates refused profiles", () => {
  const rows = [
    { id: "a", locked: false },
    { id: "b", locked: true },
    { id: "c", locked: false },
  ];
  const { allowed, refused } = partitionCloneableProfiles(
    rows,
    ["c", "b", "c", "missing", "a"],
    (p) => (p.locked ? "Enter the password to clone it" : null),
  );
  assert.deepEqual(allowed.map((p) => p.id), ["c", "a"]);
  assert.deepEqual(refused.map((r) => ({ id: r.profile.id, reason: r.reason })), [
    { id: "b", reason: "Enter the password to clone it" },
  ]);
});
