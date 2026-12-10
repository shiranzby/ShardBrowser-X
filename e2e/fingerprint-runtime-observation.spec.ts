import { expect, test, type Page } from "@playwright/test";
import type { FingerprintEntry } from "../src/entities/fingerprint/model/types";
import { NOW, openApp } from "./support/app";

const invoke = (page: Page, command: string, args: Record<string, unknown> = {}) =>
  page.evaluate(([command, args]) =>
    (window as unknown as {
      __TAURI_INTERNALS__: { invoke: (name: string, payload: Record<string, unknown>) => Promise<unknown> };
    }).__TAURI_INTERNALS__.invoke(command, args),
  [command, args] as const);

async function openPeek(page: Page, runtimeObserved?: FingerprintEntry["runtime_observed"]) {
  await page.evaluate((legacyObservation) => {
    const mock = (window as unknown as {
      __shardxMock: {
        state: {
          fingerprints: Array<Record<string, unknown>>;
          profiles: Record<string, { _meta: { gpu_preset_id: string } }>;
        };
        save: () => void;
      };
    }).__shardxMock;
    if (mock.state.fingerprints.some((entry) => entry.id === "runtime-observation-imported")) return;
    const source = mock.state.fingerprints.find((entry) => entry.label === "Windows 11, NVIDIA RTX 4070");
    if (!source) throw new Error("runtime observation fixture fingerprint is missing");
    mock.state.fingerprints.push({
      ...source,
      id: "runtime-observation-imported",
      label: "Imported runtime observation",
      builtin: false,
      runtime_observed: legacyObservation,
    });
    const profile = mock.state.profiles["a78a0eea"];
    if (!profile) throw new Error("runtime observation fixture profile is missing");
    profile._meta.gpu_preset_id = "runtime-observation-imported";
    mock.save();
  }, runtimeObserved);
  await page.reload();
  const card = page.locator("[data-fingerprint-id]", { hasText: "Imported runtime observation" }).first();
  await card.click();
  await expect(page.locator("aside[data-peek='fingerprint']")).toBeVisible();
  return card.getAttribute("data-fingerprint-id");
}

async function openBuiltinPeek(page: Page) {
  const card = page.locator("[data-fingerprint-id]", { hasText: "macOS 14, Apple M1" }).first();
  await card.click();
  await expect(page.locator("aside[data-peek='fingerprint']")).toBeVisible();
}

test("runtime observation keeps the dialog usable when no automation session is running", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await openPeek(page);

  await page.getByRole("button", { name: "Observe current runtime" }).click();
  const dialog = page.getByRole("dialog", { name: "Observe fingerprint runtime", exact: true });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText("Choose a running profile attached through automation.", { exact: false })).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Observe current runtime", exact: true })).toBeDisabled();
});

test("built-in fingerprints explain why runtime observation is unavailable", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await openBuiltinPeek(page);

  const fieldChecks = page.locator("[data-peek-section='field-checks']");
  await expect(fieldChecks.getByRole("button", { name: "Observe current runtime", exact: true })).toHaveCount(0);
  await expect(fieldChecks).toContainText("Built-in fingerprints cannot store runtime observations.");
});

test("runtime observation records source metadata and shows the page values", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await invoke(page, "automation_launch", { profileId: "a78a0eea", restart: true });
  const fingerprintId = await openPeek(page, {
    timezone: { timezone: "UTC" },
    webrtc: {
      candidate_probe: "timeout",
      ice_gathering_state: "gathering",
      candidate_count: 1,
      candidate_types: ["relay"],
    },
  });
  const observation = page.getByRole("region", { name: "Last page observation" });
  await expect(observation.getByText("UTC", { exact: true })).toBeVisible();
  await expect(observation.getByText("Sampled profile", { exact: true })).toHaveCount(0);
  await expect(observation.getByText("ICE gathering timed out", { exact: true })).toBeVisible();
  await expect(observation.getByText("ICE candidate count", { exact: true })).toHaveCount(0);
  await expect(observation.getByText("relay", { exact: true })).toHaveCount(0);

  await page.getByRole("button", { name: "Observe current runtime" }).click();
  const dialog = page.getByRole("dialog", { name: "Observe fingerprint runtime", exact: true });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("combobox", { name: "Running profile", exact: true })).toHaveValue("a78a0eea");
  await dialog.getByRole("button", { name: "Observe current runtime", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect(page.locator("[data-peek-section='field-checks']").getByText("Observed at runtime, not proof of hardware authenticity").first()).toBeVisible();
  await expect(observation.getByText("Amazon US seller", { exact: true })).toBeVisible();
  await expect(observation.getByText("a78a0eea", { exact: true })).toBeVisible();
  await expect(observation.getByText(/Sep 1, 12:00\s*PM/)).toBeVisible();
  await expect(observation.getByText("en-US, en", { exact: true })).toBeVisible();
  await expect(observation.getByText("Asia/Singapore", { exact: true })).toBeVisible();
  await expect(observation.getByText("1920 × 1080 px", { exact: true })).toBeVisible();
  await expect(observation.getByText("1920 × 1040 px", { exact: true })).toBeVisible();
  await expect(observation.getByText("Mock Vendor", { exact: true })).toBeVisible();
  await expect(observation.getByText("Mock Renderer", { exact: true })).toBeVisible();
  await expect(observation.getByText("Sampled", { exact: true })).toBeVisible();
  await expect(observation.getByText("host", { exact: true })).toBeVisible();
  await expect(observation.getByText("mock-canvas-fnv1a", { exact: true })).toBeVisible();
  await expect(observation.getByText("Arial, Segoe UI", { exact: true })).toBeVisible();
  await expect(observation.getByText("A passing font check can reflect a fallback font.")).toBeVisible();
  await expect(page.locator("[data-peek-section='field-checks']").getByText("Runtime data valid", { exact: true })).toHaveCount(7);

  const entries = await invoke(page, "fingerprint_list");
  const observed = (entries as FingerprintEntry[]).find((item) => item.id === fingerprintId);
  expect(observed?.field_sources).toMatchObject({ navigator: "runtime_observed", screen: "runtime_observed" });
  expect(observed?.field_status).toEqual({
    webgl: "observed",
    webrtc: "observed",
    canvas: "observed",
    fonts: "observed",
    navigator: "observed",
    timezone: "observed",
    screen: "observed",
  });
  expect(observed?.runtime_checks).toEqual({
    webgl: "valid",
    webrtc: "valid",
    canvas: "valid",
    fonts: "valid",
    navigator: "valid",
    timezone: "valid",
    screen: "valid",
  });
  expect(observed?.runtime_observation_source).toEqual({
    profile_id: "a78a0eea",
    profile_name: "Amazon US seller",
    observed_at: `@${NOW.getTime() / 1000}`,
  });
  expect(observed?.runtime_observed?.webrtc).toMatchObject({
    candidate_probe: "completed", ice_gathering_state: "complete", candidate_count: 1, candidate_types: ["host"],
  });
});

test("runtime observation refuses a fingerprint that is not bound to the running profile", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await invoke(page, "automation_launch", { profileId: "a78a0eea", restart: true });
  const error = await page.evaluate(async () => {
    try {
      await (window as unknown as {
        __TAURI_INTERNALS__: { invoke: (name: string, payload: Record<string, unknown>) => Promise<unknown> };
      }).__TAURI_INTERNALS__.invoke("fingerprint_observe_runtime", {
        profileId: "a78a0eea",
        fingerprintId: "mac-m1",
      });
      return "";
    } catch (cause) {
      return String(cause);
    }
  });
  expect(error).toContain("profile fingerprint binding does not match");
});

test("runtime observation keeps the dialog open and reports backend errors", async ({ page }) => {
  await page.addInitScript(() => {
    (window as unknown as { __shardxMockRuntimeObserveError: string }).__shardxMockRuntimeObserveError = "runtime probe failed";
  });
  await openApp(page, { section: "fingerprints" });
  await invoke(page, "automation_launch", { profileId: "a78a0eea", restart: true });
  await openPeek(page);

  await page.getByRole("button", { name: "Observe current runtime" }).click();
  const dialog = page.getByRole("dialog", { name: "Observe fingerprint runtime", exact: true });
  await dialog.getByRole("button", { name: "Observe current runtime", exact: true }).click();
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("alert")).toContainText("runtime probe failed");
});
