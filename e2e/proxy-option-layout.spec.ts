import { expect, test, type Locator, type Page } from "@playwright/test";
import { openApp, waitForIdle } from "./support/app";

type MockProxy = {
  id: string;
  name: string;
  kind: "socks5" | "http" | "https";
  host: string;
  port: number;
  username: string;
  password: string;
  country: string;
  notes: string;
};

type MockSnapshot = {
  ok: boolean;
  latency_ms: number;
  ip: string;
  country_code: string;
  country: string;
  region: string;
  city: string;
  tested_at: string;
};

type MockWindow = {
  __shardxMock: {
    state: {
      proxies: MockProxy[];
      snapshots: Record<string, MockSnapshot[]>;
      profiles: Record<string, { _meta: { id: string; proxy_id: string | null } }>;
      order: string[];
    };
    emit: (event: string, payload?: unknown) => void;
  };
};

async function seedUserScreenshotProxies(page: Page, extraCount = 0) {
  await page.evaluate((extra) => {
    const mock = (window as unknown as MockWindow).__shardxMock;
    const base: MockProxy[] = [
      { id: "px-ar-1", name: "hkdata.adv.tnbproxy.com:4104", kind: "socks5", host: "hkdata.adv.tnbproxy.com", port: 4104, username: "", password: "", country: "AR", notes: "" },
      { id: "px-ar-2", name: "hkdata.adv.tnbproxy.com:4104", kind: "socks5", host: "hkdata.adv.tnbproxy.com", port: 4104, username: "", password: "", country: "AR", notes: "" },
      { id: "px-tr-1", name: "usdata.adv.tnbproxy.com:4104", kind: "socks5", host: "usdata.adv.tnbproxy.com", port: 4104, username: "", password: "", country: "TR", notes: "" },
      { id: "px-jp-used", name: "hkdata.adv.tnbproxy.com:4104", kind: "socks5", host: "hkdata.adv.tnbproxy.com", port: 4104, username: "", password: "", country: "JP", notes: "" },
      { id: "px-us-ip", name: "35.212.223.31:9504", kind: "socks5", host: "35.212.223.31", port: 9504, username: "", password: "", country: "US", notes: "" },
      { id: "px-hk-used", name: "hkdata.adv.tnbproxy.com:4104", kind: "socks5", host: "hkdata.adv.tnbproxy.com", port: 4104, username: "", password: "", country: "HK", notes: "" },
    ];
    for (let i = 0; i < extra; i++) {
      base.push({
        id: `px-bulk-${i}`,
        name: `node-${i}.very-long-residential-gateway.example.com:${10000 + i}`,
        kind: i % 2 === 0 ? "socks5" : "http",
        host: `node-${i}.very-long-residential-gateway.example.com`,
        port: 10000 + i,
        username: "",
        password: "",
        country: ["US", "JP", "DE", "SG", "HK"][i % 5],
        notes: "",
      });
    }
    mock.state.proxies = base;
    mock.state.snapshots = {
      "px-ar-1": [{ ok: true, latency_ms: 45, ip: "198.51.100.1", country_code: "AR", country: "Argentina", region: "Chubut", city: "Rawson", tested_at: "@1788260000" }],
      "px-ar-2": [{ ok: true, latency_ms: 48, ip: "198.51.100.2", country_code: "AR", country: "Argentina", region: "", city: "", tested_at: "@1788260000" }],
      "px-tr-1": [{ ok: true, latency_ms: 52, ip: "198.51.100.3", country_code: "TR", country: "Turkey", region: "Ankara", city: "Ankara", tested_at: "@1788260000" }],
      "px-jp-used": [{ ok: true, latency_ms: 35, ip: "198.51.100.4", country_code: "JP", country: "Japan", region: "Tokyo", city: "Tokyo", tested_at: "@1788260000" }],
      "px-us-ip": [{ ok: true, latency_ms: 60, ip: "35.212.223.31", country_code: "US", country: "United States", region: "Oregon", city: "The Dalles", tested_at: "@1788260000" }],
      "px-hk-used": [{ ok: true, latency_ms: 28, ip: "198.51.100.6", country_code: "HK", country: "Hong Kong", region: "Kowloon", city: "Hong Kong", tested_at: "@1788260000" }],
    };
    const ids = mock.state.order;
    ids.forEach((pid, idx) => {
      const p = mock.state.profiles[pid];
      if (!p) return;
      if (idx < 3) p._meta.proxy_id = "px-jp-used";
      else if (idx < 7) p._meta.proxy_id = "px-hk-used";
      else p._meta.proxy_id = null;
    });
    mock.emit("store-changed", "proxies");
    mock.emit("store-changed", "profiles");
  }, extraCount);
  await waitForIdle(page);
}

async function assertCleanOptionRows(listbox: Locator, minOptions: number) {
  const options = listbox.getByRole("option");
  const count = await options.count();
  expect(count).toBeGreaterThanOrEqual(minOptions);

  const metrics = await listbox.evaluate((el) => {
    const listRect = el.getBoundingClientRect();
    const rows = Array.from(el.querySelectorAll<HTMLElement>("[role='option']")).map((opt) => {
      const r = opt.getBoundingClientRect();
      return {
        text: opt.textContent?.trim() ?? "",
        top: r.top,
        bottom: r.bottom,
        height: r.height,
        scrollWidth: opt.scrollWidth,
        clientWidth: opt.clientWidth,
        scrollHeight: opt.scrollHeight,
        clientHeight: opt.clientHeight,
      };
    });
    return {
      listLeft: listRect.left,
      listRight: listRect.right,
      listTop: listRect.top,
      listBottom: listRect.bottom,
      viewportWidth: window.innerWidth,
      rows,
    };
  });

  expect(metrics.listLeft).toBeGreaterThanOrEqual(0);
  expect(metrics.listRight).toBeLessThanOrEqual(metrics.viewportWidth + 1);

  // Skip optional placeholder row (e.g. "Choose...") when measuring uniform proxy rows.
  const proxyRows = metrics.rows.filter((r) => /SOCKS5|HTTP/i.test(r.text));
  expect(proxyRows.length).toBeGreaterThanOrEqual(minOptions - 1);

  const heights = proxyRows.map((r) => r.height);
  expect(Math.max(...heights) - Math.min(...heights)).toBeLessThanOrEqual(4);

  for (let i = 0; i < metrics.rows.length; i++) {
    const row = metrics.rows[i];
    // Never duplicate host:port when proxy name already equals host:port.
    expect(row.text).not.toMatch(/([a-z0-9.-]+:\d+)\s*\((?:SOCKS5|HTTPS?|HTTP)\s+\1\)/i);
    // No text spilling vertically outside its option slot.
    expect(row.scrollHeight).toBeLessThanOrEqual(row.clientHeight + 2);
    if (i > 0) {
      expect(row.top).toBeGreaterThanOrEqual(metrics.rows[i - 1].bottom - 1);
    }
  }
}

test("Chinese ProxyQuickControl proxy picker aligns usage rows uniformly, deduplicates host:port, fits viewport, and handles nested Escape", async ({ page }, info) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.addInitScript(() => localStorage.setItem("shardx.lang", "zh"));
  await openApp(page, { section: "profiles", theme: "light" });
  await seedUserScreenshotProxies(page);

  await page.getByRole("button", { name: "代理链已关闭" }).click();
  const popover = page.locator("[data-proxy-quick] [role='dialog']");
  await expect(popover).toBeVisible();

  const popoverBox = (await popover.boundingBox())!;
  expect(popoverBox.x).toBeGreaterThanOrEqual(0);
  expect(popoverBox.x + popoverBox.width).toBeLessThanOrEqual(1280);

  await popover.getByRole("combobox", { name: "配置方式" }).click();
  await page.getByRole("option", { name: "选择已保存的代理", exact: true }).click();

  const proxySelect = popover.getByRole("combobox", { name: "第一层代理" });
  await proxySelect.click();

  const listbox = page.getByRole("listbox");
  await expect(listbox).toBeVisible();
  await expect(listbox.getByRole("option", { name: /Tokyo/ })).toContainText("有 3 个配置使用此代理");
  await assertCleanOptionRows(listbox, 6);

  await page.screenshot({ path: info.outputPath("proxy-quick-control-zh-light.png"), animations: "disabled" });

  // First Escape closes only the inner Select dropdown, keeping ProxyQuickControl open.
  await page.keyboard.press("Escape");
  await expect(listbox).toHaveCount(0);
  await expect(popover).toBeVisible();

  // Pick a proxy and verify the closed trigger remains single-line without a scrollbar.
  await proxySelect.click();
  await page.getByRole("option", { name: /Tokyo/ }).click();
  const triggerMetrics = await proxySelect.evaluate((el) => ({
    height: el.getBoundingClientRect().height,
    text: el.textContent?.trim() ?? "",
    overflowX: getComputedStyle(el).overflowX,
  }));
  expect(triggerMetrics.height).toBeLessThanOrEqual(36);
  expect(triggerMetrics.text).not.toMatch(/hkdata\.adv\.tnbproxy\.com:4104.*hkdata\.adv\.tnbproxy\.com:4104/);
  expect(triggerMetrics.overflowX).not.toBe("auto");

  // Second Escape closes ProxyQuickControl itself.
  await page.keyboard.press("Escape");
  await expect(popover).toHaveCount(0);
});

test("Settings > Proxy keeps row label uncrushed and aligns saved-proxy dropdown cleanly in zh at 1024x680", async ({ page }, info) => {
  await page.setViewportSize({ width: 1024, height: 680 });
  await page.addInitScript(() => localStorage.setItem("shardx.lang", "zh"));
  await openApp(page, { section: "settings", theme: "light" });
  await seedUserScreenshotProxies(page);

  await page.getByRole("tab", { name: "代理", exact: true }).click();
  await waitForIdle(page);
  const savedRow = page.locator("[data-setting='proxy-chain-saved-proxy']");
  await savedRow.scrollIntoViewIfNeeded();

  const labelWidth = await savedRow.locator("p").first().evaluate((el) => el.getBoundingClientRect().width);
  expect(labelWidth).toBeGreaterThanOrEqual(180);

  await savedRow.getByRole("combobox").click();
  const listbox = page.getByRole("listbox");
  await expect(listbox).toBeVisible();
  await expect(listbox.getByRole("option")).toHaveCount(7);
  await assertCleanOptionRows(listbox, 6);
  await page.screenshot({ path: info.outputPath("settings-proxy-zh-light.png"), animations: "disabled" });
  expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(1);
});

test("virtualized proxy picker (>100 proxies) keeps uniform 52px rows with zero overlap", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp(page, { section: "settings", theme: "dark" });
  await seedUserScreenshotProxies(page, 110);

  await page.getByRole("tab", { name: "Proxy", exact: true }).click();
  await waitForIdle(page);
  await page.locator("[data-setting='proxy-chain-saved-proxy'] [role='combobox']").click();

  const listbox = page.getByRole("listbox");
  await expect(listbox).toBeVisible();
  await expect.poll(async () => listbox.getByRole("option").count()).toBeGreaterThan(3);
  const rows = await listbox.evaluate((el) => {
    const opts = Array.from(el.querySelectorAll<HTMLElement>("[role='option']")).filter((o) => /SOCKS5|HTTP/i.test(o.textContent ?? ""));
    return opts.map((o) => {
      const r = o.getBoundingClientRect();
      return { top: r.top, bottom: r.bottom, height: r.height, scrollH: o.scrollHeight, clientH: o.clientHeight };
    });
  });
  expect(rows.length).toBeGreaterThan(3);
  for (let i = 0; i < rows.length; i++) {
    expect(rows[i].height).toBeGreaterThanOrEqual(50);
    expect(rows[i].height).toBeLessThanOrEqual(54);
    expect(rows[i].scrollH).toBeLessThanOrEqual(rows[i].clientH + 2);
    if (i > 0) {
      expect(rows[i].top).toBeGreaterThanOrEqual(rows[i - 1].bottom - 1);
    }
  }
});
