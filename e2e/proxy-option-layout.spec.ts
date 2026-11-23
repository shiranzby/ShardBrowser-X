import { expect, test } from "@playwright/test";
import { openApp, openEditForm, reloadApp } from "./support/app";

test.use({ viewport: { width: 420, height: 720 } });

test("long proxy choices stay inside a narrow viewport and keep their details", async ({ page }) => {
  await openApp(page);
  await page.evaluate(() => {
    const mock = (window as unknown as {
      __shardxMock: { state: { proxies: any[] }; save: () => void };
    }).__shardxMock;
    const base = mock.state.proxies[0];
    mock.state.proxies.push({
      ...base,
      id: "px-long-layout",
      name: "Long residential provider session for California San Francisco",
      host: "very-long-residential-gateway-name.example-provider.test",
      port: 4104,
      country: "US",
      provider_options: { state: "California", city: "San Francisco" },
    });
    mock.save();
  });
  await reloadApp(page);

  const form = await openEditForm(page, "Sandbox", "Proxy");
  await form.locator("[data-property='proxy'] button").click();
  const picker = page.getByRole("dialog", { name: "Proxy", exact: true });
  await picker.getByRole("combobox", { name: "Proxy", exact: true }).fill("Long residential");
  const option = page.getByRole("option", { name: /Long residential provider session/ });
  await expect(option).toBeVisible();
  await expect(option).toContainText("US");
  await expect(option).toContainText("very-long-residential-gateway-name.example-provider.test:4104");
  const panel = await picker.boundingBox();
  const row = await option.boundingBox();
  expect(panel).not.toBeNull();
  expect(row).not.toBeNull();
  expect(panel!.x).toBeGreaterThanOrEqual(0);
  expect(panel!.x + panel!.width).toBeLessThanOrEqual(420);
  expect(row!.height).toBeGreaterThan(30);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});
