import { expect, test } from "@playwright/test";
import { openApp } from "./support/app";

test("Storage explains copied secrets and DPAPI credential re-entry", async ({ page }) => {
  await openApp(page, { section: "settings" });
  await page.getByRole("tab", { name: "Storage", exact: true }).click();
  await expect(page.getByText(/Local API signing keys and proxy passwords may appear in plaintext/)).toBeVisible();
  await expect(page.getByText(/credentials protected by DPAPI may need to be entered again/)).toBeVisible();
});
