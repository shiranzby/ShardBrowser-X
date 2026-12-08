import { expect, test, type Locator, type Page } from "@playwright/test";
import { openApp, reloadApp } from "./support/app";

test("providers live in Settings > Proxy while legacy ProxyShard nav and account tools are hidden", async ({ page }) => {
  await openApp(page, { section: "proxyshard" });
  await expect(page.locator("[data-nav='proxyshard']")).toHaveCount(0);
  await expect(page.locator("main[data-section='settings']")).toBeVisible();
  await page.locator("[data-provider-defaults-disclosure] > summary").click();
  const panel = page.locator("[data-provider-defaults]");
  await expect(panel).toBeVisible();
  await expect(page.getByRole("button", { name: "ProxyShard account tools", exact: true })).toHaveCount(0);
  const website = panel.getByRole("link", { name: "dash.tnbproxy.com", exact: true });
  await expect(website).toHaveAttribute("href", "https://dash.tnbproxy.com");
  const rows = [
    [panel.getByRole("radiogroup", { name: "Connection method", exact: true }), website],
    [panel.getByRole("textbox", { name: "Provider name", exact: true }), panel.getByRole("combobox", { name: "Folder", exact: true })],
    ["Country / region", "State or region", "City"].map((name) => panel.getByRole("button", { name, exact: true })),
    [
      panel.getByRole("combobox", { name: "Session type", exact: true }),
      panel.getByRole("spinbutton", { name: "Session length (minutes)", exact: true }),
      panel.getByRole("spinbutton", { name: "Generation count", exact: true }),
      panel.getByRole("radiogroup", { name: "Rotate early", exact: true }),
    ],
    [
      panel.getByRole("combobox", { name: "Proxy protocol", exact: true }),
      panel.getByRole("combobox", { name: "Extraction route", exact: true }),
    ],
  ];
  let previousY = 0;
  for (const row of rows) {
    const positions = await Promise.all(row.map(async (control) => {
      await expect(control).toBeVisible();
      return (await control.boundingBox())!;
    }));
    expect(Math.min(...positions.map(({ y }) => y))).toBeGreaterThan(previousY);
    expect(Math.max(...positions.map(({ y }) => y)) - Math.min(...positions.map(({ y }) => y))).toBeLessThan(12);
    expect(positions.map(({ x }) => x)).toEqual(positions.map(({ x }) => x).sort((a, b) => a - b));
    previousY = Math.max(...positions.map(({ y }) => y));
  }
});

async function openSource(page: Page, source: string) {
  await page.locator("main header").getByRole("button", { name: "Add proxies", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Add proxies", exact: true });
  await dialog.getByRole("combobox", { name: "Proxy source", exact: true }).click();
  await page.getByRole("option", { name: source, exact: true }).click();
  return dialog;
}

const batchForm = (dialog: Locator) => dialog.locator("[data-provider-batch]");
const providerDefaultsDisclosure = (dialog: Locator) =>
  dialog.locator("summary").filter({ hasText: /^Provider defaults$/ }).first();

async function choose(page: Page, field: Locator, name: string | RegExp) {
  await field.click();
  await page.getByRole("option", { name, exact: true }).click();
}

function method(scope: Locator, name: "Username and password" | "Allowlisted API") {
  return scope.getByRole("radio", { name, exact: true });
}

async function enterAccount(scope: Locator, username: string, password: string) {
  await expect(scope.locator("[data-provider-panel]")).toBeVisible();
  await openAdvanced(scope);
  await scope.getByRole("textbox", { name: "Username", exact: true }).fill(username);
  await scope.getByLabel("Password", { exact: true }).fill(password);
}

async function openAdvanced(scope: Locator) {
  const summary = scope.locator("summary").first();
  const details = summary.locator("xpath=..");
  if (!(await details.evaluate((element) => (element as HTMLDetailsElement).open))) {
    await summary.click();
  }
}

async function setProviderLocation(page: Page, dialog: Locator, code: string, state?: string, city?: string) {
  await providerDefaultsDisclosure(dialog).click();
  const panel = dialog.locator("[data-provider-defaults]");
  await panel.getByRole("button", { name: "Country / region", exact: true }).click();
  const search = page.getByRole("combobox", { name: "Search country or code", exact: true });
  await search.fill(code);
  const countryName = new Intl.DisplayNames(["en"], { type: "region" }).of(code);
  await page.getByRole("option", { name: new RegExp(`^${countryName}\\b`) }).click();
  if (state !== undefined) {
    await panel.getByRole("button", { name: "State or region", exact: true }).click();
    await page.getByRole("combobox", { name: "Search state or region", exact: true }).fill(state);
    await page.getByRole("option", { name: state, exact: true }).click();
  }
  if (city !== undefined) {
    await panel.getByRole("button", { name: "City", exact: true }).click();
    await page.getByRole("combobox", { name: "Search city", exact: true }).fill(city);
    await page.getByRole("option", { name: city, exact: true }).click();
  }
  await expect(panel.getByRole("status")).toHaveText("Saved");
  await providerDefaultsDisclosure(dialog).click();
}

test("provider credentials persist separately and generate a SOCKS5 preview", async ({ page }, info) => {
  await openApp(page, { section: "proxies", theme: "light" });
  let dialog = await openSource(page, "1024Proxy");
  const generate = dialog.getByRole("button", { name: "Generate and preview", exact: true });
  const missingCredentials = batchForm(dialog).getByRole("status");
  await expect(generate).toBeDisabled();
  await expect(missingCredentials).toHaveText("Enter and save the required provider credentials first.");
  await batchForm(dialog).getByRole("button", { name: "Provider defaults", exact: true }).click();
  const panel = dialog.locator("[data-provider-defaults]");
  await enterAccount(panel, "synthetic-base", "synthetic-provider-password");
  await panel.getByRole("combobox", { name: "Session type", exact: true }).click();
  await page.getByRole("option", { name: "Per request", exact: true }).click();
  await expect(panel.getByRole("status")).toHaveText("Saved");
  await expect(generate).toBeEnabled();
  await expect(missingCredentials).toHaveCount(0);
  await expect(panel.getByLabel("Password", { exact: true })).toHaveValue("");
  await reloadApp(page);
  dialog = await openSource(page, "1024Proxy");
  await providerDefaultsDisclosure(dialog).click();
  await openAdvanced(panel);
  await expect(panel.getByRole("textbox", { name: "Username", exact: true })).toHaveValue("synthetic-base");
  await expect(panel.getByRole("combobox", { name: "Session type", exact: true })).toContainText("Per request");
  await providerDefaultsDisclosure(dialog).click();
  await dialog.getByRole("combobox", { name: "Session type", exact: true }).click();
  await page.getByRole("option", { name: "Sticky session", exact: true }).click();
  await setProviderLocation(page, dialog, "US", "Louisiana", "New Orleans");
  const initialCount = dialog.getByRole("spinbutton", { name: "Generation count", exact: true });
  await expect(initialCount).toHaveValue("10");
  await initialCount.fill("1");
  await dialog.getByRole("button", { name: "Generate and preview", exact: true }).click();
  await expect(dialog.getByRole("button", { name: "Add 1 proxy", exact: true })).toBeVisible();
  await dialog.screenshot({ path: info.outputPath("1024proxy-preview.png"), animations: "disabled" });
  await dialog.getByRole("button", { name: "Add 1 proxy", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  const entry = await page.evaluate(() => (window as any).__shardxMock.state.proxies.find((p: any) => p.provider_id === "1024proxy"));
  expect(entry).toMatchObject({ kind: "socks5", host: "us.1024proxy.io", port: 3000, username: expect.stringMatching(/^synthetic-base-region-US-st-Louisiana-city-New Orleans-sid-[a-f0-9]{8}-t-120$/), password: "synthetic-provider-password" });
  const peek = page.locator("aside[data-peek='proxy']");
  await peek.locator("[data-peek-header]").getByRole("button", { name: "Edit", exact: true }).click();
  const edit = page.getByRole("dialog", { name: "Edit 1024Proxy US", exact: true });
  await edit.getByRole("combobox", { name: "Proxy source", exact: true }).click();
  await page.getByRole("option", { name: "TNBProxy", exact: true }).click();
  await edit.getByRole("button", { name: "Save", exact: true }).click();
  await expect(edit).toHaveCount(0);
  await expect(peek.locator("[data-property='provider']")).toContainText("tnbproxy");

  dialog = await openSource(page, "1024Proxy");
  await setProviderLocation(page, dialog, "EG", "Cairo", "Cairo");
  await dialog.getByRole("combobox", { name: "Session type", exact: true }).click();
  await page.getByRole("option", { name: "Sticky session", exact: true }).click();
  await dialog.getByRole("spinbutton", { name: "Session length (minutes)", exact: true }).fill("90");
  await dialog.getByRole("spinbutton", { name: "Generation count", exact: true }).fill("3");
  await dialog.getByRole("button", { name: "Generate and preview", exact: true }).click();
  await dialog.getByRole("button", { name: "Add 3 proxies", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  const usernames = await page.evaluate(() => (window as any).__shardxMock.state.proxies
    .filter((p: any) => p.provider_id === "1024proxy" && p.country === "EG").map((p: any) => p.username));
  expect(usernames).toHaveLength(3);
  expect(new Set(usernames).size).toBe(3);
  expect(usernames.every((username: string) => username.includes("-region-EG-st-Cairo-city-Cairo-") && username.endsWith("-t-90"))).toBe(true);
});

test("1024Proxy keeps the sticky batch size and default protocol when adding one gateway with an override", async ({ page }) => {
  await openApp(page, { section: "proxies", theme: "light" });
  let dialog = await openSource(page, "1024Proxy");
  const batchProtocol = batchForm(dialog).getByRole("combobox", { name: "Proxy protocol", exact: true });
  await expect(batchProtocol).toContainText("SOCKS5");
  await providerDefaultsDisclosure(dialog).click();
  const panel = dialog.locator("[data-provider-defaults]");
  const defaultCount = panel.getByRole("spinbutton", { name: "Generation count", exact: true });
  await defaultCount.fill("3");
  await panel.getByRole("combobox", { name: "Session type", exact: true }).click();
  await page.getByRole("option", { name: "Per request", exact: true }).click();
  await expect(defaultCount).toBeDisabled();
  await expect(defaultCount).toHaveValue("1");
  await enterAccount(panel, "count-fixture", "fixture-password");
  await panel.getByRole("combobox", { name: "Proxy protocol", exact: true }).click();
  await page.getByRole("option", { name: "HTTP", exact: true }).click();
  await expect(panel.getByRole("status")).toHaveText("Saved");
  await providerDefaultsDisclosure(dialog).click();
  await expect(batchProtocol).toContainText("HTTP");
  await batchProtocol.click();
  await page.getByRole("option", { name: "SOCKS5", exact: true }).click();
  const count = dialog.getByRole("spinbutton", { name: "Generation count", exact: true });
  await expect(count).toBeDisabled();
  await expect(count).toHaveValue("1");
  await dialog.getByRole("button", { name: "Generate and preview", exact: true }).click();
  const request = await page.evaluate(() => (window as any).__shardxMock.log
    .filter((entry: any) => entry.cmd === "proxy_provider_generate")
    .at(-1).args.request);
  expect(request).toMatchObject({
    session_type: "per_request",
    session_minutes: 0,
    kind: "socks5",
  });
  await expect(dialog.locator("[data-role='proxy-kind']")).toHaveText("SOCKS5");
  await dialog.getByRole("button", { name: "Add 1 proxy", exact: true }).click();
  await expect(dialog).toHaveCount(0);

  await reloadApp(page);
  dialog = await openSource(page, "1024Proxy");
  await expect(batchProtocol).toContainText("HTTP");
  await dialog.getByRole("combobox", { name: "Session type", exact: true }).click();
  await page.getByRole("option", { name: "Sticky session", exact: true }).click();
  await expect(dialog.getByRole("spinbutton", { name: "Generation count", exact: true })).toHaveValue("3");
  await dialog.getByRole("button", { name: "Generate and preview", exact: true }).click();
  await expect(dialog.getByRole("button", { name: "Add 3 proxies", exact: true })).toBeVisible();
  await expect(dialog.locator("[data-role='proxy-kind']").first()).toHaveText("HTTP");
});

test("1024Proxy shows the extraction link draft and leaves saved gateway credentials separate", async ({ page }) => {
  await openApp(page, { section: "proxies" });
  const dialog = await openSource(page, "1024Proxy");
  await providerDefaultsDisclosure(dialog).click();
  const panel = dialog.locator("[data-provider-defaults]");
  await enterAccount(panel, "gateway-fixture", "fixture-password");
  await expect(panel.getByRole("status")).toHaveText("Saved");
  await method(panel, "Allowlisted API").click();
  await expect(panel.getByRole("textbox", { name: "Extraction server", exact: true })).toHaveAttribute("type", "url");
  await expect(panel.getByLabel("Password", { exact: true })).toHaveCount(0);
  await providerDefaultsDisclosure(dialog).click();

  await method(batchForm(dialog), "Allowlisted API").click();
  await openAdvanced(batchForm(dialog));
  const link = batchForm(dialog).getByRole("textbox", { name: "Extraction server", exact: true });
  await expect(link).toHaveAttribute("type", "url");
  const apiUrl = "https://api.1024proxy.com/extract?region=1&key=fixture%2Bkey";
  await link.fill(apiUrl);
  await dialog.getByRole("button", { name: "Extract and preview", exact: true }).click();
  await dialog.getByRole("button", { name: "Add 1 proxy", exact: true }).click();
  await expect(dialog).toHaveCount(0);

  const { request, entry } = await page.evaluate(() => {
    const mock = (window as any).__shardxMock;
    return {
      request: mock.log.find((call: any) => call.cmd === "proxy_provider_extract_1024").args,
      entry: mock.state.proxies.find((proxy: any) => proxy.provider_id === "1024proxy"),
    };
  });
  expect(request).toEqual({ apiUrl, kind: "socks5", route: "system" });
  expect(entry).toMatchObject({ username: "", password: "", provider_options: { access_mode: "api" } });
});

test("TNB defaults restore after reload and authentication switches remain independent", async ({ page }, info) => {
  await openApp(page, { section: "proxies", theme: "dark" });
  let dialog = await openSource(page, "TNBProxy");
  const batch = batchForm(dialog);
  await expect(method(batch, "Username and password")).toBeChecked();
  await method(batch, "Allowlisted API").click();
  await expect(method(batch, "Allowlisted API")).toBeChecked();
  await openAdvanced(batch);
  const batchServer = batch.getByRole("button", { name: "Extraction server", exact: true });
  await expect(batchServer).toContainText("hkdata.adv.tnbproxy.com:9090");
  await providerDefaultsDisclosure(dialog).click();
  const panel = dialog.locator("[data-provider-defaults]");
  const providerName = panel.getByRole("textbox", { name: "Provider name", exact: true });
  await expect(providerName).toHaveValue("TNBProxy");
  await method(panel, "Allowlisted API").click();
  await providerName.fill("TNB fixture");
  await openAdvanced(panel);
  const panelServer = panel.getByRole("button", { name: "Extraction server", exact: true });
  await panelServer.click();
  const endpointSearch = page.getByRole("combobox", { name: "Extraction server", exact: true });
  await endpointSearch.fill("https://custom.tnbproxy.com:9443");
  await page.getByRole("option", { name: "Use https://custom.tnbproxy.com:9443", exact: true }).click();
  await panel.getByRole("spinbutton", { name: "Session length (minutes)", exact: true }).fill("240");
  await panel.getByRole("spinbutton", { name: "Generation count", exact: true }).fill("2");
  const rotateEarly = panel.getByRole("radiogroup", { name: "Rotate early", exact: true });
  await rotateEarly.getByRole("radio", { name: "Yes", exact: true }).click();
  await expect(panel.getByRole("status")).toHaveText("Saved");
  await expect(panelServer).toContainText("custom.tnbproxy.com:9443");
  await providerDefaultsDisclosure(dialog).click();
  await expect(method(batch, "Allowlisted API")).toBeChecked();
  await openAdvanced(batch);
  await expect(batch.getByRole("button", { name: "Extraction server", exact: true })).toContainText("custom.tnbproxy.com:9443");
  await expect(batch.getByRole("spinbutton", { name: "Session length (minutes)", exact: true })).toHaveValue("180");
  await expect(batch.getByRole("spinbutton", { name: "Generation count", exact: true })).toHaveValue("2");
  await reloadApp(page);
  dialog = await openSource(page, "TNBProxy");
  const restored = batchForm(dialog);
  await openAdvanced(restored);
  await expect(restored.getByRole("button", { name: "Extraction server", exact: true })).toContainText("custom.tnbproxy.com:9443");
  await expect(restored.getByRole("spinbutton", { name: "Session length (minutes)", exact: true })).toHaveValue("180");
  await expect(restored.getByRole("spinbutton", { name: "Generation count", exact: true })).toHaveValue("2");
  await dialog.screenshot({ path: info.outputPath("tnb-provider-api.png"), animations: "disabled" });
  await dialog.getByRole("button", { name: "Extract and preview", exact: true }).click();
  const request = await page.evaluate(() => (window as any).__shardxMock.log.filter((v: any) => v.cmd === "tnbproxy_extract").at(-1).args.request);
  expect(request).toMatchObject({ provider_name: "TNB fixture", kind: "socks5", count: 2, ttl: 180, pre: true });
  expect(request).not.toHaveProperty("password");
});


test("settings provider defaults are shared with the add dialog after reload", async ({ page }) => {
  await openApp(page, { section: "settings" });
  await page.getByRole("tab", { name: "Proxy", exact: true }).click();
  await page.locator("[data-provider-defaults-disclosure] > summary").click();
  const panel = page.locator("[data-provider-defaults]");
  await panel.getByRole("radio", { name: "Allowlisted API", exact: true }).click();
  await openAdvanced(panel);
  const server = panel.getByRole("button", { name: "Extraction server", exact: true });
  await server.click();
  await page.getByRole("combobox", { name: "Extraction server", exact: true }).fill("https://settings.tnbproxy.com:9443");
  await page.getByRole("option", { name: "Use https://settings.tnbproxy.com:9443", exact: true }).click();
  await expect(panel.getByRole("status")).toHaveText("Saved");
  await reloadApp(page);
  await page.getByRole("tab", { name: "Proxy", exact: true }).click();
  await page.locator("[data-provider-defaults-disclosure] > summary").click();
  await openAdvanced(panel);
  await expect(server).toHaveText("https://settings.tnbproxy.com:9443");
  await page.locator("[data-nav='proxies']").click();
  const dialog = await openSource(page, "TNBProxy");
  const batch = dialog.locator("[data-provider-batch='tnb']");
  await openAdvanced(batch);
  await expect(batch.getByRole("button", { name: "Extraction server", exact: true })).toHaveText("https://settings.tnbproxy.com:9443");
});


test("custom provider defaults persist with protocol and separate credentials", async ({ page }) => {
  await openApp(page, { section: "settings" });
  await page.evaluate(async () => {
    const invoke = (window as any).__TAURI_INTERNALS__.invoke;
    const defaults = await invoke("proxy_provider_defaults_get", { legacyCustom: true });
    await invoke("proxy_provider_defaults_save", {
      legacyCustom: true,
      value: { ...defaults, custom_name: "Legacy provider", custom_kind: "http", custom_server: "http://legacy.example.test:8080" },
    });
  });
  await page.getByRole("tab", { name: "Proxy", exact: true }).click();
  await page.locator("[data-provider-defaults-disclosure] > summary").click();
  const panel = page.locator("[data-provider-defaults]");
  await panel.getByRole("tab", { name: "Legacy provider", exact: true }).click();
  const legacyName = panel.getByRole("textbox", { name: "Provider name", exact: true });
  await expect(legacyName).toHaveValue("Legacy provider");
  await legacyName.fill("Legacy renamed");
  await expect(panel.getByRole("tab", { name: "Legacy renamed", exact: true })).toBeVisible();
  await panel.getByRole("tab", { name: "1024Proxy", exact: true }).click();
  await expect(panel.getByRole("textbox", { name: "Provider name", exact: true })).toHaveValue("1024Proxy");
  await panel.getByRole("button", { name: "Add provider", exact: true }).click();
  const newNameInput = panel.getByRole("textbox", { name: "Provider name", exact: true });
  await expect(newNameInput).toHaveValue("");
  await expect(newNameInput).toHaveAttribute("placeholder", "Custom");
  await panel.getByRole("textbox", { name: "Host", exact: true }).fill("proxy.example.test");
  await panel.getByRole("textbox", { name: "Port", exact: true }).fill("8443");
  await expect(panel.getByRole("combobox", { name: "Session type", exact: true })).toBeVisible();
  await expect(panel.getByRole("spinbutton", { name: "Session length (minutes)", exact: true })).toBeVisible();
  const count = panel.getByRole("spinbutton", { name: "Generation count", exact: true });
  await expect(count).toBeDisabled();
  await expect(count).toHaveValue("1");
  await panel.getByRole("combobox", { name: "Proxy protocol", exact: true }).click();
  await page.getByRole("option", { name: "HTTPS", exact: true }).click();
  await panel.getByRole("textbox", { name: "Username", exact: true }).fill("custom-proxy");
  await panel.getByLabel("Password", { exact: true }).fill("custom-proxy-password");
  await expect(panel.getByRole("status")).toHaveText("Saved");
  await panel.getByRole("button", { name: "Add provider", exact: true }).click();
  await panel.getByRole("textbox", { name: "Provider name", exact: true }).fill("Second provider");
  await panel.getByRole("textbox", { name: "Host", exact: true }).fill("second.example.test");
  await panel.getByRole("textbox", { name: "Port", exact: true }).fill("8081");
  await expect(panel.getByRole("status")).toHaveText("Saved");
  await reloadApp(page);
  await page.getByRole("tab", { name: "Proxy", exact: true }).click();
  await page.locator("[data-provider-defaults-disclosure] > summary").click();
  await panel.getByRole("tab", { name: "Custom", exact: true }).click();
  await openAdvanced(panel);
  await expect(panel.getByRole("textbox", { name: "Host", exact: true })).toHaveValue("proxy.example.test");
  await expect(panel.getByRole("textbox", { name: "Port", exact: true })).toHaveValue("8443");
  await expect(panel.getByRole("combobox", { name: "Proxy protocol", exact: true })).toContainText("HTTPS");
  await expect(panel.getByText("Saved", { exact: true })).toHaveCount(0);
  await panel.getByRole("tab", { name: "Second provider", exact: true }).click();
  await openAdvanced(panel);
  await expect(panel.getByRole("textbox", { name: "Host", exact: true })).toHaveValue("second.example.test");
  await expect(panel.getByRole("textbox", { name: "Port", exact: true })).toHaveValue("8081");
  await panel.getByRole("button", { name: "Delete provider", exact: true }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Delete", exact: true }).click();
  await expect(panel.getByRole("tab", { name: "Second provider", exact: true })).toHaveCount(0);
  await expect(panel.getByRole("tab", { name: "Custom", exact: true })).toBeVisible();
  await page.locator("[data-nav='proxies']").click();
  const dialog = await openSource(page, "Custom");
  const batch = dialog.locator("[data-provider-batch]");
  const access = batch.getByRole("group", { name: "Connection method", exact: true });
  await expect(access).toContainText("Username and password");
  await expect(access.getByRole("radio")).toHaveCount(0);
  await openAdvanced(batch);
  await expect(batch.getByRole("textbox", { name: "Host", exact: true })).toHaveValue("proxy.example.test");
  await expect(batch.getByRole("textbox", { name: "Port", exact: true })).toHaveValue("8443");
  await dialog.getByRole("button", { name: "Generate and preview", exact: true }).click();
  await expect(dialog.getByRole("button", { name: "Add 1 proxy", exact: true })).toBeVisible();
  const selected = dialog.getByRole("checkbox", { name: "Select proxy.example.test:8443", exact: true });
  const previewRow = dialog.locator(".import-cols").filter({
    has: page.getByRole("checkbox", { name: "Select proxy.example.test:8443", exact: true }),
  });
  await expect(selected).toBeChecked();
  await expect(previewRow).toContainText("HTTPS");
  await expect(previewRow).toContainText("proxy.example.test:8443, custom-proxy");
  const request = await page.evaluate(() => (window as any).__shardxMock.log.filter((v: any) => v.cmd === "proxy_provider_generate").at(-1).args.request);
  expect(request).toMatchObject({ custom: true, country: "", state: "", city: "", custom_provider_id: expect.any(String) });
});

test("an API-only custom provider previews proxies before saving them", async ({ page }) => {
  await openApp(page, { section: "settings" });
  await page.getByRole("tab", { name: "Proxy", exact: true }).click();
  await page.locator("[data-provider-defaults-disclosure] > summary").click();
  const panel = page.locator("[data-provider-defaults]");
  await panel.getByRole("button", { name: "Add provider", exact: true }).click();
  await expect(panel.locator("[data-provider-panel]")).toBeVisible();
  await panel.getByRole("textbox", { name: "Provider name", exact: true }).fill("API provider");
  await method(panel, "Allowlisted API").click();
  const url = "https://example.test/list?format=txt";
  await panel.getByRole("textbox", { name: "Extraction server", exact: true }).fill(url);
  await panel.getByRole("spinbutton", { name: "Generation count", exact: true }).fill("3");
  await expect(panel.getByRole("status")).toHaveText("Saved");

  await page.locator("[data-nav='proxies']").click();
  const dialog = await openSource(page, "API provider");
  const access = batchForm(dialog).getByRole("group", { name: "Connection method", exact: true });
  await expect(access).toContainText("Allowlisted API");
  await expect(access.getByRole("radio")).toHaveCount(0);
  await openAdvanced(batchForm(dialog));
  const savedLink = batchForm(dialog).getByLabel("Extraction server", { exact: true });
  await expect(savedLink).toHaveValue("");
  await expect(savedLink).toHaveAttribute("placeholder", "Extraction link saved");
  const previewLimit = batchForm(dialog).getByRole("spinbutton", { name: "Generation count", exact: true });
  await expect(previewLimit).toHaveValue("3");
  await previewLimit.fill("2");
  await dialog.getByRole("button", { name: "Extract and preview", exact: true }).click();
  const extraction = await page.evaluate(() => (window as any).__shardxMock.log
    .filter((entry: any) => entry.cmd === "proxy_provider_extract_custom").at(-1).args);
  expect(extraction).toMatchObject({ count: 2 });
  await expect(dialog.getByRole("checkbox", { name: "Select proxy1.example.test:8080" })).toBeChecked();
  await expect(dialog.getByRole("checkbox", { name: "Select proxy2.example.test:8080" })).toBeChecked();
  await expect(dialog.getByText(/api-provider-exit/)).toHaveCount(0);
  const saves = () => page.evaluate(() => (window as any).__shardxMock.log.filter((entry: any) => entry.cmd === "proxy_bulk_save").length);
  expect(await saves()).toBe(0);
  await dialog.getByRole("button", { name: "Add 2 proxies", exact: true }).click();
  await expect(dialog).toBeHidden();
  expect(await saves()).toBe(1);
  await expect(page.getByText("proxy1.example.test:8080", { exact: true }).first()).toBeVisible();
});

test("custom provider extraction returns the requested preview count", async ({ page }) => {
  await openApp(page, { section: "settings" });
  const entries = await page.evaluate(async () => {
    const invoke = (window as any).__TAURI_INTERNALS__.invoke;
    const defaults = await invoke("proxy_provider_defaults_get", { legacyCustom: true });
    await invoke("proxy_provider_defaults_save", {
      legacyCustom: true,
      value: {
        ...defaults,
        custom_name: "Count provider",
        custom_extract_url: "https://example.test/list",
      },
    });
    return invoke("proxy_provider_extract_custom", { count: 3 });
  });
  expect(entries).toHaveLength(3);
  expect(entries.map((entry: any) => entry.host)).toEqual([
    "proxy1.example.test",
    "proxy2.example.test",
    "proxy3.example.test",
  ]);
});

test("incomplete custom provider waits for connection details before auto-saving", async ({ page }) => {
  await openApp(page, { section: "settings" });
  await page.getByRole("tab", { name: "Proxy", exact: true }).click();
  await page.locator("[data-provider-defaults-disclosure] > summary").click();
  const panel = page.locator("[data-provider-defaults]");
  await panel.getByRole("button", { name: "Add provider", exact: true }).click();
  await expect(panel.getByRole("status")).toHaveText("Auto-saves once connection details are entered");
  expect(await page.evaluate(() => ((window as any).__shardxMock.calls.proxy_provider_defaults_save ?? 0))).toBe(0);
});

test("provider save reports a specific invalid-gateway error when port is cleared on a saved SOCKS5 provider", async ({ page }) => {
  await openApp(page, { section: "settings" });
  await page.getByRole("tab", { name: "Proxy", exact: true }).click();
  await page.locator("[data-provider-defaults-disclosure] > summary").click();
  const panel = page.locator("[data-provider-defaults]");
  await panel.getByRole("button", { name: "Add provider", exact: true }).click();
  await expect(panel.locator("[data-provider-panel]")).toBeVisible();
  await panel.getByRole("textbox", { name: "Provider name", exact: true }).fill("Incomplete gateway");
  await panel.getByRole("textbox", { name: "Host", exact: true }).fill("proxy.example.test");
  await panel.getByRole("textbox", { name: "Port", exact: true }).fill("8443");
  await expect(panel.getByRole("status")).toHaveText("Saved");
  await panel.getByRole("textbox", { name: "Port", exact: true }).fill("");
  await expect(panel.getByRole("alert")).toHaveText("Enter a gateway URL that matches the selected proxy protocol, with no API path.");
});

test("provider defaults reset to factory values while preserving credentials, and tab switching does not unmount", async ({ page }) => {
  await openApp(page, { section: "settings" });
  await page.getByRole("tab", { name: "Proxy", exact: true }).click();
  await page.locator("[data-provider-defaults-disclosure] > summary").click();
  const panel = page.locator("[data-provider-defaults]");
  await panel.getByRole("textbox", { name: "Provider name", exact: true }).fill("Edited TNB");
  await panel.getByRole("spinbutton", { name: "Generation count", exact: true }).fill("4");
  await expect(panel.getByRole("status")).toHaveText("Saved");
  await panel.getByRole("tab", { name: "1024Proxy", exact: true }).click();
  await expect(panel.locator("[data-provider-panel='1024proxy']")).toBeVisible();
  await panel.getByRole("tab", { name: "TNBProxy", exact: true }).click();
  await expect(panel.locator("[data-provider-panel='tnbproxy']")).toBeVisible();
  await expect(panel.getByRole("textbox", { name: "Provider name", exact: true })).toHaveValue("Edited TNB");
  await panel.getByRole("button", { name: "Reset to defaults", exact: true }).click();
  await expect(panel.getByRole("status")).toHaveText("Defaults restored");
  await expect(panel.getByRole("textbox", { name: "Provider name", exact: true })).toHaveValue("TNBProxy");
  await expect(panel.getByRole("spinbutton", { name: "Generation count", exact: true })).toHaveValue("10");
});

test("custom proxy entry uses the nested proxy folder selector", async ({ page }) => {
  await openApp(page, { section: "proxies" });
  const dialog = await openSource(page, "Custom (paste proxies)");
  await dialog.getByRole("button", { name: "Enter manually", exact: true }).click();
  await expect(dialog.getByRole("combobox", { name: "Folder", exact: true })).toBeVisible();
  const folder = dialog.getByRole("combobox", { name: "Folder", exact: true });
  await folder.click();
  await page.getByRole("option", { name: "Add folder", exact: true }).click();
  await dialog.getByRole("textbox", { name: "New folder", exact: true }).fill("Residential");
  await dialog.getByRole("button", { name: "Create", exact: true }).click();
  await expect(folder).toContainText("Residential");
});

test("TNB batch saves to the selected folder without changing the saved default", async ({ page }) => {
  await openApp(page, { section: "proxies" });
  let dialog = await openSource(page, "Custom (paste proxies)");
  await dialog.getByRole("button", { name: "Enter manually", exact: true }).click();
  const initialFolder = dialog.getByRole("combobox", { name: "Folder", exact: true });
  await initialFolder.click();
  await page.getByRole("option", { name: "Add folder", exact: true }).click();
  await dialog.getByRole("textbox", { name: "New folder", exact: true }).fill("Residential");
  await dialog.getByRole("button", { name: "Create", exact: true }).click();
  await expect(initialFolder).toContainText("Residential");
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();

  dialog = await openSource(page, "TNBProxy");
  await providerDefaultsDisclosure(dialog).click();
  const panel = dialog.locator("[data-provider-defaults]");
  await method(panel, "Allowlisted API").click();
  const defaultFolder = panel.getByRole("combobox", { name: "Folder", exact: true });
  await defaultFolder.click();
  await page.getByRole("option", { name: "Residential", exact: true }).click();
  await expect(panel.getByRole("status")).toHaveText("Saved");
  await providerDefaultsDisclosure(dialog).click();
  const folder = dialog.getByRole("combobox", { name: "Folder", exact: true });
  await expect(folder).toContainText("Residential");
  await folder.click();
  await page.getByRole("option", { name: "Select", exact: true }).click();
  await batchForm(dialog).getByRole("spinbutton", { name: "Generation count", exact: true }).fill("2");
  await dialog.getByRole("button", { name: "Extract and preview", exact: true }).click();
  await dialog.getByRole("button", { name: "Add 2 proxies", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  const savedFolders = await page.evaluate(() => (window as any).__shardxMock.state.proxies
    .filter((entry: any) => /^tnb-\d+\.proxy\.example$/.test(entry.host))
    .map((entry: any) => entry.folder ?? ""));
  expect(savedFolders).toEqual(["", ""]);

  await reloadApp(page);
  dialog = await openSource(page, "TNBProxy");
  await expect(dialog.getByRole("combobox", { name: "Folder", exact: true })).toContainText("Residential");
  await dialog.getByRole("button", { name: "Extract and preview", exact: true }).click();
  await expect(dialog.getByRole("combobox", { name: "Folder", exact: true })).toContainText("Residential");
});
