import { expect, test } from "@playwright/test";
import { openApp, reloadApp } from "./support/app";

const mock = (page: import("@playwright/test").Page) => page.evaluate(() => (window as any).__shardxMock);

test("navigation collection is configurable and commits only on save", async ({ page }) => {
  await openApp(page, { section: "settings" });
  await page.getByRole("tab", { name: "Appearance", exact: true }).click();
  await page.getByRole("switch", { name: "Simple navigation", exact: true }).check();
  const pages = page.locator("[data-setting='simple-navigation'] fieldset");
  await pages.getByRole("checkbox", { name: "Proxies", exact: true }).check();
  await pages.getByRole("checkbox", { name: "Bookmarks", exact: true }).uncheck();
  await expect(page.locator("[data-nav='proxies']")).toBeVisible();
  await page.locator("[data-save-bar]").getByRole("button", { name: "Don’t save", exact: true }).click();
  expect(await page.evaluate(() => localStorage.getItem("shardx.simpleNavigation.items"))).toBeNull();
  await page.getByRole("switch", { name: "Simple navigation", exact: true }).check();
  await pages.getByRole("checkbox", { name: "Proxies", exact: true }).check();
  await pages.getByRole("checkbox", { name: "Bookmarks", exact: true }).uncheck();
  await page.locator("[data-save-bar]").getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.locator("[data-save-bar]")).toHaveCount(0);
  await expect(page.locator("[data-nav='proxies']")).toHaveCount(0);
  await expect(page.locator("[data-nav='bookmarks']")).toBeVisible();
  await reloadApp(page);
  await expect(page.locator("[data-nav='proxies']")).toHaveCount(0);
  await expect(page.locator("[data-nav='bookmarks']")).toBeVisible();
  await page.locator("[data-nav='more']").click();
  await page.locator("[data-nav='proxies']").click();
  await expect(page.locator("main [data-page-title]")).toContainText("Proxies");
});

test("telemetry stays removed with a previous opt-in and about links to the fork", async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem("shardx.analytics", "on");
    localStorage.setItem("shardx-analytics-client-id", "old-id");
  });
  await openApp(page, { section: "settings" });
  await expect(page.getByRole("tab", { name: "Other", exact: true })).toHaveCount(0);
  await expect(page.getByRole("switch", { name: "Share usage statistics", exact: true })).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__shardxMock.analyticsHits)).toBe(0);
  expect(await page.evaluate(() => localStorage.getItem("shardx-analytics-client-id"))).toBeNull();
  await page.getByRole("tab", { name: "About", exact: true }).click();
  await expect(page.getByRole("link", { name: "shiranzby/ShardBrowser-X", exact: true })).toHaveAttribute("href", "https://github.com/shiranzby/ShardBrowser-X");
});

test("proxy quick control edits a first-hop route and preserves other settings", async ({ page }) => {
  await openApp(page, { theme: "light" });
  const before = await page.evaluate(() => {
    const s = structuredClone((window as any).__shardxMock.state.settings);
    delete s.proxy_chain; return s;
  });
  const root = page.locator("[data-proxy-quick]");
  await root.getByRole("button", { name: "Proxy chain off", exact: true }).hover();
  const pop = root.getByRole("dialog");
  await expect(pop.getByText("Direct network exit", { exact: true })).toBeVisible();
  await expect(pop.locator("[data-quick-ip]")).toHaveText("192.0.2.18");
  await pop.getByRole("combobox", { name: "Configuration method", exact: true }).click();
  await page.getByRole("listbox").getByRole("option", { name: "Manual HTTP", exact: true }).click();
  await pop.getByLabel("Host or IP", { exact: true }).fill("first-hop.example");
  await pop.getByLabel("Port", { exact: true }).fill("4104");
  await pop.getByRole("button", { name: "Save", exact: true }).click();
  await expect.poll(async () => (await mock(page)).state.settings.proxy_chain.mode).toBe("http");
  await expect.poll(async () => (await mock(page)).state.settings.proxy_chain.enabled).toBe(true);
  await expect(root.getByRole("button", { name: "Proxy chain on", exact: true })).toBeVisible();
  expect(await page.evaluate(() => { const s = structuredClone((window as any).__shardxMock.state.settings); delete s.proxy_chain; return s; })).toEqual(before);
  await page.keyboard.press("Escape");
  await expect(pop).toHaveCount(0);
  await reloadApp(page);
  await root.getByRole("button", { name: "Proxy chain on", exact: true }).hover();
  await expect(root.getByRole("button", { name: "Proxy chain on", exact: true })).toBeVisible();
  await expect(root.getByRole("dialog").getByRole("combobox", { name: "Configuration method", exact: true })).toContainText("Manual HTTP");
});

test("quick first-hop source choices keep the popover open", async ({ page }) => {
  await openApp(page);
  const root = page.locator("[data-proxy-quick]");
  await root.getByRole("button").hover();
  const pop = root.getByRole("dialog");
  const mode = pop.getByRole("combobox", { name: "Configuration method", exact: true });

  for (const option of [
    "Select a saved proxy",
    "Manual HTTP",
    "HTTPS proxy",
    "Manual SOCKS5",
  ]) {
    await mode.click();
    await page.getByRole("listbox").getByRole("option", { name: option, exact: true }).click();
    await expect(pop).toBeVisible();
    await expect(mode).toContainText(option);
    if (option === "Select a saved proxy") {
      const firstHop = pop.getByRole("combobox", { name: "First-layer proxy", exact: true });
      await firstHop.click();
      const search = page.getByRole("combobox", { name: "Search by name, host, country…", exact: true });
      await search.click();
      await search.fill("198.51.100.7");
      const frankfurt = page.getByRole("option", { name: /ISP Frankfurt/ });
      await expect(frankfurt).toContainText(/profiles? uses? this proxy/);
      await expect(page.getByRole("option", { name: /DC Tokyo/ })).toHaveCount(0);
      await frankfurt.click();
      await expect(pop).toBeVisible();
      await expect(firstHop).toContainText("ISP Frankfurt");
    } else {
      await expect(pop.getByLabel("Host or IP", { exact: true })).toBeVisible();
      await expect(pop.getByLabel("Port", { exact: true })).toBeVisible();
    }
  }
});

test("header failed save keeps the saved switch and permits retry", async ({ page }) => {
  await page.addInitScript(() => Object.assign(window, { __shardxMockFail: { settings_save: 1 } }));
  await openApp(page);
  const root = page.locator("[data-proxy-quick]");
  await root.getByRole("button").hover();
  const pop = root.getByRole("dialog");
  await expect(pop.locator("[data-quick-ip]")).toBeVisible();
  await pop.getByRole("combobox", { name: "Configuration method", exact: true }).click();
  await page.getByRole("listbox").getByRole("option", { name: "Manual SOCKS5", exact: true }).click();
  await pop.getByLabel("Host or IP", { exact: true }).fill("retry.example");
  await pop.getByLabel("Port", { exact: true }).fill("1080");
  await pop.getByRole("button", { name: "Save", exact: true }).click();
  await expect(pop.getByRole("alert")).toBeVisible();
  await expect(pop.getByLabel("Host or IP", { exact: true })).toHaveValue("retry.example");
  expect(await page.evaluate(() => (window as any).__shardxMock.state.settings.proxy_chain?.enabled ?? false)).toBe(false);
  await pop.getByRole("button", { name: "Save", exact: true }).click();
  await expect.poll(async () => (await mock(page)).state.settings.proxy_chain.mode).toBe("socks5");
  await expect(pop.getByRole("button", { name: "Save", exact: true })).toHaveCount(0);
});

test("header popover remains in the minimum window", async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 680 });
  await openApp(page);
  const root = page.locator("[data-proxy-quick]");
  await root.getByRole("button").hover();
  const pop = root.getByRole("dialog");
  await expect(pop.locator("[data-quick-ip]")).toBeVisible();
  const box = await pop.boundingBox();
  expect(box).not.toBeNull();
  expect(box!.x).toBeGreaterThanOrEqual(0);
  expect(box!.x + box!.width).toBeLessThanOrEqual(1024);
  expect(box!.y + box!.height).toBeLessThanOrEqual(680);
  expect(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)).toBe(false);
  await page.screenshot({ path: "../.audit/pc7-quick-control-1024.png" });
});

test("cancelling a quick-control draft keeps the saved direct route", async ({ page }) => {
  await openApp(page);
  const root = page.locator("[data-proxy-quick]");
  await root.getByRole("button", { name: "Proxy chain off", exact: true }).hover();
  const pop = root.getByRole("dialog");
  await pop.getByRole("combobox", { name: "Configuration method", exact: true }).click();
  await page.getByRole("listbox").getByRole("option", { name: "Manual HTTP", exact: true }).click();
  await pop.getByLabel("Host or IP", { exact: true }).fill("discard.example");
  await pop.getByLabel("Port", { exact: true }).fill("8080");
  await pop.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(pop.getByRole("combobox", { name: "Configuration method", exact: true })).toContainText("Do not use a first-hop proxy");
  expect(await page.evaluate(() => (window as any).__shardxMock.calls.settings_save ?? 0)).toBe(0);
  expect(await page.evaluate(() => (window as any).__shardxMock.state.settings.proxy_chain.enabled ?? false)).toBe(false);
});

test("quick route failures use the Chinese layer error", async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem("shardx.lang", "zh");
    Object.assign(window, { __shardxMockChainResult: {
      exit_ip: null, exit_geo: null, exit_error_code: "proxy_chain_local_geo_failed", exit_error: "Raw local lookup failed",
      local_network: { state: "failed", error_code: "proxy_chain_local_geo_failed", error_message: "Raw local lookup failed" },
    } });
  });
  await openApp(page);
  const root = page.locator("[data-proxy-quick]");
  await root.getByRole("button").hover();
  await expect(root.getByRole("alert")).toBeVisible();
  await expect(root.getByRole("alert")).not.toContainText("Raw local");
  await expect(root.getByRole("alert")).toContainText("出口");
});
