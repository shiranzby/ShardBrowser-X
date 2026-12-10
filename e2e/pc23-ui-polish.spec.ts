import { expect, test, type Page } from "@playwright/test";
import { openApp, reloadApp, waitForIdle } from "./support/app";

async function dragSidebarItemTo(page: Page, sourceSelector: string, targetY: number) {
  const source = page.locator(sourceSelector);
  const box = (await source.boundingBox())!;
  const x = box.x + box.width / 2;
  const startY = box.y + box.height / 2;
  await page.mouse.move(x, startY);
  await page.mouse.down();
  await page.mouse.move(x, targetY, { steps: 14 });
  await page.mouse.up();
}

test("1 & 2: Profile Editor proxy popover aligns to trigger width with rich 2-line info and extensions search sits beside Add extension", async ({ page }, info) => {
  await page.setViewportSize({ width: 1360, height: 860 });
  await page.addInitScript(() => localStorage.setItem("shardx.lang", "zh"));
  await openApp(page, { section: "profiles", theme: "light" });

  await page.evaluate(() => {
    const mock = (window as any).__shardxMock;
    mock.state.proxies = [
      {
        id: "px-tnb-jp",
        name: "TNBProxy hkdata.adv.tnbproxy.com:4104",
        kind: "socks5",
        host: "hkdata.adv.tnbproxy.com",
        port: 4104,
        username: "",
        password: "",
        country: "JP",
        folder: "ChatGPT",
        notes: "",
      },
      {
        id: "px-tnb-us",
        name: "usdata.adv.tnbproxy.com:4104",
        kind: "socks5",
        host: "usdata.adv.tnbproxy.com",
        port: 4104,
        username: "",
        password: "",
        country: "US",
        notes: "",
      },
    ];
    mock.state.snapshots = {
      "px-tnb-jp": [
        {
          first_seen: "@1788260000",
          last_seen: "@1788260000",
          ip: "203.0.113.88",
          country_code: "JP",
          country: "Japan",
          region: "Tokyo",
          city: "Tokyo",
          isp: "TNB",
          timezone: "Asia/Tokyo",
          latitude: 35.68,
          longitude: 139.76,
          tcp_ms: 82,
          udp_ms: null,
          udp_error: null,
          geo_error: null,
          provider: "mock",
        },
      ],
    };
    mock.emit("store-changed", "proxies");
  });
  await waitForIdle(page);

  await page.getByRole("button", { name: "新建配置", exact: true }).first().click();
  const dialog = page.getByRole("dialog", { name: "新建配置", exact: true });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("tab", { name: "代理", exact: true }).click();
  await dialog.getByRole("switch", { name: "启用链式代理", exact: true }).check();

  const proxyRow = dialog.locator("[data-property='proxy']");
  const trigger = proxyRow.locator("button[aria-expanded]");
  await trigger.click();

  const pop = page.locator("[role='dialog']").last();
  await expect(pop.getByRole("combobox")).toBeVisible();
  const triggerBox = (await trigger.boundingBox())!;
  const popBox = (await pop.boundingBox())!;
  expect(Math.abs(popBox.width - triggerBox.width)).toBeLessThanOrEqual(4);

  const jpOption = pop.getByRole("option", { name: /Tokyo/ });
  await expect(jpOption).toContainText("TNBProxy (SOCKS5 hkdata.adv.tnbproxy.com:4104)");
  await expect(jpOption).toContainText("ChatGPT");
  await expect(jpOption).toContainText("203.0.113.88");
  await expect(jpOption).toContainText("82ms");
  await page.screenshot({ path: info.outputPath("1-profile-proxy-popover-zh.png"), animations: "disabled" });
  await page.keyboard.press("Escape");

  // 2: Extensions tab renders bordered search input and Add extension button on the same row
  await dialog.getByRole("tab", { name: "扩展", exact: true }).click();
  const extSearch = dialog.getByRole("textbox", { name: "搜索扩展…", exact: true });
  const addExtBtn = dialog.getByRole("button", { name: "添加扩展", exact: true });
  await expect(extSearch).toBeVisible();
  await expect(addExtBtn).toBeVisible();
  const searchBox = (await extSearch.boundingBox())!;
  const addBox = (await addExtBtn.boundingBox())!;
  expect(Math.abs(searchBox.y - addBox.y)).toBeLessThanOrEqual(6);
  expect(searchBox.x + searchBox.width).toBeLessThan(addBox.x);
  await page.screenshot({ path: info.outputPath("2-profile-extensions-row-zh.png"), animations: "disabled" });
});

test("3, 4 & 5: Settings Provider Defaults, merged Proxy config card, and Profile Defaults xsmall startup URL input", async ({ page }, info) => {
  await page.setViewportSize({ width: 1280, height: 860 });
  await page.addInitScript(() => localStorage.setItem("shardx.lang", "zh"));
  await openApp(page, { section: "settings", theme: "light" });

  // 5: Startup URL input height in Profile Defaults matches xsmall controls
  await page.getByRole("tab", { name: "配置默认值", exact: true }).click();
  const startupInput = page.getByRole("textbox", { name: "启动网址", exact: true });
  const langSelect = page.getByRole("combobox", { name: "语言", exact: true });
  await expect(startupInput).toBeVisible();
  const inputBox = (await startupInput.boundingBox())!;
  const selectBox = (await langSelect.boundingBox())!;
  expect(inputBox.height).toBeLessThanOrEqual(34);
  expect(Math.abs(inputBox.height - selectBox.height)).toBeLessThanOrEqual(4);
  await page.screenshot({ path: info.outputPath("5-profile-defaults-url-zh.png"), animations: "disabled" });

  // 3 & 4: Settings > Proxy
  await page.getByRole("tab", { name: "代理", exact: true }).click();
  await page.locator("[data-provider-defaults-disclosure] > summary").click();
  const panel = page.locator("[data-provider-defaults]");
  await expect(panel).toBeVisible();
  await expect(panel.getByRole("button", { name: "保存供应商默认配置" })).toHaveCount(0);
  await expect(panel.getByRole("button", { name: "恢复默认配置", exact: true })).toBeVisible();

  // Website link moved out of Row 1 into top bar
  const websiteLink = panel.getByRole("link", { name: "dash.tnbproxy.com", exact: true });
  const nameInput = panel.getByRole("textbox", { name: "供应商名称", exact: true });
  const methodGroup = panel.getByRole("radiogroup", { name: "接入方式", exact: true });
  expect(Math.abs((await websiteLink.boundingBox())!.y - (await methodGroup.boundingBox())!.y)).toBeLessThan(20);
  expect((await nameInput.boundingBox())!.y).toBeGreaterThan((await websiteLink.boundingBox())!.y);

  // Add custom provider -> placeholder instead of prefilled name
  await panel.getByRole("button", { name: "添加供应商", exact: true }).click();
  await expect(nameInput).toHaveValue("");
  await expect(nameInput).toHaveAttribute("placeholder", "自定义");
  await panel.getByRole("tab", { name: "TNBProxy", exact: true }).click();
  await page.screenshot({ path: info.outputPath("3-provider-defaults-zh.png"), animations: "disabled" });

  // Merged Proxy configuration card with inline right-side test buttons
  await page.locator("[data-setting='proxy-chain-mode'] [role='combobox']").first().click();
  await page.getByRole("option", { name: "选择已保存的代理", exact: true }).click();
  const modeCard = page.locator("[data-setting='proxy-chain-mode']");
  const firstHopTest = modeCard.getByRole("button", { name: "检测第一层代理", exact: true });
  const secondHopRow = page.locator("[data-setting='proxy-chain-saved-proxy']");
  const chainTest = secondHopRow.getByRole("button", { name: "检测代理链", exact: true });
  await expect(firstHopTest).toBeVisible();
  await expect(chainTest).toBeVisible();
  const nodeCombo = modeCard.getByRole("combobox").nth(1);
  expect(Math.abs((await nodeCombo.boundingBox())!.y - (await firstHopTest.boundingBox())!.y)).toBeLessThanOrEqual(6);
  const secondCombo = secondHopRow.getByRole("combobox", { name: "Proxy-chain test" }).or(secondHopRow.getByRole("combobox"));
  expect(Math.abs((await secondCombo.boundingBox())!.y - (await chainTest.boundingBox())!.y)).toBeLessThanOrEqual(6);
  await secondHopRow.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("4-proxy-config-merged-zh.png"), animations: "disabled" });
});

test("6: Sidebar live drag-reorder across top/bottom zones, full hiding in Appearance, and Logo opens Settings guard", async ({ page }, info) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await page.addInitScript(() => localStorage.setItem("shardx.lang", "zh"));
  await openApp(page, { section: "profiles", theme: "light" });

  // Live drag inside Top zone: drag Proxies above Profiles
  const profilesBox = (await page.locator("aside [data-sidebar-item='profiles']").boundingBox())!;
  await dragSidebarItemTo(page, "aside [data-sidebar-item='proxies']", profilesBox.y + 2);
  const topIdsAfterLocalDrag = await page.locator("aside [data-sidebar-zone='top'] [data-sidebar-item]").evaluateAll(
    (els) => els.map((el) => el.getAttribute("data-sidebar-item")),
  );
  expect(topIdsAfterLocalDrag.indexOf("proxies")).toBeLessThan(topIdsAfterLocalDrag.indexOf("profiles"));

  // Cross-zone drag: drag Trash from Bottom up above Profiles in Top zone
  const profilesNow = (await page.locator("aside [data-sidebar-item='profiles']").boundingBox())!;
  await dragSidebarItemTo(page, "aside [data-sidebar-item='trash']", profilesNow.y + 2);
  await expect(page.locator("aside [data-sidebar-zone='top'] [data-sidebar-item='trash']")).toBeVisible();
  await expect(page.locator("aside [data-sidebar-zone='bottom'] [data-sidebar-item='trash']")).toHaveCount(0);

  // Reload preserves dragged order
  await reloadApp(page);
  await expect(page.locator("aside [data-sidebar-zone='top'] [data-sidebar-item='trash']")).toBeVisible();

  // Open Appearance settings via Logo click
  const brand = page.locator("aside [data-brand]");
  await brand.click();
  await expect(page.locator("main")).toHaveAttribute("data-section", "settings");

  await page.getByRole("tab", { name: "外观", exact: true }).click();
  await page.getByRole("switch", { name: "简洁导航", exact: true }).check();

  // Check More & Search & Bookmarks hiding
  const visGroup = page.locator("[data-setting='sidebar-visibility']");
  await visGroup.scrollIntoViewIfNeeded();
  await visGroup.getByRole("checkbox", { name: "更多", exact: true }).uncheck();
  await expect(page.locator("aside [data-nav='more']")).toHaveCount(0);
  await visGroup.getByRole("checkbox", { name: "搜索", exact: true }).uncheck();
  await expect(page.locator("aside [data-nav='search']")).toHaveCount(0);

  // Hiding Logo works while Settings is visible
  const logoToggle = visGroup.getByRole("checkbox", { name: "左上角 Logo", exact: true });
  const settingsToggle = visGroup.getByRole("checkbox", { name: "设置", exact: true });
  await logoToggle.uncheck();
  await expect(page.locator("aside [data-brand]")).toHaveCount(0);

  // Anti-lockout guard: hiding Settings forces Logo back visible & locks Logo checkbox + Logo-opens-Settings switch
  await settingsToggle.uncheck();
  await expect(page.locator("aside [data-nav='settings']")).toHaveCount(0);
  await expect(page.locator("aside [data-brand]")).toBeVisible();
  await expect(logoToggle).toBeChecked();
  await expect(logoToggle).toBeDisabled();
  const logoOpensSwitch = page.getByRole("switch", { name: "点击左上角 Logo 打开设置页", exact: true });
  await expect(logoOpensSwitch).toBeChecked();
  await expect(logoOpensSwitch).toBeDisabled();

  await page.locator("[data-save-bar]").getByRole("button", { name: "保存", exact: true }).click();
  await expect(page.locator("[data-save-bar]")).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("6-sidebar-drag-visibility-zh.png"), animations: "disabled" });

  // Navigate to Profiles and verify clicking Logo reliably opens Settings even while Settings nav is hidden
  await page.locator("aside [data-nav='profiles']").click();
  await expect(page.locator("main")).toHaveAttribute("data-section", "profiles");
  await page.locator("aside [data-brand]").click();
  await expect(page.locator("main")).toHaveAttribute("data-section", "settings");
});

test("7: Reordered sidebar nav items keep compact 2px height, folders/views reorder internally and whole-group", async ({ page }, info) => {
  await page.setViewportSize({ width: 1280, height: 840 });
  await page.addInitScript(() => localStorage.setItem("shardx.lang", "zh"));
  await openApp(page, { section: "profiles", theme: "light" });

  // Reorder Trash into Top zone below Folders and reorder Views above Folders
  const foldersBox = (await page.locator("aside [data-sidebar-item='folders']").boundingBox())!;
  await dragSidebarItemTo(page, "aside [data-sidebar-item='views']", foldersBox.y + 2);
  const viewsNow = (await page.locator("aside [data-sidebar-item='views']").boundingBox())!;
  await dragSidebarItemTo(page, "aside [data-sidebar-item='trash']", viewsNow.y + 2);

  // Also drag Fingerprints after Views (into ScrollArea) and verify no inflated gap around regular nav items
  const foldersAfter = (await page.locator("aside [data-sidebar-item='folders']").boundingBox())!;
  await dragSidebarItemTo(page, "aside [data-sidebar-item='fingerprints']", foldersAfter.y + foldersAfter.height - 2);
  await dragSidebarItemTo(page, "aside [data-sidebar-item='more']", foldersAfter.y + foldersAfter.height + 10);

  const fpBox = (await page.locator("aside [data-sidebar-item='fingerprints']").boundingBox())!;
  const moreBox = (await page.locator("aside [data-sidebar-item='more']").boundingBox())!;
  expect(Math.abs(fpBox.height - 28)).toBeLessThanOrEqual(4);
  expect(moreBox.y - (fpBox.y + fpBox.height)).toBeLessThanOrEqual(6);

  // Views internal drag-reorder and Folders internal drag-reorder both persist after reload
  const viewIds = () => page.locator("aside [data-view]").evaluateAll((els) => els.map((el) => el.getAttribute("data-view")));
  const secondView = page.locator("aside [data-view]").nth(1);
  const firstView = page.locator("aside [data-view]").nth(0);
  await secondView.dragTo(firstView, { targetPosition: { x: 24, y: 3 } });
  const expectedViews = ["builtin:no-proxy", "builtin:running", "builtin:recent"];
  await expect.poll(viewIds).toEqual(expectedViews);

  const folderNames = () => page.locator("aside [data-folder]").evaluateAll((els) => els.map((el) => el.getAttribute("data-folder")));
  const secondFolder = page.locator("aside [data-folder]").nth(1);
  const firstFolder = page.locator("aside [data-folder]").nth(0);
  await secondFolder.dragTo(firstFolder, { targetPosition: { x: 24, y: 3 } });
  const expectedFolders = ["Shops", "Ads"];
  await expect.poll(folderNames).toEqual(expectedFolders);

  await page.screenshot({ path: info.outputPath("7-sidebar-compact-groups-zh.png"), animations: "disabled" });
  await reloadApp(page);
  await expect.poll(viewIds).toEqual(expectedViews);
  await expect.poll(folderNames).toEqual(expectedFolders);
});

test("8 & 9: Provider extraction route selector shows saved first-hop picker and preview test uses exact extraction route", async ({ page }, info) => {
  await page.setViewportSize({ width: 1360, height: 860 });
  await page.addInitScript(() => localStorage.setItem("shardx.lang", "zh"));
  await openApp(page, { section: "settings", theme: "light" });

  // Settings > Proxy > Provider Defaults: 直连 / 使用系统代理 / 已保存的第一层代理 + first-hop selector
  await page.getByRole("tab", { name: "代理", exact: true }).click();
  await page.locator("[data-provider-defaults-disclosure] > summary").click();
  const panel = page.locator("[data-provider-defaults]");
  const routeCombo = panel.getByRole("combobox", { name: "提取请求路由", exact: true });
  await expect(routeCombo).toBeVisible();
  await routeCombo.click();
  await expect(page.getByRole("option", { name: "直连", exact: true })).toBeVisible();
  await expect(page.getByRole("option", { name: "使用系统代理", exact: true })).toBeVisible();
  await page.getByRole("option", { name: "已保存的第一层代理", exact: true }).click();

  const firstHopCombo = panel.getByRole("combobox", { name: "第一层代理", exact: true });
  await expect(firstHopCombo).toBeVisible();
  await firstHopCombo.click();
  await page.getByRole("option", { name: /Frankfurt/ }).click();
  await expect(panel.getByRole("status")).toHaveText("已保存");
  await page.screenshot({ path: info.outputPath("8-provider-defaults-route-zh.png"), animations: "disabled" });

  await reloadApp(page);
  await page.getByRole("tab", { name: "代理", exact: true }).click();
  await page.locator("[data-provider-defaults-disclosure] > summary").click();
  await expect(panel.getByRole("combobox", { name: "提取请求路由", exact: true })).toContainText("已保存的第一层代理");
  await expect(panel.getByRole("combobox", { name: "第一层代理", exact: true })).toContainText("Frankfurt");

  await page.evaluate(async () => {
    const { invoke } = (window as any).__TAURI_INTERNALS__;
    const defaults = await invoke("proxy_provider_defaults_get", { tnb: true });
    await invoke("proxy_provider_defaults_save", {
      tnb: true,
      value: { ...defaults, tnb_proxy_username: "tnb-user-fixture", tnb_proxy_password: "tnb-pass-fixture" },
    });
  });

  // Go to Proxies > Add Proxy > TNBProxy: inherits first_hop + saved node, allows picking first hop on protocol row, tests with exact route
  await page.locator("aside [data-nav='proxies']").click();
  await page.locator("main header").getByRole("button", { name: "添加代理", exact: true }).click();
  const modal = page.getByRole("dialog", { name: "添加代理", exact: true });
  await modal.getByRole("combobox", { name: "代理来源", exact: true }).click();
  await page.getByRole("option", { name: "TNBProxy", exact: true }).click();
  const modalProtocolCombo = modal.getByRole("combobox", { name: "代理协议", exact: true });
  const modalRouteCombo = modal.getByRole("combobox", { name: "提取请求路由", exact: true });
  const modalFirstHop = modal.getByRole("combobox", { name: "第一层代理", exact: true });
  await expect(modal.getByRole("radio", { name: "账密提取", exact: true })).toBeChecked();
  await expect(modalRouteCombo).toBeVisible();
  await expect(modalRouteCombo).toContainText("已保存的第一层代理");
  await expect(modalFirstHop).toBeVisible();
  await expect(modalFirstHop).toContainText("Frankfurt");
  const protocolBox = await modalProtocolCombo.boundingBox();
  const routeBox = await modalRouteCombo.boundingBox();
  const firstHopBox = await modalFirstHop.boundingBox();
  expect(protocolBox).toBeTruthy();
  expect(routeBox).toBeTruthy();
  expect(firstHopBox).toBeTruthy();
  expect(Math.abs((protocolBox?.y ?? 0) - (routeBox?.y ?? 0))).toBeLessThanOrEqual(6);
  expect(Math.abs((protocolBox?.y ?? 0) - (firstHopBox?.y ?? 0))).toBeLessThanOrEqual(6);
  await page.screenshot({ path: info.outputPath("9-add-proxy-extract-firsthop-zh.png"), animations: "disabled" });

  // Switch to API allowlist mode, verify API hint + preview test routeOverride, then verify account mode preview test routeOverride too
  await modal.getByRole("radio", { name: "API 白名单提取", exact: true }).click();
  await expect(modal.getByText(/hkdata\.adv\.tnbproxy\.com:4104/)).toBeVisible();
  await modal.getByRole("button", { name: "提取并预览", exact: true }).click();
  await expect(modal.locator("[data-tnb-preview]")).toContainText("Frankfurt");
  await modal.getByRole("button", { name: "全部测试", exact: true }).click();
  await expect.poll(async () => page.evaluate(() => (window as any).__shardxMockTests?.at(-1))).toMatchObject({
    routeOverride: { route: "first_hop" },
  });

  await modal.getByRole("button", { name: "返回", exact: true }).click();
  await modal.getByRole("radio", { name: "账密提取", exact: true }).click();
  await modal.getByRole("button", { name: "生成并预览", exact: true }).click();
  await expect(modal.getByText(/已生成 1 个网关代理，预览检测将通过.*Frankfurt/)).toBeVisible();
  await modal.getByRole("button", { name: "全部测试", exact: true }).click();
  await expect.poll(async () => page.evaluate(() => (window as any).__shardxMockTests?.at(-1))).toMatchObject({
    host: "hkdata.adv.tnbproxy.com",
    routeOverride: { route: "first_hop" },
  });
});

test("10: Profile Editor Proxy > Add New Proxy supports switching to Provider Extract and binds extracted proxy", async ({ page }, info) => {
  await page.setViewportSize({ width: 1360, height: 860 });
  await page.addInitScript(() => localStorage.setItem("shardx.lang", "zh"));
  await openApp(page, { section: "profiles", theme: "light" });

  await page.getByRole("button", { name: "新建配置", exact: true }).first().click();
  const profileDialog = page.getByRole("dialog", { name: "新建配置", exact: true });
  await profileDialog.getByRole("tab", { name: "代理", exact: true }).click();
  await profileDialog.getByRole("combobox", { name: "连接方式", exact: true }).click();
  await page.getByRole("option", { name: "选择代理", exact: true }).click();
  await profileDialog.locator("[data-property='proxy'] button[aria-expanded]").click();
  await page.getByRole("button", { name: "添加新代理", exact: true }).click();

  const modeSwitch = page.getByRole("radiogroup", { name: "添加代理方式", exact: true });
  await expect(modeSwitch).toBeVisible();
  await expect(modeSwitch.getByRole("radio", { name: "粘贴代理", exact: true })).toBeChecked();
  await page.screenshot({ path: info.outputPath("10-profile-add-proxy-mode-zh.png"), animations: "disabled" });

  await modeSwitch.getByRole("radio", { name: "供应商提取", exact: true }).click();
  const extractDialog = page.getByRole("dialog", { name: "添加代理", exact: true });
  await expect(extractDialog).toBeVisible();
  await expect(extractDialog.getByRole("combobox", { name: "代理来源", exact: true })).toContainText("TNBProxy");
  await expect(extractDialog.getByRole("radio", { name: "账密提取", exact: true })).toBeChecked();
  await extractDialog.getByRole("radio", { name: "API 白名单提取", exact: true }).click();

  await extractDialog.getByRole("button", { name: "提取并预览", exact: true }).click();
  await expect(extractDialog.locator("[data-tnb-preview]")).toBeVisible();
  await extractDialog.getByRole("button", { name: "添加 1 个代理", exact: true }).click();
  await expect(extractDialog).toBeHidden();

  await expect(profileDialog.locator("[data-property='proxy']")).toContainText("tnb-1.proxy.example");
  await page.screenshot({ path: info.outputPath("11-profile-bound-extracted-proxy-zh.png"), animations: "disabled" });
});
