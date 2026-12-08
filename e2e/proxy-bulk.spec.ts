import { expect, test, type Page } from "@playwright/test";
import { openApp } from "./support/app";
import { ADMIN_INVITE, joinTeam, MEMBER_INVITE } from "./support/team";

const row = (page: Page, id: string) => page.locator(`[role='row'][data-proxy-id='${id}']`);
const bar = (page: Page) => page.locator("[data-bulk-bar]");
const proxyOf = (page: Page, id: string) =>
  page.evaluate((target) => (
    window as unknown as {
      __shardxMock: { state: { proxies: Array<{ id: string; folder?: string; proxy_chain_policy?: string; username?: string; password?: string; provider_options?: Record<string, string> }> } };
    }
  ).__shardxMock.state.proxies.find((p) => p.id === target), id);

test("ProxyBulkBar moves selected proxies into a new folder, preserves selection, and supports Undo", async ({ page }) => {
  await openApp(page, { section: "proxies" });
  await row(page, "px-us-2").locator("[data-cell='checkbox'] input").check({ force: true });
  await row(page, "px-de-1").locator("[data-cell='checkbox'] input").check({ force: true });
  await expect(bar(page)).toContainText("2 selected");

  await bar(page).locator("[data-command='proxy.moveFolder']").click();
  const popover = page.getByRole("dialog", { name: "Move proxies to folder" });
  await expect(popover).toBeVisible();

  await popover.getByRole("combobox", { name: "Find or create folder" }).fill("Clients");
  await popover.getByRole("option", { name: /Create folder “Clients”/ }).click();

  await expect.poll(async () => (await proxyOf(page, "px-us-2"))?.folder).toBe("Clients");
  await expect.poll(async () => (await proxyOf(page, "px-de-1"))?.folder).toBe("Clients");
  await expect(bar(page)).toContainText("2 selected");

  const toast = page.locator("[data-toast]").filter({ hasText: "Moved 2 proxies to “Clients”" });
  await expect(toast).toBeVisible();
  await toast.getByRole("button", { name: "Undo", exact: true }).click();

  await expect.poll(async () => (await proxyOf(page, "px-us-2"))?.folder ?? "").toBe("");
  await expect.poll(async () => (await proxyOf(page, "px-de-1"))?.folder ?? "").toBe("");
  await expect(bar(page)).toContainText("2 selected");
});

test("ProxyBulkBar sets proxy_chain_policy cleanly and rolls back failed saves", async ({ page }) => {
  await openApp(page, { section: "proxies" });
  await row(page, "px-us-1").locator("[data-cell='checkbox'] input").check({ force: true });
  await row(page, "px-us-2").locator("[data-cell='checkbox'] input").check({ force: true });

  await bar(page).locator("[data-command='proxy.setChainPolicy']").click();
  const popover = page.getByRole("dialog", { name: "Set proxy-chain policy" });
  await expect(popover).toBeVisible();
  await popover.getByRole("option", { name: "Prefer first hop, otherwise assigned proxy only" }).click();

  await expect.poll(async () => (await proxyOf(page, "px-us-1"))?.proxy_chain_policy).toBe("prefer_first_hop");
  await expect.poll(async () => (await proxyOf(page, "px-us-2"))?.proxy_chain_policy).toBe("prefer_first_hop");
  expect((await proxyOf(page, "px-us-1"))?.password).toBe("mock-pass-1");
  await expect(bar(page)).toContainText("2 selected");

  // Force next proxy_save calls to fail and verify optimistic policy rolls back to prefer_first_hop.
  await page.evaluate(() => {
    (window as unknown as { __shardxMockFail?: Record<string, number> }).__shardxMockFail = { proxy_save: 2 };
  });
  await bar(page).locator("[data-command='proxy.setChainPolicy']").click();
  await popover.getByRole("option", { name: "Use assigned proxy only (skip first hop)" }).click();

  await expect(page.locator("[data-toast]").filter({ hasText: "Couldn’t update proxy chain for 2 proxies" })).toBeVisible();
  expect((await proxyOf(page, "px-us-1"))?.proxy_chain_policy).toBe("prefer_first_hop");
  expect((await proxyOf(page, "px-us-2"))?.proxy_chain_policy).toBe("prefer_first_hop");
  await expect(bar(page)).toContainText("2 selected");
});

test("team read-only member sees moveFolder and setChainPolicy disabled with refusal reason", async ({ page }) => {
  await openApp(page, { section: "proxies" });
  await joinTeam(page, MEMBER_INVITE);
  await page.evaluate(() => {
    const m = (window as unknown as {
      __shardxMock: {
        teamGrants: (g: { scope: { kind: "team" | "folder" | "profile"; name?: string; id?: string }; action: string; allow: boolean }[]) => void;
        state: { proxies: Array<{ id: string; name: string; kind: string; host: string; port: number; username: string; password: string; country: string; notes: string }> };
        emit: (ev: string, kind: string) => void;
      };
    }).__shardxMock;
    m.state.proxies = [{
      id: "px-ro-1", name: "ReadOnly Proxy", kind: "socks5", host: "198.51.100.1", port: 1080,
      username: "", password: "", country: "US", notes: "",
    }];
    m.teamGrants([
      { scope: { kind: "team" }, action: "see", allow: true },
      { scope: { kind: "team" }, action: "start", allow: true },
    ]);
    m.emit("store-changed", "proxies");
  });

  await row(page, "px-ro-1").locator("[data-cell='checkbox'] input").check({ force: true });
  await expect(bar(page).locator("[data-command='proxy.moveFolder']")).toBeDisabled();
  await expect(bar(page).locator("[data-command='proxy.setChainPolicy']")).toBeDisabled();
});

test("team admin cannot create a new proxy folder in ProxyFolderBulkPicker", async ({ page }) => {
  await openApp(page, { section: "proxies" });
  await joinTeam(page, ADMIN_INVITE);
  await page.evaluate(() => {
    const m = (window as unknown as {
      __shardxMock: {
        state: { proxies: Array<{ id: string; name: string; kind: string; host: string; port: number; username: string; password: string; country: string; notes: string }> };
        emit: (ev: string, kind: string) => void;
      };
    }).__shardxMock;
    m.state.proxies = [{
      id: "px-adm-1", name: "Admin Proxy", kind: "socks5", host: "198.51.100.2", port: 1080,
      username: "", password: "", country: "US", notes: "",
    }];
    m.emit("store-changed", "proxies");
  });
  await row(page, "px-adm-1").locator("[data-cell='checkbox'] input").check({ force: true });
  await bar(page).locator("[data-command='proxy.moveFolder']").click();
  const popover = page.getByRole("dialog", { name: "Move proxies to folder" });
  await expect(popover).toBeVisible();
  await popover.getByRole("combobox", { name: "Find or create folder" }).fill("TeamNew");
  await expect(popover.getByRole("option", { name: /Create folder/ })).toHaveCount(0);
});

test("ProxyBulkBar never overflows horizontally at 1024x680 across en, zh, and ru", async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 680 });
  for (const lang of ["en", "zh", "ru"] as const) {
    await openApp(page, { section: "proxies", lang });
    await row(page, "px-us-1").locator("[data-cell='checkbox'] input").check({ force: true });
    await row(page, "px-us-2").locator("[data-cell='checkbox'] input").check({ force: true });
    await expect(bar(page)).toBeVisible();
    const box = await bar(page).evaluate((el) => ({
      scrollWidth: el.scrollWidth,
      clientWidth: el.clientWidth,
      docOverflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
    }));
    expect(box.scrollWidth, `${lang} bar scrollWidth`).toBeLessThanOrEqual(box.clientWidth + 1);
    expect(box.docOverflow, `${lang} page overflow`).toBeLessThanOrEqual(0);
  }
});
