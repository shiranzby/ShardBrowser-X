import { expect, test, type Page } from "@playwright/test";
import { openApp, row } from "./support/app";
import { joinTeam, MEMBER_INVITE } from "./support/team";

const bar = (page: Page) => page.getByRole("toolbar", { name: /selected/ });
const pick = (page: Page, name: string) => row(page, name).locator("[data-cell='checkbox'] input").check({ force: true });

test("New profile supports batch creation 1..50 with validation, sequential names, distinct fingerprints, defaults preservation, and hides Count on Edit", async ({ page }) => {
  await openApp(page);
  await page.evaluate(() => {
    const m = (window as unknown as {
      __shardxMock: {
        state: { settings: { profile_defaults?: Record<string, unknown> } };
        save: () => void;
      };
    }).__shardxMock;
    m.state.settings.profile_defaults = {
      webrtc: "disabled",
      noise_fonts: "auto",
      keep_focus: true,
      maximized: true,
    };
    m.save();
  });
  await page.getByRole("button", { name: "New profile", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "New profile" });
  await expect(dialog.getByRole("textbox", { name: "Name" })).toBeVisible();

  const countInput = dialog.getByRole("textbox", { name: "Count" });
  await expect(countInput).toHaveValue("1");

  // Out-of-bounds validation prevents submission and reports range error.
  await countInput.fill("0");
  await expect(dialog.getByRole("button", { name: "Create profile", exact: true })).toBeDisabled();
  await expect(dialog).toContainText("Enter a number from 1 to 50");

  await countInput.fill("51");
  await expect(dialog.getByRole("button", { name: "Create profile", exact: true })).toBeDisabled();
  await expect(dialog).toContainText("Enter a number from 1 to 50");

  // Valid batch creation creates sequential profiles and reports count.
  await dialog.getByRole("textbox", { name: "Name" }).fill("Shop EU");
  await countInput.fill("3");
  await expect(dialog.locator("[data-batch-preview]")).toHaveText("Creates 3 profiles: “Shop EU 1” to “Shop EU 3”");
  const submit = dialog.getByRole("button", { name: "Create 3 profiles", exact: true });
  await expect(submit).toBeEnabled();
  await submit.click();

  await expect(dialog).toHaveCount(0);
  await expect(page.locator("[data-toast]").filter({ hasText: "Created 3 profiles" })).toBeVisible();
  for (const name of ["Shop EU 1", "Shop EU 2", "Shop EU 3"]) {
    await expect(row(page, name)).toBeVisible();
  }

  const created = await page.evaluate(() => {
    const state = (window as unknown as {
      __shardxMock: {
        state: {
          profiles: Record<string, {
            name: string;
            webrtc?: string;
            noise?: { fonts?: { enabled: boolean } };
            window?: { keep_focus?: boolean; maximized?: boolean };
            _meta: { id: string; gpu_preset_id?: string };
          }>;
        };
      };
    }).__shardxMock.state;
    return Object.values(state.profiles)
      .filter((p) => p.name.startsWith("Shop EU "))
      .map((p) => ({
        id: p._meta.id,
        name: p.name,
        fp: p._meta.gpu_preset_id,
        webrtc: p.webrtc,
        noiseFonts: p.noise?.fonts?.enabled,
        keepFocus: p.window?.keep_focus,
        maximized: p.window?.maximized,
      }));
  });
  expect(created.map((c) => c.name).sort()).toEqual(["Shop EU 1", "Shop EU 2", "Shop EU 3"]);
  expect(new Set(created.map((c) => c.id)).size).toBe(3);
  expect(new Set(created.map((c) => c.fp).filter(Boolean)).size).toBeGreaterThanOrEqual(2);
  for (const item of created) {
    expect(item.webrtc, item.name).toBe("disabled");
    expect(item.noiseFonts, item.name).toBe(true);
    expect(item.keepFocus, item.name).toBe(true);
    expect(item.maximized, item.name).toBe(true);
  }

  // Edit mode never exposes Count.
  await row(page, "Shop EU 1").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Edit", exact: true }).click();
  const editDialog = page.getByRole("dialog", { name: "Edit Shop EU 1", exact: true });
  await expect(editDialog.getByRole("textbox", { name: "Name" })).toHaveValue("Shop EU 1");
  await expect(editDialog.getByRole("textbox", { name: "Count" })).toHaveCount(0);
});

test("multi-select Clone duplicates all unlocked selected profiles and preserves selection", async ({ page }) => {
  await openApp(page);
  await pick(page, "Etsy craft shop");
  await pick(page, "Sandbox");
  await expect(bar(page)).toContainText("2 selected");

  await bar(page).getByRole("button", { name: "More bulk actions" }).click();
  await page.getByRole("menuitem", { name: "Clone", exact: true }).click();

  await expect(page.locator("[data-toast]").filter({ hasText: "Cloned 2 profiles" })).toBeVisible();
  await expect(row(page, "Etsy craft shop (copy)")).toBeVisible();
  await expect(row(page, "Sandbox (copy)")).toBeVisible();
  await expect(bar(page)).toContainText("2 selected");
});

test("multi-select Clone skips protected profiles with refusal reason while cloning unlocked ones", async ({ page }) => {
  await page.addInitScript(() => {
    (window as unknown as { __shardxMockLocked: boolean }).__shardxMockLocked = true;
  });
  await openApp(page);
  await pick(page, "Bank vault");
  await pick(page, "Sandbox");
  await expect(bar(page)).toContainText("2 selected");

  await bar(page).getByRole("button", { name: "More bulk actions" }).click();
  await page.getByRole("menuitem", { name: "Clone", exact: true }).click();

  await expect(page.locator("[data-toast]").filter({ hasText: "Couldn’t clone “Bank vault”" })).toBeVisible();
  await expect(page.locator("[data-toast]").filter({ hasText: "Cloned “Sandbox”" })).toBeVisible();
  await expect(row(page, "Sandbox (copy)")).toBeVisible();
  await expect(row(page, "Bank vault (copy)")).toHaveCount(0);
  await expect(bar(page)).toContainText("2 selected");
});

test("batch create with new tags in a folder without Edit refuses all items cleanly with zero orphaned tags", async ({ page }) => {
  await openApp(page);
  await joinTeam(page, MEMBER_INVITE);
  await page.evaluate(() => {
    const m = (window as unknown as {
      __shardxMock: {
        teamGrants: (g: { scope: { kind: "team" | "folder" | "profile"; name?: string; id?: string }; action: string; allow: boolean }[]) => void;
      };
    }).__shardxMock;
    m.teamGrants([
      { scope: { kind: "folder", name: "Shops" }, action: "see", allow: true },
      { scope: { kind: "folder", name: "Shops" }, action: "create", allow: true },
      { scope: { kind: "team" }, action: "create", allow: true },
    ]);
  });

  await page.locator("aside [data-folder='Shops']").click();
  await page.getByRole("button", { name: "New profile", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "New profile" });
  await dialog.getByRole("textbox", { name: "Name" }).fill("Shop Tag");
  await dialog.getByRole("textbox", { name: "Count" }).fill("3");

  await dialog.getByRole("button", { name: /^Tags/ }).click();
  const tagPopover = page.getByRole("dialog", { name: "Tags" });
  await tagPopover.getByRole("combobox").fill("BatchTag");
  await tagPopover.getByRole("option", { name: /BatchTag/ }).click();
  await page.keyboard.press("Escape");
  await expect(tagPopover).toHaveCount(0);

  await dialog.getByRole("button", { name: "Create 3 profiles", exact: true }).click();
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("alert")).toContainText("Tags on a new team profile need “Edit” on it");

  const stateCheck = await page.evaluate(() => {
    const state = (window as unknown as {
      __shardxMock: {
        state: {
          profiles: Record<string, { name: string }>;
          tags?: { tags: Array<{ name: string }> };
        };
      };
    }).__shardxMock.state;
    return {
      createdProfiles: Object.values(state.profiles).filter((p) => p.name.startsWith("Shop Tag")).length,
      batchTags: (state.tags?.tags ?? []).filter((tag) => tag.name === "BatchTag").length,
    };
  });
  expect(stateCheck.createdProfiles).toBe(0);
  expect(stateCheck.batchTags).toBe(0);
});
