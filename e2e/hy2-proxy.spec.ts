import { expect, test } from "@playwright/test";
import { openApp } from "./support/app";

test("supports Hysteria 2 import, edit, Peek details, manual first hop, and TCP/UDP incompatibility warning", async ({ page }) => {
  await openApp(page, { section: "proxies" });

  await page.getByRole("button", { name: "Add proxies", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Add proxies" });
  await expect(dialog).toBeVisible();

  await dialog.getByLabel("Paste one proxy per line").fill(
    "hy2://secret@sg.hy2.example:8443/?sni=cdn.hy2.example&insecure=1&obfs=salamander&obfs-password=sal123#SG%20HY2",
  );
  await dialog.getByRole("button", { name: "Preview", exact: true }).click();
  await expect(dialog).toContainText("HY2");
  await expect(dialog).toContainText("sg.hy2.example:8443");

  await dialog.getByRole("button", { name: "Add 1 proxy", exact: true }).click();
  await expect(dialog).toHaveCount(0);

  const row = page.locator("[role='row'][data-proxy-id]", { hasText: "SG HY2" }).first();
  await expect(row).toBeVisible();
  await expect(row.locator("[data-protocol='hy2']")).toHaveText("HY2");
  await row.locator("[data-cell='name']").click();

  const peek = page.locator("aside[data-peek='proxy']");
  await expect(peek).toBeVisible();
  await expect(peek).toContainText("cdn.hy2.example");
  await expect(peek).toContainText("Allowed (insecure)");
  await expect(peek).toContainText("salamander");

  await peek.locator("[data-peek-header]").getByRole("button", { name: "Edit", exact: true }).click();
  const editDialog = page.getByRole("dialog", { name: "Edit SG HY2", exact: true });
  await expect(editDialog.locator("[data-hy2-fields]")).toBeVisible();
  await editDialog.getByRole("textbox", { name: "SNI", exact: true }).fill("edge.hy2.example");
  await editDialog.getByRole("button", { name: "Save", exact: true }).click();
  await expect(peek).toContainText("edge.hy2.example");

  // Settings -> Proxy: manual Hysteria 2 first hop + HTTP->HY2 rejection check
  await page.locator("aside [data-nav='settings']").click();
  await page.getByRole("tablist", { name: "Settings sections" }).getByRole("tab", { name: "Proxy", exact: true }).click();

  const mode = page.getByRole("combobox", { name: "Configuration method", exact: true });
  await mode.click();
  await page.getByRole("option", { name: "Hysteria 2 proxy", exact: true }).click();
  await expect(page.locator("[data-manual-hy2-fields]")).toBeVisible();

  await mode.click();
  await page.getByRole("option", { name: "Manual HTTP", exact: true }).click();
  await page.getByRole("textbox", { name: "Host or IP" }).fill("http-hop.example");
  await page.getByRole("textbox", { name: "Port", exact: true }).fill("8080");

  await page.getByRole("combobox", { name: "Proxy-chain test", exact: true }).click();
  await page.getByRole("option", { name: /SG HY2/ }).click();
  await page.getByRole("button", { name: "Test proxy chain", exact: true }).click();
  await expect(page.locator("[data-chain-stage='system']")).toContainText("cannot tunnel through an HTTP or HTTPS first hop");
});
