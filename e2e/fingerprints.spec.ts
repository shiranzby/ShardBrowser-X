import { expect, test, type Page } from "@playwright/test";
import type { StoredProfile } from "../src/dev/mock/fixtures";
import { openApp, waitForIdle } from "./support/app";
import { openSearch } from "./support/search";

const card = (page: Page, label: string) => page.locator("[data-fingerprint-id]", { hasText: label });
const cards = (page: Page) => page.locator("[data-fingerprint-id]");
/** The grid item round a card (F27): the element that takes focus and is aria-current. */
const item = (page: Page, label: string) => page.locator("main [role='listitem']").filter({ has: card(page, label) });
const bar = (page: Page) => page.getByRole("group", { name: "Filter fingerprints" });
/** Device and GPU vendor are in the Filters menu beside the OS (F22): the field, then the value (its count follows). */
async function pick(page: Page, field: string, value: string) {
  await bar(page).getByRole("button", { name: /^Filters/ }).click();
  await page.getByRole("option", { name: new RegExp(`^${field}`) }).click();
  await page.getByRole("option", { name: new RegExp(`^${value}`) }).click();
}

test("the OS filter keeps one OS; the header count follows", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await expect(page.locator("main header [data-count]")).toHaveText("12");
  await bar(page).getByRole("radio", { name: "Windows", exact: true }).click();
  await expect(cards(page)).toHaveCount(5);
  await expect(page.locator("main header [data-count]")).toHaveText("5");
});

test("handset fingerprints are filed under Android", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await expect(page.locator("main h2", { hasText: "Linux armv8l" })).toHaveCount(0);
  await expect(page.locator("main h2", { hasText: "Android" })).toBeVisible();
  await bar(page).getByRole("radio", { name: "Android", exact: true }).click();
  await expect(cards(page)).toHaveCount(2);
});

test("device type and GPU vendor combine with the OS and the text filter", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await pick(page, "Device", "Phone");
  await expect(cards(page)).toHaveCount(2);
  await pick(page, "Device", "Desktop");
  await pick(page, "GPU vendor", "NVIDIA");
  await expect(cards(page)).toHaveCount(3);
  await (await openSearch(page)).fill("Fedora");
  await expect(cards(page)).toHaveCount(1);
  await expect(card(page, "Fedora 40, NVIDIA GTX 1660")).toBeVisible();
});

test("a filter that hides every fingerprint says so and can be cleared", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await bar(page).getByRole("radio", { name: "macOS", exact: true }).click();
  await pick(page, "GPU vendor", "NVIDIA");
  await expect(cards(page)).toHaveCount(0);
  await expect(page.locator("main")).toContainText("No fingerprints match");
  // The empty state's Clear filters takes off the OS too (the chips' own Clear, the menu's filters only).
  await page.locator("main [data-empty-state]").getByRole("button", { name: "Clear filters" }).click();
  await expect(cards(page)).toHaveCount(12);
});

const peek = (page: Page) => page.locator("aside[data-peek='fingerprint']");
const mockCalls = (page: Page, cmd: string) => page.evaluate((c) => (window as unknown as { __shardxMock: { calls: Record<string, number> } }).__shardxMock.calls[c] ?? 0, cmd);
const profileCount = (page: Page) => page.evaluate(() => (window as unknown as { __shardxMock: { state: { order: string[] } } }).__shardxMock.state.order.length);

test("the card in Peek keeps its own surface and shows one ring, focused or not (owner)", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  const open = card(page, "Windows 11, Intel Arc A770");
  const other = card(page, "macOS 14, Apple M1");
  await open.click();
  await expect(open).toHaveAttribute("data-selected", "");
  await page.mouse.move(1, 1);
  const look = (l: ReturnType<typeof card>) => l.evaluate((el) => {
    const s = getComputedStyle(el);
    // A clear outline (the card's own, while its grid item's focus ring shows) is no ring.
    const clear = /^(transparent|rgba\(0, 0, 0, 0\))$/.test(s.outlineColor);
    return { bg: s.backgroundColor, border: s.borderTopColor, outline: clear ? "none" : `${s.outlineStyle} ${s.outlineWidth}` };
  });
  const [a, b] = [await look(open), await look(other)];
  expect(a.bg).toBe(b.bg);
  expect(a.border).toBe(b.border);
  expect(a.outline).toBe("solid 2px");
  expect(b.outline).not.toContain("solid");
  // The same card from the keyboard (F27: its grid item takes focus), still
  // in Peek: one outline, the focus ring, never two.
  const openItem = item(page, "Windows 11, Intel Arc A770");
  await openItem.focus();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowLeft");
  await expect(openItem).toBeFocused();
  const rings = async () => [await look(open), await look(openItem)].filter((l) => l.outline === "solid 2px").length;
  expect(await rings()).toBe(1);
  // Back on it after Peek closes: the one outline still.
  await page.keyboard.press("Escape");
  await expect(openItem).toBeFocused();
  expect(await rings()).toBe(1);
});

test("a card opens the fingerprint in Peek with its details and this machine's verdict", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await card(page, "Windows 11, Intel Arc A770").click();
  await expect(peek(page)).toHaveAttribute("aria-label", "Peek: Windows 11, Intel Arc A770");
  await expect(item(page, "Windows 11, Intel Arc A770")).toHaveAttribute("aria-current", "true");
  await expect(peek(page).locator("[data-peek-section='details']")).toContainText("Intel(R) Arc(TM) A770 Graphics");
  await expect(peek(page).locator("[data-peek-section='compat']")).toContainText("WEBGL_compressed_texture_s3tc_srgb");
  await page.keyboard.press("Escape");
  await expect(peek(page)).toHaveCount(0);
  await expect(item(page, "Windows 11, Intel Arc A770")).toBeFocused();
});

test("a card opens from the keyboard", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await item(page, "macOS 14, Apple M1").focus();
  await page.keyboard.press("Enter");
  await expect(peek(page)).toHaveAttribute("aria-label", "Peek: macOS 14, Apple M1");
  await expect(peek(page).locator("[data-peek-section='compat']")).toContainText("This computer can run it");
});

test("Peek copies the fingerprint payload without its library metadata", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  const target = card(page, "macOS 14, Apple M1");
  await target.click();
  await peek(page).locator("[data-peek-header]").getByRole("button", { name: "More actions" }).click();
  await page.getByRole("menuitem", { name: "Copy fingerprint JSON" }).click();
  await expect(page.locator("[data-toast]")).toContainText("Copied fingerprint JSON");
  const result = await page.evaluate(() => {
    const mock = window as unknown as {
      __shardxMockClipboard: string;
      __shardxMock: { state: { fingerprints: { label: string; payload: unknown }[] } };
    };
    return {
      copied: JSON.parse(mock.__shardxMockClipboard),
      expected: mock.__shardxMock.state.fingerprints.find((entry) => entry.label === "macOS 14, Apple M1")!.payload,
    };
  });
  expect(result.copied).toEqual(result.expected);
});

test("fingerprint tags save, appear on the card, and filter the library", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  const target = card(page, "macOS 14, Apple M1");
  await target.click();
  const panel = peek(page);
  await panel.getByRole("textbox", { name: "Tags, separated by commas" }).fill("warm-up, needs 2FA");
  await panel.getByRole("button", { name: "Save tags" }).click();
  await expect(page.locator("[data-toast]")).toContainText("Fingerprint tags saved");
  await expect(target).toContainText("warm-up");
  await expect(target).toContainText("needs 2FA");

  await page.keyboard.press("Escape");
  await bar(page).getByRole("button", { name: /^Filters/ }).click();
  await page.getByRole("option", { name: /^Tag/ }).click();
  await page.getByRole("option", { name: /^warm-up/ }).click();
  await expect(cards(page)).toHaveCount(1);
  await expect(card(page, "macOS 14, Apple M1")).toBeVisible();
  const stored = await page.evaluate(() => {
    const state = (window as unknown as { __shardxMock: { state: { fingerprints: { label: string; tags?: string[] }[] } } }).__shardxMock.state;
    return state.fingerprints.find((entry) => entry.label === "macOS 14, Apple M1")?.tags ?? [];
  });
  expect(stored).toEqual(["warm-up", "needs 2FA"]);
});

test("fingerprint import previews batches and skips duplicates", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await page.getByRole("button", { name: "More" }).click();
  await page.getByRole("menuitem", { name: "Paste JSON" }).click();
  const dialog = page.getByRole("dialog", { name: "Import fingerprint from JSON", exact: true });
  const payload = {
    name: "Imported batch",
    navigator: { platform: "Win32", user_agent: "Mozilla/5.0" },
    screen: { width: 1920, height: 1080, avail_width: 1920, avail_height: 1040, device_pixel_ratio: 1 },
    webgl: { vendor: "Google Inc.", renderer: "ANGLE (Batch GPU)" },
    client_hints: { brand_version: "120", platform_version: "10.0.0" },
  };
  const existing = await page.evaluate(() => {
    const state = (window as unknown as { __shardxMock: { state: { fingerprints: { payload: unknown }[] } } }).__shardxMock.state;
    return state.fingerprints[0].payload;
  });
  await dialog.getByRole("textbox", { name: "Paste the full JSON" }).fill(JSON.stringify([existing, payload, payload, { navigator: "bad" }]));
  const preview = dialog.getByTestId("fingerprint-import-preview");
  await expect(preview).toContainText("Ready 1");
  await expect(preview).toContainText("Duplicate 2");
  await expect(preview).toContainText("Invalid 1");
  await dialog.getByRole("button", { name: "Import" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(page.locator("[data-toast]")).toContainText("Imported “Imported batch”");
  await expect(card(page, "Imported batch")).toBeVisible();
  const importedCopies = await page.evaluate(() => {
    const state = (window as unknown as {
      __shardxMock: { state: { fingerprints: { label: string }[] } };
    }).__shardxMock.state;
    return state.fingerprints.filter((entry) => entry.label === "Imported batch").length;
  });
  expect(importedCopies).toBe(1);
});

test("fingerprint import marks malformed known fields invalid", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await page.getByRole("button", { name: "More" }).click();
  await page.getByRole("menuitem", { name: "Paste JSON" }).click();
  const dialog = page.getByRole("dialog", { name: "Import fingerprint from JSON", exact: true });
  await dialog.getByRole("textbox", { name: "Paste the full JSON" }).fill(JSON.stringify({
    name: "Malformed",
    navigator: "Win32",
    screen: { width: 1920 },
    webgl: {},
    client_hints: {},
  }));
  const preview = dialog.getByTestId("fingerprint-import-preview");
  await expect(preview).toContainText("Invalid 1");
});

test("an imported fingerprint can be edited in place without changing its library id", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await page.getByRole("button", { name: "More" }).click();
  await page.getByRole("menuitem", { name: "Paste JSON" }).click();
  const dialog = page.getByRole("dialog", { name: "Import fingerprint from JSON", exact: true });
  const payload = {
    name: "Editable fingerprint",
    navigator: { platform: "Win32", user_agent: "Mozilla/5.0 Chrome/152.0.0.0" },
    screen: { width: 1920, height: 1080, avail_width: 1920, avail_height: 1040, device_pixel_ratio: 1 },
    webgl: { vendor: "Google Inc.", renderer: "ANGLE (Editable GPU)" },
    client_hints: { brand_version: "152", platform_version: "10.0.0" },
  };
  await dialog.getByRole("textbox", { name: "Paste the full JSON" }).fill(JSON.stringify(payload));
  await dialog.getByRole("button", { name: "Import" }).click();
  await expect(card(page, "Editable fingerprint")).toBeVisible();
  const id = await card(page, "Editable fingerprint").getAttribute("data-fingerprint-id");
  await card(page, "Editable fingerprint").click();
  const panel = peek(page);
  await panel.getByRole("button", { name: "Edit fingerprint JSON" }).click();
  const editor = panel.getByRole("textbox", { name: "Edit fingerprint JSON" });
  await editor.fill(JSON.stringify({ ...payload, name: "Edited fingerprint" }, null, 2));
  await panel.getByRole("button", { name: "Save JSON" }).click();
  await expect(page.locator("[data-toast]").filter({ hasText: "Fingerprint JSON saved" })).toBeVisible();
  const updated = card(page, "Edited fingerprint");
  await expect(updated).toBeVisible();
  await expect(updated).toHaveAttribute("data-fingerprint-id", id!);
  const stored = await page.evaluate(() => {
    const state = (window as unknown as { __shardxMock: { state: { fingerprints: { id: string; label: string; payload: { name: string } }[] } } }).__shardxMock.state;
    return state.fingerprints.find((entry) => entry.label === "Edited fingerprint");
  });
  expect(stored?.payload.name).toBe("Edited fingerprint");
  await updated.click();
  const rollbackPanel = peek(page);
  await rollbackPanel.getByRole("button", { name: "Edit fingerprint JSON" }).click();
  await rollbackPanel.getByRole("button", { name: "Restore previous version" }).click();
  await expect(page.locator("[data-toast]").filter({ hasText: "Previous fingerprint version restored" })).toBeVisible();
  await expect(card(page, "Editable fingerprint")).toBeVisible();
  await expect(card(page, "Edited fingerprint")).toHaveCount(0);
});

test("apply edited and rolled back fingerprint values to one linked profile", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  const name = "Shared fingerprint";
  const identity = { platform: "Win32", user_agent: "Mozilla/5.0 Chrome/152.0.0.0", hardware_concurrency: 8 };
  const language = { language: "en-GB", languages: ["en-GB", "en"], accept_language: "en-GB,en;q=0.8" };
  const payload = {
    name,
    navigator: { ...identity, ...language },
    icu_locale: "en-GB",
    client_hints: { brand_version: "152", platform_version: "10.0.0" },
    screen: { width: 1920, height: 1080, avail_width: 1920, avail_height: 1040, device_pixel_ratio: 1 },
    timezone: "Europe/London",
    webgl: { vendor: "Google Inc.", renderer: "ANGLE (Shared GPU)" },
  };
  await page.getByRole("button", { name: "More" }).click();
  await page.getByRole("menuitem", { name: "Paste JSON" }).click();
  const importer = page.getByRole("dialog", { name: "Import fingerprint from JSON", exact: true });
  await importer.getByRole("textbox", { name: "Paste the full JSON" }).fill(JSON.stringify(payload));
  await importer.getByRole("button", { name: "Import", exact: true }).click();
  const imported = card(page, name);
  await expect(imported).toBeVisible();
  await page.evaluate(({ id, payload, language }) => {
    const { state } = (window as any).__shardxMock;
    const first = state.profiles.c31d92f0;
    const second = state.profiles.c31d92f1;
    Object.assign(first._meta, { gpu_preset_id: id, screen_custom: true });
    second._meta.gpu_preset_id = id;
    Object.assign(first.navigator, language, { hardware_concurrency: 16 });
    first.icu_locale = payload.icu_locale;
    first.timezone = payload.timezone;
    first.screen = { width: 1366, height: 768, avail_width: 1366, avail_height: 720 };
    first.window = { outer_width: 1120, outer_height: 680 };
    first.startup_url = "https://example.com/";
    first.noise.canvas = { enabled: false, seed: 731 };
    delete first.webgl;
    delete first.webgpu;
  }, { id: await imported.getAttribute("data-fingerprint-id"), payload, language });
  const readProfiles = () => page.evaluate(() => {
    const { profiles } = (window as any).__shardxMock.state;
    return { first: profiles.c31d92f0, second: profiles.c31d92f1 };
  });
  const original = await readProfiles();

  await imported.click();
  const panel = peek(page);
  await panel.getByRole("button", { name: "Edit fingerprint JSON" }).click();
  await panel.getByRole("textbox", { name: "Edit fingerprint JSON" }).fill(JSON.stringify({
    ...payload,
    navigator: { ...identity, hardware_concurrency: 12, language: "fr-FR" },
    icu_locale: undefined,
    noise: { canvas: { enabled: true, seed: 999 } },
    timezone: "Asia/Tokyo",
  }));
  await panel.getByRole("button", { name: "Save JSON" }).click();
  await expect(page.locator("[data-toast]").filter({ hasText: "Fingerprint JSON saved" })).toBeVisible();
  expect(await readProfiles()).toEqual(original);

  const applyChanges = async (from: string, to: string, selectCanvas: boolean) => {
    await panel.getByRole("button", { name: "Apply to a profile" }).click();
    const dialog = page.getByRole("dialog", { name: "Apply fingerprint changes" });
    await dialog.getByRole("combobox", { name: "Profile" }).click();
    await page.getByRole("option", { name: "FB Ads acc-01", exact: true }).click();
    const field = dialog.getByRole("checkbox", { name: "Time zone" });
    await expect(field).not.toBeChecked();
    await expect(dialog.getByRole("checkbox", { name: "GPU" })).toHaveCount(0);
    await expect(dialog.getByRole("checkbox", { name: "Screen" })).toHaveCount(0);
    const compare = dialog.locator("details").filter({ hasText: from });
    await compare.getByText("Compare values", { exact: true }).click();
    await expect(compare).toContainText(to);
    await field.check();
    await dialog.getByRole("checkbox", { name: "Language", exact: true }).check();
    const canvas = dialog.getByRole("checkbox", { name: "Canvas", exact: true });
    if (selectCanvas) await canvas.check();
    else await expect(canvas).toHaveCount(0);
    await dialog.getByRole("button", { name: "Apply selected changes" }).click();
    await expect(dialog).toHaveCount(0);
  };
  await applyChanges("Europe/London", "Asia/Tokyo", true);
  const canvasNoise = { ...original.first.noise, canvas: { enabled: true, seed: 731 } };
  expect(await readProfiles()).toEqual({
    first: {
      ...original.first,
      timezone: "Asia/Tokyo",
      navigator: {
        ...original.first.navigator,
        language: "fr-FR",
        languages: ["fr-FR", "fr", "en-US", "en"],
        accept_language: "fr-FR,fr;q=0.9,en-US;q=0.8,en;q=0.7",
      },
      icu_locale: "fr-FR",
      noise: canvasNoise,
      _meta: { ...original.first._meta, rev: original.first._meta.rev + 1 },
    },
    second: original.second,
  });

  await panel.getByRole("button", { name: "Edit fingerprint JSON" }).click();
  await panel.getByRole("button", { name: "Restore previous version" }).click();
  await expect(page.locator("[data-toast]").filter({ hasText: "Previous fingerprint version restored" })).toBeVisible();
  await applyChanges("Asia/Tokyo", "Europe/London", false);
  expect(await readProfiles()).toEqual({
    first: { ...original.first, noise: canvasNoise, _meta: { ...original.first._meta, rev: original.first._meta.rev + 2 } },
    second: original.second,
  });
});

test("applying selected fingerprint fields preserves a folder move made during preview", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  const id = "c31d92f0";
  const invoke = (cmd: string, args: Record<string, unknown>) => page.evaluate(
    ({ cmd, args }) => (window as unknown as {
      __TAURI_INTERNALS__: { invoke: (cmd: string, args: Record<string, unknown>) => Promise<unknown> };
    }).__TAURI_INTERNALS__.invoke(cmd, args),
    { cmd, args },
  );
  const readProfile = async () => await invoke("profile_get", { id }) as StoredProfile;
  const before = await readProfile();
  await invoke("profile_save", { payload: { ...before, navigator: { ...before.navigator, hardware_concurrency: 16 } } });
  const previewed = await readProfile();
  const saves = await mockCalls(page, "profile_save");

  await card(page, "Windows 11, NVIDIA RTX 3060").click();
  await peek(page).getByRole("button", { name: "Apply to a profile" }).click();
  const dialog = page.getByRole("dialog", { name: "Apply fingerprint changes", exact: true });
  await dialog.getByRole("combobox", { name: "Profile" }).click();
  await page.getByRole("option", { name: "FB Ads acc-01", exact: true }).click();
  await dialog.getByRole("checkbox", { name: "CPU cores", exact: true }).check();
  await expect(dialog.getByRole("checkbox", { name: "Language", exact: true })).not.toBeChecked();

  // Simulate another entry point moving the profile after its preview loaded.
  const folder = "Shops";
  await invoke("profile_set_folder", { id, folder });
  expect((await readProfile())._meta).toMatchObject({ folder, rev: previewed._meta.rev });
  await dialog.getByRole("button", { name: "Apply selected changes" }).click();
  await expect(dialog).toHaveCount(0);
  expect(await mockCalls(page, "profile_apply_fingerprint")).toBe(1);
  expect(await mockCalls(page, "profile_save")).toBe(saves);
  expect(await readProfile()).toEqual({
    ...previewed,
    _meta: { ...previewed._meta, folder, rev: previewed._meta.rev + 1 },
    navigator: { ...previewed.navigator, hardware_concurrency: 12 },
  });
});

test("New profile from a fingerprint opens the create form with that fingerprint chosen; nothing is made until Create profile", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  const before = await profileCount(page);
  const saves = await mockCalls(page, "profile_save");
  await card(page, "Windows 11, NVIDIA RTX 3060").click();
  await peek(page).getByRole("button", { name: "New profile with this fingerprint" }).click();
  // The Profiles page with the create form over it; the library's Peek is gone.
  const form = page.getByRole("dialog", { name: "New profile", exact: true });
  await expect(form.getByRole("button", { name: "Create profile" })).toBeVisible();
  await expect(page.locator("main header")).toContainText("All profiles");
  await expect(peek(page)).toHaveCount(0);
  // The fingerprint is the one chosen, not a random one.
  await form.getByRole("tab", { name: "Fingerprint", exact: true }).click();
  await expect(form.getByRole("combobox", { name: "Fingerprint", exact: true })).toContainText("Windows 11, NVIDIA RTX 3060");
  // Nothing exists yet.
  await page.waitForTimeout(400);
  expect(await profileCount(page)).toBe(before);
  expect(await mockCalls(page, "profile_save")).toBe(saves);
  expect(await mockCalls(page, "profile_create_from_template")).toBe(0);
  // Create profile makes it, on that fingerprint, and Peek shows it.
  await form.getByRole("button", { name: "Create profile" }).click();
  await expect(form).toHaveCount(0);
  await waitForIdle(page);
  expect(await profileCount(page)).toBe(before + 1);
  const created = await page.evaluate(() => {
    const s = (window as unknown as { __shardxMock: { state: { order: string[]; profiles: Record<string, { name: string; _meta: { id: string; gpu_preset_id: string } }> } } }).__shardxMock.state;
    const p = s.profiles[s.order[s.order.length - 1]];
    return { ...p._meta, name: p.name };
  });
  expect(created.gpu_preset_id).toBe("win11-rtx3060");
  const profilePeek = page.locator("aside[data-peek]:not([data-peek='fingerprint'])");
  await expect(profilePeek).toHaveAttribute("aria-label", `Peek: ${created.name}`);
  await expect(page.locator(`[role='row'][data-profile-id='${created.id}']`)).toBeVisible();
});

test("Cancel on the form opened from a fingerprint makes nothing", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  const before = await profileCount(page);
  const saves = await mockCalls(page, "profile_save");
  await card(page, "macOS 14, Apple M1").click();
  await peek(page).getByRole("button", { name: "New profile with this fingerprint" }).click();
  const form = page.getByRole("dialog", { name: "New profile", exact: true });
  await form.getByRole("button", { name: "Cancel" }).click();
  await expect(form).toHaveCount(0);
  await page.waitForTimeout(400);
  expect(await profileCount(page)).toBe(before);
  expect(await mockCalls(page, "profile_save")).toBe(saves);
});

test("New profile from a fingerprint this machine can't back asks first; Pick another opens nothing", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  const before = await profileCount(page);
  await card(page, "Windows 11, Intel Arc A770").click();
  await peek(page).getByRole("button", { name: "New profile with this fingerprint" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Pick another" }).click();
  await page.waitForTimeout(600);
  expect(await profileCount(page)).toBe(before);
  await expect(page.getByRole("dialog", { name: "New profile", exact: true })).toHaveCount(0);
  await expect(peek(page)).toBeVisible();
});

test("Use it anyway on that question opens the create form with that fingerprint chosen", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  const before = await profileCount(page);
  await card(page, "Windows 11, Intel Arc A770").click();
  await peek(page).getByRole("button", { name: "New profile with this fingerprint" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Use it anyway" }).click();
  const form = page.getByRole("dialog", { name: "New profile", exact: true });
  await expect(form.getByRole("button", { name: "Create profile" })).toBeVisible();
  await form.getByRole("tab", { name: "Fingerprint", exact: true }).click();
  await expect(form.getByRole("combobox", { name: "Fingerprint", exact: true })).toContainText("Windows 11, Intel Arc A770");
  expect(await profileCount(page)).toBe(before);
});

test("removing an imported fingerprint closes its Peek, behind an Undo toast", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await page.evaluate(() => {
    const m = (window as unknown as { __shardxMock: { state: { fingerprints: { id: string; label: string; builtin: boolean }[] }; save: () => void } }).__shardxMock;
    m.state.fingerprints.push({ ...m.state.fingerprints[0], id: "imported-1", label: "Imported macOS", builtin: false });
    m.save();
  });
  await page.reload();
  await card(page, "Imported macOS").click();
  // F1: Remove is in the header's … menu; it asks nothing since F38 (ruling 18).
  await peek(page).locator("[data-peek-header]").getByRole("button", { name: "More actions" }).click();
  await page.getByRole("menuitem", { name: "Remove fingerprint" }).click();
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await expect(page.locator("[data-toast]").filter({ has: page.getByRole("button", { name: "Undo" }) })).toContainText("Removed “Imported macOS” from the library");
  await expect(peek(page)).toHaveCount(0);
  await expect(card(page, "Imported macOS")).toHaveCount(0);
  // The keyboard goes to the next card, not to the page (Pair 18 review, M12).
  await expect(page.locator("main [role='listitem']:focus")).toHaveCount(1);
});

test("a built-in fingerprint can't be removed", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await card(page, "macOS 14, Apple M1").click();
  // F1: the … menu lists Remove, disabled, and says why.
  await peek(page).locator("[data-peek-header]").getByRole("button", { name: "More actions" }).click();
  const remove = page.getByRole("menuitem", { name: "Remove fingerprint" });
  await expect(remove).toHaveAttribute("aria-disabled", "true");
  await expect(remove).toContainText("Built-in");
});

test("Delete removes an imported fingerprint behind Undo; on a built-in one it only says why (F28)", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await page.evaluate(() => {
    const m = (window as unknown as { __shardxMock: { state: { fingerprints: { id: string; label: string; builtin: boolean }[] }; save: () => void } }).__shardxMock;
    m.state.fingerprints.push({ ...m.state.fingerprints[0], id: "imported-1", label: "Imported macOS", builtin: false });
    m.save();
  });
  await page.reload();
  await item(page, "macOS 14, Apple M1").focus();
  await page.keyboard.press("Backspace");
  await expect(page.locator("[data-toast]").filter({ hasText: "Built-in fingerprints can’t be removed" })).toBeVisible();
  await expect(card(page, "macOS 14, Apple M1")).toHaveCount(1);
  await item(page, "Imported macOS").focus();
  await page.keyboard.press("Delete");
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await expect(page.locator("[data-toast]").filter({ has: page.getByRole("button", { name: "Undo" }) })).toContainText("Removed “Imported macOS” from the library");
  await expect(card(page, "Imported macOS")).toHaveCount(0);
});

test("a double click on New profile from this opens the form once and makes nothing", async ({ page }) => {
  // The Profiles page doesn't ask for this machine's GPU check; the
  // Fingerprints page does, and here it is slow: the clicks land while it runs.
  await openApp(page, { section: "profiles" });
  await page.evaluate(() => {
    (window as unknown as { __shardxMockSlow: Record<string, number> }).__shardxMockSlow = { gpu_caps_compat: 3000 };
  });
  await page.locator("aside").getByText("Fingerprints", { exact: true }).click();
  const before = await profileCount(page);
  const saves = await mockCalls(page, "profile_save");
  await card(page, "Windows 11, NVIDIA RTX 3060").click();
  await peek(page).getByRole("button", { name: "New profile with this fingerprint" }).dblclick();
  const form = page.getByRole("dialog", { name: "New profile", exact: true });
  await expect(form).toHaveCount(1, { timeout: 8000 });
  await expect(page.locator("main header")).toContainText("All profiles");
  await page.waitForTimeout(800);
  await expect(form).toHaveCount(1);
  expect(await profileCount(page)).toBe(before);
  expect(await mockCalls(page, "profile_save")).toBe(saves);
});

test("Peek shows the screen's pixel ratio as the fingerprint stores it", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await card(page, "macOS 14, Apple M1").click();
  await expect(peek(page).locator("[data-peek-section='details']")).toContainText("at 2x");
});

test("an imported fingerprint whose platform is Win32 is filed under Windows", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  await page.evaluate(() => {
    const m = (window as unknown as { __shardxMock: { state: { fingerprints: { id: string; label: string; platform: string; builtin: boolean }[] }; save: () => void } }).__shardxMock;
    const win = m.state.fingerprints.find((f) => f.id === "win11-rtx4070")!;
    m.state.fingerprints.push({ ...win, id: "imported-win32", label: "Imported Win32", platform: "Win32", builtin: false });
    m.save();
  });
  await page.reload();
  await expect(page.locator("main h2", { hasText: "Win32" })).toHaveCount(0);
  await bar(page).getByRole("radio", { name: "Windows", exact: true }).click();
  await expect(card(page, "Imported Win32")).toBeVisible();
  await card(page, "Imported Win32").click();
  await expect(peek(page).locator("[data-peek-section='details']")).toContainText("Windows");
});

test("a card holds no control of its own: one Tab stop, and Enter opens Peek", async ({ page }) => {
  await openApp(page, { section: "fingerprints" });
  const arc = card(page, "Windows 11, Intel Arc A770");
  await expect(arc).toContainText("GPU mismatch");
  await expect(arc.locator("button, a, [tabindex]")).toHaveCount(0);
});

