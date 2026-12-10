import test from "node:test";
import assert from "node:assert/strict";
import {
  applyBatchFingerprint,
  BATCH_CREATE_MAX,
  BATCH_CREATE_MIN,
  buildBatchProfileNames,
  changedFormFields,
  parseBatchCount,
  pickBatchFingerprint,
} from "./batchCreate.ts";

test("parseBatchCount enforces integer range 1..50 cleanly", () => {
  assert.equal(parseBatchCount("1"), BATCH_CREATE_MIN);
  assert.equal(parseBatchCount(" 12 "), 12);
  assert.equal(parseBatchCount("50"), BATCH_CREATE_MAX);
  assert.equal(parseBatchCount("0"), null);
  assert.equal(parseBatchCount("-3"), null);
  assert.equal(parseBatchCount("51"), null);
  assert.equal(parseBatchCount("2.5"), null);
  assert.equal(parseBatchCount("abc"), null);
  assert.equal(parseBatchCount(""), null);
});

test("buildBatchProfileNames handles single, unnumbered, numbered, and colliding names", () => {
  assert.deepEqual(buildBatchProfileNames("  Shop EU  ", 1, new Set(["Shop EU"])), ["Shop EU"]);
  assert.deepEqual(buildBatchProfileNames("Shop EU", 3, new Set()), ["Shop EU 1", "Shop EU 2", "Shop EU 3"]);
  assert.deepEqual(buildBatchProfileNames("Profile 1", 3, new Set()), ["Profile 1", "Profile 2", "Profile 3"]);
  assert.deepEqual(
    buildBatchProfileNames("Shop EU", 3, new Set(["Shop EU 1", "Shop EU 3"])),
    ["Shop EU 2", "Shop EU 4", "Shop EU 5"],
  );
  assert.deepEqual(buildBatchProfileNames("Shop EU 8", 2, new Set(["Shop EU 8"])), ["Shop EU 9", "Shop EU 10"]);
  assert.deepEqual(buildBatchProfileNames("   ", 3, new Set()), []);
});

test("pickBatchFingerprint distributes round-robin cleanly from seedOffset", () => {
  const pool = [{ id: "fp-a" }, { id: "fp-b" }, { id: "fp-c" }];
  assert.equal(pickBatchFingerprint([], 0, 0), undefined);
  assert.equal(pickBatchFingerprint(pool, 0, 1)?.id, "fp-b");
  assert.equal(pickBatchFingerprint(pool, 1, 1)?.id, "fp-c");
  assert.equal(pickBatchFingerprint(pool, 2, 1)?.id, "fp-a");
});

test("changedFormFields returns only user-modified non-ignored keys", () => {
  const saved = { id: "", name: "Profile 1", gpu_preset_id: "fp-1", webrtc: "auto", timezone: "auto", tags: [1] };
  const draft = { id: "", name: "Batch", gpu_preset_id: "fp-1", webrtc: "disabled", timezone: "auto", tags: [1, 2] };
  const edits = changedFormFields(draft, saved, new Set(["id", "name", "gpu_preset_id"]));
  assert.deepEqual(edits, { webrtc: "disabled", tags: [1, 2] });
});

test("applyBatchFingerprint preserves template/profile_defaults settings while rotating fingerprint identity", () => {
  const saved = {
    id: "",
    rev: 0,
    cookies_file: "",
    name: "Profile 1",
    gpu_preset_id: "fp-1",
    user_agent: "UA-1",
    hardware_concurrency: 8,
    device_memory: 16,
    platform_version: "10.0.0",
    webrtc: "disabled",
    ui_language: "system",
    noise_fonts: "auto",
    blocked_ports: [3389],
    keep_focus: true,
    maximized: true,
    real_gpu: true,
  };
  const draft = { ...saved, name: "Shop EU", hardware_concurrency: 4 };
  const next = applyBatchFingerprint(
    draft,
    saved,
    {
      gpu_preset_id: "fp-2",
      user_agent: "UA-2",
      hardware_concurrency: 12,
      device_memory: 32,
      platform_version: "11.0.0",
    },
    "Shop EU 2",
  );

  assert.equal(next.name, "Shop EU 2");
  assert.equal(next.gpu_preset_id, "fp-2");
  assert.equal(next.user_agent, "UA-2");
  assert.equal(next.device_memory, 32);
  assert.equal(next.platform_version, "11.0.0");
  // Explicit user edit wins over next fingerprint overlay:
  assert.equal(next.hardware_concurrency, 4);
  // Template / profile_defaults fields stay intact:
  assert.equal(next.webrtc, "disabled");
  assert.equal(next.ui_language, "system");
  assert.equal(next.noise_fonts, "auto");
  assert.deepEqual(next.blocked_ports, [3389]);
  assert.equal(next.keep_focus, true);
  assert.equal(next.maximized, true);
  assert.equal(next.real_gpu, true);
});
