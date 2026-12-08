import { expect, test } from "@playwright/test";
import { appModule, openApp } from "./support/app";

test("explicit system and first-hop-only routes are displayed and filtered as proxied", async ({ page }, info) => {
  await openApp(page, { theme: "light" });
  await appModule(page, "/src/entities/profile/lib/useProfile.tsx", "profiles");
  await appModule(page, "/src/entities/profile/lib/listing.ts", "listing");
  await appModule(page, "/src/entities/signals/signals.ts", "signals");
  const result = await page.evaluate(() => {
    const w = window as any;
    const store = w.profiles.useProfile;
    const base = store.getState().profiles[0];
    const proxies = store.getState().proxies;
    const chosen = proxies[0];
    const rows = [
      { ...base, id: "route-system", name: "System route", proxy_id: chosen.id, proxy_route: { mode: "system" } },
      { ...base, id: "route-first-only", name: "First hop only", proxy_id: "stale-retained-binding", proxy_route: { mode: "chain", first: { mode: "proxy", proxy_id: chosen.id }, second: { mode: "direct" } } },
      { ...base, id: "route-real-ip", name: "Explicit real IP", proxy_id: chosen.id, proxy_route: { mode: "direct" } },
    ];
    store.setState({ profiles: rows });
    const filter = (proxy: string) => rows.filter(w.listing.makeProfileFilter(proxies, "", "all", { ...w.listing.emptyFilters(), proxy }, {}, () => [], Date.now())).map(p => p.id);
    const signals = w.signals.computeSignals({ profiles: rows, scopeIds: new Set(rows.map(p => p.id)), proxies, running: {}, snapshots: {}, locales: {}, startFailed: {}, failReasons: {}, plans: [], now: Date.now() });
    return { proxied: filter("bound"), direct: filter("direct"), missing: rows.map(p => w.listing.proxyMissing(p, proxies)), leak: signals.find((s: any) => s.kind === "locationLeak")?.ids, firstName: chosen.name || `${chosen.host}:${chosen.port}` };
  });
  expect(result.proxied).toEqual(["route-system", "route-first-only"]);
  expect(result.direct).toEqual(["route-real-ip"]);
  expect(result.missing).toEqual([false, false, false]);
  expect(result.leak).toEqual(["route-real-ip"]);
  await expect(page.locator("[data-profile-id='route-system'] [data-cell='proxy']")).toContainText("System proxy");
  await expect(page.locator("[data-profile-id='route-first-only'] [data-cell='proxy']")).toContainText(result.firstName);
  await expect(page.locator("[data-profile-id='route-real-ip'] [data-cell='proxy']")).toContainText("Real IP, direct connection");
  await page.screenshot({ path: info.outputPath("route-list-light.png"), fullPage: true });
});

test("computeSignals reports missing route hops, HTTP->HY2 chain errors, and failing entry hops", async ({ page }) => {
  await openApp(page, { theme: "light" });
  await appModule(page, "/src/entities/profile/lib/useProfile.tsx", "profiles");
  await appModule(page, "/src/entities/signals/signals.ts", "signals");
  const out = await page.evaluate(() => {
    const w = window as any;
    const baseProfile = w.profiles.useProfile.getState().profiles[0];
    const baseProxy = w.profiles.useProfile.getState().proxies[0];
    const proxies = [
      { ...baseProxy, id: "px-http", kind: "http", name: "HTTP First" },
      { ...baseProxy, id: "px-hy2", kind: "hy2", name: "HY2 Exit" },
      { ...baseProxy, id: "px-s5-bad", kind: "socks5", name: "Failing SOCKS5" },
    ];
    const rows = [
      { ...baseProfile, id: "r-missing", name: "Broken First", proxy_id: "px-hy2", proxy_route: { mode: "chain", first: { mode: "proxy", proxy_id: "deleted" }, second: { mode: "proxy" } } },
      { ...baseProfile, id: "r-incompat", name: "Bad HY2 Chain", proxy_id: "px-hy2", proxy_route: { mode: "chain", first: { mode: "proxy", proxy_id: "px-http" }, second: { mode: "proxy" } } },
      { ...baseProfile, id: "r-entry-fail", name: "Down Entry", proxy_id: "px-hy2", proxy_route: { mode: "chain", first: { mode: "proxy", proxy_id: "px-s5-bad" }, second: { mode: "proxy" } } },
    ];
    const snapshots = {
      "px-s5-bad": {
        first_seen: "2026-12-08T00:00:00Z", last_seen: "2026-12-08T10:00:00Z",
        country_code: "", tcp_ms: null, tls_ms: null, geo_ms: null, geo_error: "connection refused",
        ip: null, country: null, region: null, city: null, timezone: null,
      },
    };
    const sigs = w.signals.computeSignals({
      profiles: rows, scopeIds: new Set(rows.map((r) => r.id)), proxies, snapshots,
      locales: {}, startFailed: {}, failReasons: {}, plans: [], running: {}, now: Date.now(),
    });
    return sigs.find((s: any) => s.kind === "failedToday");
  });
  expect(out).toBeTruthy();
  expect(out.ids).toEqual(["r-missing", "r-incompat", "r-entry-fail"]);
  expect(out.detail.routes).toEqual([
    { id: "r-missing", name: "Broken First", issue: "missingProxy" },
    { id: "r-incompat", name: "Bad HY2 Chain", issue: "hy2RequiresUdp" },
  ]);
  expect(out.detail.proxies.map((p: any) => p.id)).toEqual(["px-s5-bad"]);
});

test("Overview route-error Edit profile action opens the profile form directly on Proxy tab", async ({ page }) => {
  await openApp(page, { theme: "light" });
  await page.evaluate(() => {
    const m = (window as any).__shardxMock;
    const stored = m.state.profiles["a78a0eea"];
    m.state.profiles["a78a0eea"] = {
      ...stored,
      name: "Broken Route Profile",
      _meta: { ...stored._meta, proxy_id: "missing-exit", proxy_route: { mode: "proxy" } },
    };
    m.save();
    m.emit("store-changed", "profiles");
  });
  const card = page.locator("[data-problem-card='failedToday']");
  await expect(card).toContainText("Broken Route Profile references a deleted proxy in its route");
  await card.getByRole("button", { name: "Edit profile", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: /Edit Broken Route Profile/ });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("tab", { name: /^Proxy/, selected: true })).toBeVisible();
});
