import { expect, test, type Page } from "@playwright/test";
import { openApp, reloadApp } from "./support/app";

type Mock = {
  __shardxMock: { calls: Record<string, number>; log: { cmd: string; args: Record<string, unknown> }[]; state: { proxies: { id: string; host: string; kind: string }[] } };
  __shardxMockSlow?: Record<string, number>;
  __shardxMockFailWith?: Record<string, string>;
};
const dialog = (page: Page) => page.getByRole("dialog", { name: "Add proxies", exact: true });
const count = (page: Page, cmd: string) => page.evaluate((key) => (window as unknown as Mock).__shardxMock.calls[key] ?? 0, cmd);
const proxies = (page: Page) => page.evaluate(() => (window as unknown as Mock).__shardxMock.state.proxies);
const request = (page: Page) => page.evaluate(() => (window as unknown as Mock).__shardxMock.log.filter((x) => x.cmd === "tnbproxy_extract").at(-1)?.args.request);
const tnbForm = (page: Page) => dialog(page).locator("[data-tnb-form]");
const server = (page: Page) => tnbForm(page).getByRole("button", { name: "Extraction server" });
const generationCount = (page: Page) => tnbForm(page).getByRole("spinbutton", { name: "Generation count" });
const sessionLength = (page: Page) => tnbForm(page).getByRole("spinbutton", { name: "Session length (minutes)" });
async function openTnb(page: Page) {
  await openApp(page, { section: "proxies", theme: "light" });
  await page.locator("main header").getByRole("button", { name: "Add proxies", exact: true }).click();
  await dialog(page).getByRole("combobox", { name: "Proxy source" }).click();
  await page.getByRole("option", { name: "TNBProxy", exact: true }).click();
}
async function openTnbApi(page: Page) {
  await openTnb(page);
  await tnbForm(page).getByRole("radio", { name: "Allowlisted API", exact: true }).click();
}

test("TNB extracts a preview and saves only selected entries through the existing bulk path", async ({ page }, info) => {
  await openTnbApi(page);
  const d = dialog(page);
  await expect(generationCount(page)).toHaveValue("10");
  await expect(sessionLength(page)).toHaveValue("180");
  await expect(d.getByRole("combobox", { name: "Proxy protocol" })).toContainText("SOCKS5");
  await generationCount(page).fill("2");
  await tnbForm(page).locator("[data-tnb-location='country'] button").click();
  await page.getByRole("combobox", { name: "Search country or code" }).fill("EG");
  await page.getByRole("option", { name: /Egypt/ }).click();
  await tnbForm(page).locator("[data-tnb-location='region'] button").click();
  await page.getByRole("option", { name: "Cairo", exact: true }).click();
  await tnbForm(page).locator("[data-tnb-location='city'] button").click();
  await page.getByRole("option", { name: "Cairo", exact: true }).click();
  await sessionLength(page).fill("20");
  await d.getByRole("button", { name: "Extract and preview" }).click();
  await expect(d.locator("[data-tnb-preview]")).toContainText("Received 2 proxies via Windows system proxy");
  expect(await count(page, "proxy_bulk_save")).toBe(0);
  expect(await proxies(page)).toHaveLength(7);
  expect(await request(page)).toMatchObject({
    server: "http://hkdata.adv.tnbproxy.com:9090", plan_name: "advanced_traffic", count: 2,
    kind: "socks5", geo: "EG_Cairo_Cairo", ttl: 20, pre: false, route: "system",
    use_api_credentials: false, use_proxy_credentials: false,
  });
  await d.getByRole("checkbox", { name: /tnb-2\.proxy\.example/ }).uncheck();
  await d.screenshot({ path: info.outputPath("tnb-preview.png"), animations: "disabled" });
  await d.getByRole("button", { name: "Add 1 proxy", exact: true }).click();
  await expect(d).toBeHidden();
  expect(await count(page, "proxy_bulk_save")).toBe(1);
  expect((await proxies(page)).filter((p) => p.host.startsWith("tnb-"))).toEqual([expect.objectContaining({ host: "tnb-1.proxy.example", kind: "socks5", username: "", password: "" })]);
  await reloadApp(page);
  await expect(page.locator("main [data-proxy-id][role='row']")).toHaveCount(8);
});

test("explicit first-hop extraction keeps fields on failure, has no direct retry, and prevents duplicate requests", async ({ page }) => {
  await openTnbApi(page);
  const d = dialog(page);
  await tnbForm(page).locator("details").filter({ hasText: "Provider options" }).last().locator("summary").click();
  await server(page).click();
  await page.getByRole("option", { name: "usdata.adv.tnbproxy.com:9090" }).click();
  await d.getByRole("combobox", { name: "Extraction route" }).click();
  await page.getByRole("option", { name: "Saved first hop", exact: true }).click();
  await d.getByRole("combobox", { name: "Proxy protocol" }).click();
  await page.getByRole("option", { name: "HTTPS", exact: true }).click();
  await page.evaluate(() => { (window as unknown as Mock).__shardxMockFailWith = { tnbproxy_extract: "tnb_route_failed" }; });
  await d.getByRole("button", { name: "Extract and preview" }).click();
  await expect(d.getByRole("alert")).toContainText("no direct retry was made");
  await expect(server(page)).toHaveText("usdata.adv.tnbproxy.com:9090");
  expect(await count(page, "tnbproxy_extract")).toBe(1);
  expect(await count(page, "proxy_bulk_save")).toBe(0);
  await page.evaluate(() => { (window as unknown as Mock).__shardxMockSlow = { tnbproxy_extract: 1800 }; });
  await d.getByRole("button", { name: "Extract and preview" }).click();
  await expect(d.getByRole("button", { name: "Extract and preview" })).toBeDisabled();
  await expect(d.getByRole("button", { name: "Cancel", exact: true })).toBeDisabled();
  await expect(server(page)).toBeDisabled();
  await expect(d.locator("[data-tnb-preview]")).toContainText("Saved first hop");
  expect(await count(page, "tnbproxy_extract")).toBe(2);
  expect(await request(page)).toMatchObject({
    route: "first_hop", kind: "https", plan_name: "advanced_traffic", server: "http://usdata.adv.tnbproxy.com:9090",
  });
  expect(await proxies(page)).toHaveLength(7);
  await d.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(d).toBeHidden();
  expect(await count(page, "proxy_bulk_save")).toBe(0);
});

test("invalid inputs do not extract and early rotation applies only to a sticky session", async ({ page }) => {
  await openTnbApi(page);
  const d = dialog(page);
  const extract = d.getByRole("button", { name: "Extract and preview" });
  await generationCount(page).fill("1001");
  await expect(extract).toBeDisabled();
  expect(await count(page, "tnbproxy_extract")).toBe(0);
  await generationCount(page).fill("1");
  await sessionLength(page).fill("181");
  await expect(extract).toBeDisabled();
  expect(await count(page, "tnbproxy_extract")).toBe(0);
  await sessionLength(page).fill("25");
  await tnbForm(page).locator("details").last().locator("summary").click();
  const selectServer = async (value: string) => {
    await server(page).click();
    await page.getByRole("combobox", { name: "Extraction server" }).fill(value);
    await page.getByRole("option", { name: `Use ${value}`, exact: true }).click();
  };
  await selectServer("http://user:pass@proxy.example:9090/path");
  await extract.click();
  await expect(d.getByRole("alert")).toBeVisible();
  expect(await count(page, "tnbproxy_extract")).toBe(0);
  await selectServer("https://synthetic.tnb.example:9090");
  const yes = d.getByRole("radio", { name: "Yes", exact: true });
  await yes.click();
  await expect(yes).toBeChecked();
  await extract.click();
  await expect(d.locator("[data-tnb-preview]")).toBeVisible();
  expect(await request(page)).toMatchObject({ server: "https://synthetic.tnb.example:9090", ttl: 25, pre: true });
  await d.getByRole("button", { name: "Back", exact: true }).click();
  await d.getByRole("combobox", { name: "Session type" }).click();
  await page.getByRole("option", { name: "Rotate IP", exact: true }).click();
  await expect(sessionLength(page)).toBeDisabled();
  await expect(yes).toBeDisabled();
  await extract.click();
  await expect(d.locator("[data-tnb-preview]")).toBeVisible();
  expect(await request(page)).toMatchObject({ ttl: 0, pre: false });
});

test("a failed save retains the preview; going back retains the extraction inputs", async ({ page }) => {
  await openTnbApi(page);
  const d = dialog(page);
  await generationCount(page).fill("2");
  await d.getByRole("button", { name: "Extract and preview" }).click();
  await expect(d.locator("[data-tnb-preview]")).toBeVisible();
  await page.evaluate(() => { (window as unknown as Mock).__shardxMockFailWith = { proxy_bulk_save: "Synthetic save failure" }; });
  await d.getByRole("button", { name: "Add 2 proxies", exact: true }).click();
  await expect(d.getByRole("button", { name: "Add 2 proxies", exact: true })).toBeEnabled();
  await expect(d.locator("[data-tnb-preview]")).toBeVisible();
  expect(await proxies(page)).toHaveLength(7);
  await d.getByRole("button", { name: "Back", exact: true }).click();
  await expect(generationCount(page)).toHaveValue("2");
  await d.getByText("Provider options", { exact: true }).click();
  await expect(server(page)).toHaveText("hkdata.adv.tnbproxy.com:9090");
});

test("TNB switches between the account gateway and an allowlisted API without mixing credentials", async ({ page }) => {
  await openTnb(page);
  const d = dialog(page);
  const tnbOptions = d.locator("[data-tnb-form]");
  const account = tnbOptions.getByRole("radio", { name: "Username and password", exact: true });
  const api = tnbOptions.getByRole("radio", { name: "Allowlisted API", exact: true });
  await expect(account).toBeChecked();
  await expect(api).not.toBeChecked();
  await page.evaluate(async () => {
    const { invoke } = (window as any).__TAURI_INTERNALS__;
    const defaults = await invoke("proxy_provider_defaults_get", { tnb: true });
    await invoke("proxy_provider_defaults_save", {
      tnb: true,
      value: {
        ...defaults, tnb_proxy_username: "gateway-fixture", tnb_proxy_password: "synthetic-gateway-password",
        tnb_api_username: "api-fixture", tnb_api_password: "synthetic-api-password",
      },
    });
  });
  await d.getByRole("button", { name: "Cancel", exact: true }).click();
  await page.locator("main header").getByRole("button", { name: "Add proxies", exact: true }).click();
  await d.getByRole("combobox", { name: "Proxy source" }).click();
  await page.getByRole("option", { name: "TNBProxy", exact: true }).click();
  await account.click();
  await expect(account).toBeChecked();
  await expect(generationCount(page)).toBeEnabled();
  await generationCount(page).fill("2");
  await sessionLength(page).fill("60");
  await tnbOptions.getByRole("radio", { name: "Yes", exact: true }).click();
  await tnbOptions.locator("[data-tnb-location='country'] button").click();
  await page.getByRole("combobox", { name: "Search country or code" }).fill("EG");
  await page.getByRole("option", { name: /Egypt/ }).click();
  await tnbOptions.locator("[data-tnb-location='region'] button").click();
  await page.getByRole("option", { name: "Cairo", exact: true }).click();
  await tnbOptions.locator("[data-tnb-location='city'] button").click();
  await page.getByRole("option", { name: "Cairo", exact: true }).click();
  await tnbOptions.getByText("Provider options", { exact: true }).click();
  await tnbOptions.getByRole("button", { name: "Host", exact: true }).click();
  await page.getByRole("option", { name: /usdata\.adv\.tnbproxy\.com/ }).click();
  await expect(tnbOptions.getByRole("textbox", { name: "Username", exact: true })).toHaveValue("gateway-fixture");
  await expect(tnbOptions.getByLabel("Password", { exact: true })).toHaveValue("");
  await d.getByRole("combobox", { name: "Extraction route", exact: true }).click();
  await page.getByRole("option", { name: "Saved first hop", exact: true }).click();
  await d.getByRole("combobox", { name: "First-hop proxy", exact: true }).click();
  await page.getByRole("option", { name: /Frankfurt/ }).click();
  await d.getByRole("button", { name: "Generate and preview" }).click();
  await expect(d.getByRole("button", { name: "Add 2 proxies", exact: true })).toBeVisible();
  await expect(d.locator("[data-preview-latency]")).toHaveCount(2);
  await expect.poll(async () => page.evaluate(() => (window as any).__shardxMockTests?.at(-1))).toMatchObject({
    host: "usdata.adv.tnbproxy.com",
    routeOverride: { route: "first_hop" },
  });
  await d.getByRole("button", { name: "Test all", exact: true }).click();
  await expect(d.locator("[data-preview-latency]")).toHaveCount(2);
  const accountRequest = await page.evaluate(() => (window as unknown as Mock).__shardxMock.log
    .find(({ cmd }) => cmd === "proxy_provider_generate_many")?.args);
  expect(accountRequest).toMatchObject({
    request: { country: "EG", state: "Cairo", city: "Cairo", session_type: "sticky", session_minutes: 60, count: 2 },
    tnbAccount: { gateway: "usdata.adv.tnbproxy.com:4104", early_rotation: true },
  });
  expect(await count(page, "tnbproxy_extract")).toBe(0);

  await d.getByRole("button", { name: "Back", exact: true }).click();
  await api.click();
  await expect(api).toBeChecked();
  await expect(generationCount(page)).toBeEnabled();
  await d.getByRole("button", { name: "Extract and preview" }).click();
  await expect(d.locator("[data-tnb-preview]")).toBeVisible();
  expect(await count(page, "proxy_provider_generate_many")).toBe(1);
  expect(await count(page, "tnbproxy_extract")).toBe(1);
  expect(await request(page)).toMatchObject({ use_api_credentials: false, use_proxy_credentials: false });
});

test("TNB account shortcut opens provider defaults directly on account credentials", async ({ page }) => {
  await openTnb(page);
  const d = dialog(page);
  const tnbOptions = d.locator("[data-tnb-form]");
  await tnbOptions.getByRole("radio", { name: "Username and password", exact: true }).click();
  await expect(d.getByRole("button", { name: "Generate and preview", exact: true })).toBeDisabled();
  await tnbOptions.getByRole("button", { name: "Provider defaults", exact: true }).click();
  const panel = d.locator("[data-provider-defaults]");
  await expect(panel.getByRole("radio", { name: "Username and password", exact: true })).toBeChecked();
  const userInput = panel.getByRole("textbox", { name: "Username", exact: true });
  const passInput = panel.getByLabel("Password", { exact: true });
  await expect(userInput).toBeVisible();
  await userInput.fill("tnb-live-fixture");
  await passInput.fill("tnb-live-secret");
  await expect(panel.getByRole("status")).toHaveText("Saved");
  await expect(d.getByRole("button", { name: "Generate and preview", exact: true })).toBeEnabled();
  await d.getByRole("button", { name: "Generate and preview", exact: true }).click();
  await expect(d.getByRole("button", { name: "Add 10 proxies", exact: true })).toBeVisible();
  await expect(d.locator("[data-preview-latency]").first()).toBeVisible();
});

test("the custom source still previews pasted proxies and never calls TNB", async ({ page }) => {
  await openApp(page, { section: "proxies" });
  await page.locator("[data-tour='add-proxy']").click();
  const d = dialog(page);
  await expect(d.getByRole("combobox", { name: "Proxy source" })).toContainText("Custom (paste proxies)");
  await d.locator("textarea").fill("192.0.2.10:1080:synthetic:password");
  await d.getByRole("button", { name: "Preview", exact: true }).click();
  await expect(d.getByRole("button", { name: "Add 1 proxy", exact: true })).toBeVisible();
  await expect(d.getByRole("textbox", { name: "Host", exact: true })).toHaveValue("192.0.2.10");
  await expect(d.getByRole("textbox", { name: "Port", exact: true })).toHaveValue("1080");
  await expect(d.getByRole("textbox", { name: "Username", exact: true })).toHaveValue("synthetic");
  await expect(d.getByLabel("Password", { exact: true })).toHaveValue("password");
  await d.getByRole("textbox", { name: "Name", exact: true }).fill("Edited proxy");
  await d.getByRole("button", { name: "Add 1 proxy", exact: true }).click();
  await expect(d).toBeHidden();
  expect(await proxies(page)).toEqual(expect.arrayContaining([expect.objectContaining({ name: "Edited proxy", host: "192.0.2.10", port: 1080 })]));
  expect(await count(page, "tnbproxy_extract")).toBe(0);
  expect(await count(page, "proxy_bulk_parse")).toBe(1);
});

test("custom proxy fields save a manual proxy and default its name to host and port", async ({ page }) => {
  await openApp(page, { section: "proxies" });
  await page.locator("[data-tour='add-proxy']").click();
  const d = dialog(page);
  await d.getByRole("button", { name: "Enter manually", exact: true }).click();
  const add = d.getByRole("button", { name: "Add 1 proxy", exact: true });
  await expect(add).toBeDisabled();
  await d.getByRole("textbox", { name: "Host", exact: true }).fill("proxy.example.test");
  await d.getByRole("textbox", { name: "Port", exact: true }).fill("8443");
  await add.click();
  await expect(d).toBeHidden();
  expect(await proxies(page)).toEqual(expect.arrayContaining([
    expect.objectContaining({ name: "proxy.example.test:8443", host: "proxy.example.test", port: 8443 }),
  ]));
});

test("pasting previews the complete input and respects the selected range", async ({ page }) => {
  await openApp(page, { section: "proxies" });
  await page.locator("[data-tour='add-proxy']").click();
  const d = dialog(page);
  const input = d.locator("textarea");
  await input.fill("192.0.2.10:1080\nreplace this");
  await input.evaluate((el: HTMLTextAreaElement) => {
    el.setSelectionRange(el.value.indexOf("\n") + 1, el.value.length);
    const clipboardData = new DataTransfer();
    clipboardData.setData("text/plain", "https://192.0.2.20:8443");
    el.dispatchEvent(new ClipboardEvent("paste", { clipboardData, bubbles: true, cancelable: true }));
  });
  await expect(d.getByRole("button", { name: "Add 2 proxies", exact: true })).toBeVisible();
  await expect(d.getByText("192.0.2.10", { exact: false })).toBeVisible();
  await expect(d.getByText("192.0.2.20", { exact: false })).toBeVisible();
  expect(await count(page, "proxy_bulk_parse")).toBe(1);
});

for (const lang of ["en", "zh", "ru"]) {
  test(`TNB form fits the minimum window in ${lang}`, async ({ page }, info) => {
    await page.setViewportSize({ width: 1024, height: 680 });
    await page.addInitScript((language) => localStorage.setItem("shardx.lang", language), lang);
    await openApp(page, { section: "proxies", theme: "light" });
    await page.locator("[data-tour='add-proxy']").click();
    const d = page.getByRole("dialog");
    await d.getByRole("combobox").first().click();
    await page.getByRole("option", { name: "TNBProxy", exact: true }).click();
    const form = d.locator("[data-tnb-form]");
    await expect(form).toBeVisible();
    expect(await form.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(1);
    await d.screenshot({ path: info.outputPath(`tnb-${lang}-compact.png`), animations: "disabled" });
  });
}
