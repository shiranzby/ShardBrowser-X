import { expect, test, type Page } from "@playwright/test";
import { appModule, openApp } from "./support/app";

const clipboard = (page: Page) => page.evaluate(() =>
  (window as { __shardxMockClipboard?: string }).__shardxMockClipboard ?? "",
);

async function exportFixture(page: Page) {
  await openApp(page, { section: "proxies" });
  await appModule(page, "/src/entities/proxy/index.ts", "__proxyExport");
  await page.evaluate(() => {
    const proxy = (window as unknown as {
      __proxyExport: { useProxy: { setState(value: { proxies: unknown[] }): void; getState(): {
        bulkExport(ids: string[]): Promise<void>;
      } } };
    }).__proxyExport.useProxy.getState();
    (window as unknown as { __proxyExport: { useProxy: { setState(value: { proxies: unknown[] }): void } } }).__proxyExport.useProxy.setState({ proxies: [{
      id: "export-safety-fixture", name: "Synthetic export", kind: "socks5",
      host: "relay.example.invalid", port: 1080,
      username: "fixture-account", password: "fixture-secret",
      country: "", notes: "",
    }] });
    // Resolve through the real confirmation UI, as the list command does.
    void proxy.bulkExport(["export-safety-fixture"]);
  });
  await expect(page.getByRole("dialog", { name: "Export proxies" })).toBeVisible();
}

test("proxy export defaults to addresses without login credentials", async ({ page }) => {
  await exportFixture(page);
  const dialog = page.getByRole("dialog", { name: "Export proxies" });
  await dialog.getByRole("button", { name: "Copy addresses only", exact: true }).click();
  await expect.poll(() => clipboard(page)).toBe("socks5://relay.example.invalid:1080  # Synthetic export");
  expect(await clipboard(page)).not.toContain("fixture-account");
  expect(await clipboard(page)).not.toContain("fixture-secret");
});

test("explicit credential export expires after a minute", async ({ page }) => {
  await exportFixture(page);
  await page.clock.install();
  await page.getByRole("dialog", { name: "Export proxies" })
    .getByRole("button", { name: "Copy with credentials", exact: true }).click();
  await expect.poll(() => clipboard(page)).toBe("socks5://fixture-account:fixture-secret@relay.example.invalid:1080  # Synthetic export");
  await page.clock.fastForward(60_001);
  await expect.poll(() => clipboard(page)).toBe("");
});

test("Hysteria 2 IPv6 export preserves options, redacts obfs-password by default, and brackets IPv6 hosts", async ({ page }) => {
  await openApp(page, { section: "proxies" });
  await appModule(page, "/src/entities/proxy/index.ts", "__proxyExportHy2");
  await page.evaluate(() => {
    const mod = (window as unknown as {
      __proxyExportHy2: {
        HY2_OPT: { sni: string; insecure: string; obfs: string; obfsPassword: string };
        useProxy: { setState(v: { proxies: unknown[] }): void; getState(): { bulkExport(ids: string[]): Promise<void> } };
      };
    }).__proxyExportHy2;
    mod.useProxy.setState({
      proxies: [{
        id: "hy2-export-v6", name: "SG HY2 v6", kind: "hy2",
        host: "2001:db8::5", port: 9501,
        username: "", password: "hy2-auth-secret",
        provider_options: {
          [mod.HY2_OPT.sni]: "www.apple.com",
          [mod.HY2_OPT.insecure]: "true",
          [mod.HY2_OPT.obfs]: "salamander",
          [mod.HY2_OPT.obfsPassword]: "sal-obfs-secret",
        },
        country: "", notes: "",
      }],
    });
    void mod.useProxy.getState().bulkExport(["hy2-export-v6"]);
  });

  const dialog = page.getByRole("dialog", { name: "Export proxies" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Copy addresses only", exact: true }).click();
  await expect.poll(() => clipboard(page)).toBe(
    "hy2://[2001:db8::5]:9501/?sni=www.apple.com&insecure=1&obfs=salamander  # SG HY2 v6",
  );
  expect(await clipboard(page)).not.toContain("hy2-auth-secret");
  expect(await clipboard(page)).not.toContain("sal-obfs-secret");

  await page.clock.install();
  await page.evaluate(() => {
    const mod = (window as unknown as { __proxyExportHy2: { useProxy: { getState(): { bulkExport(ids: string[]): Promise<void> } } } }).__proxyExportHy2;
    void mod.useProxy.getState().bulkExport(["hy2-export-v6"]);
  });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Copy with credentials", exact: true }).click();
  await expect.poll(() => clipboard(page)).toBe(
    "hy2://hy2-auth-secret@[2001:db8::5]:9501/?sni=www.apple.com&insecure=1&obfs=salamander&obfs-password=sal-obfs-secret  # SG HY2 v6",
  );
  await page.clock.fastForward(60_001);
  await expect.poll(() => clipboard(page)).toBe("");
});
