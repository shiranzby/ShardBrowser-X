import { expect, test, type Page } from "@playwright/test";
import { openApp } from "./support/app";
import { commits, countCommits } from "./support/perf";
import type { RunState, SequentialState, WorkerState } from "../src/entities/automation";
import type { MockState } from "../src/dev/mock/fixtures";

// PERF-23: the always-on-top panels draw only when what they show changed,
// and the fleet monitor asks less often while nothing runs.
const calls = (page: Page, cmd: string) =>
  page.evaluate((c) => (window as unknown as { __shardxMock: { calls: Record<string, number> } }).__shardxMock.calls[c] ?? 0, cmd);

for (const [name, hash] of [["fleet monitor", "#/?fleet=1"], ["sync panel", "#/?syncPanel=g1"], ["helper panel", "#/?helperPanel=f62a9d43"]] as const) {
  test(`an idle ${name} does not draw again`, async ({ page }) => {
    if (name === "fleet monitor") {
      await page.addInitScript(() => { Object.assign(window, { __shardxMockEmpty: true }); });
    }
    await countCommits(page);
    await openApp(page, { hash, idle: false });
    await page.waitForTimeout(1500);
    const settled = await commits(page);
    await page.waitForTimeout(3000);
    expect(await commits(page)).toBe(settled);
  });
}

test("the fleet monitor asks every 3 s while no run is going", async ({ page }) => {
  await page.addInitScript(() => { Object.assign(window, { __shardxMockEmpty: true }); });
  await openApp(page, { hash: "#/?fleet=1", idle: false });
  await expect(page.getByText("Nothing is running.", { exact: true })).toBeVisible();
  const first = await calls(page, "automation_fleet");
  await page.waitForTimeout(6200);
  const next = await calls(page, "automation_fleet");
  expect(next - first).toBeGreaterThan(0);
  expect(next - first).toBeLessThanOrEqual(3);
  expect(await calls(page, "process_list")).toBe(next);
  expect(await calls(page, "profile_list")).toBe(0);
});

type FleetMock = {
  __TAURI_INTERNALS__: { invoke: (cmd: string, ...rest: unknown[]) => Promise<unknown> };
  __shardxMock: { state: MockState; log: { cmd: string; args: Record<string, unknown> }[] };
};

test("Fleet replaces the previous space while its last refresh is pending", async ({ page }) => {
  const priorRun: RunState = {
    project_id: "old-space", project_name: "Previous project", started_at: 1,
    running: true, workers: [], log: [],
  };
  type SwitchingMock = FleetMock & {
    __shardxMock: { emit: (event: string, payload: unknown) => void };
    switched?: boolean;
    finishOldRead?: () => void;
  };
  await page.addInitScript(() => { Object.assign(window, { __shardxMockEmpty: true }); });
  await openApp(page, { hash: "#/?fleet=1", idle: false });
  const empty = page.getByText("Nothing is running.", { exact: true });
  await expect(empty).toBeVisible();
  await page.evaluate((priorRun) => {
    const w = window as unknown as SwitchingMock;
    const invoke = w.__TAURI_INTERNALS__.invoke.bind(w.__TAURI_INTERNALS__);
    let first = true;
    w.__TAURI_INTERNALS__.invoke = (cmd, ...rest) => {
      if (cmd !== "automation_fleet") return invoke(cmd, ...rest);
      if (w.switched) return Promise.resolve([]);
      if (first) {
        first = false;
        return Promise.resolve([priorRun]);
      }
      return new Promise((resolve) => { w.finishOldRead = () => resolve([priorRun]); });
    };
  }, priorRun);

  await expect(page.getByText("Previous project", { exact: true })).toBeVisible();
  await expect.poll(() => page.evaluate(() => Boolean((window as unknown as SwitchingMock).finishOldRead))).toBe(true);
  await page.evaluate(() => {
    const w = window as unknown as SwitchingMock;
    w.switched = true;
    w.__shardxMock.emit("space-changed", { kind: "team", team_id: "next-space" });
  });
  await expect(empty).toBeVisible();
  await page.evaluate(() => (window as unknown as SwitchingMock).finishOldRead?.());
  await expect(empty).toBeVisible();
});

test("Fleet can focus a manually started profile and lists it once when a task takes it", async ({ page }) => {
  const profileId = "f62a9d43";
  const run: RunState = {
    project_id: "fleet-test",
    project_name: "Fleet test",
    started_at: 1,
    running: true,
    workers: [{ profile_id: profileId, profile_name: "Sandbox", pass: 1, step: 1, steps_total: 3, status: "running", note: "" }],
    log: [],
  };
  type ManualMock = FleetMock & { fleetRuns?: RunState[] };
  await openApp(page, { hash: "#/?fleet=1", idle: false });
  await page.evaluate((id) => {
    const w = window as unknown as ManualMock;
    w.__shardxMock.state.running = { [id]: { pid: 12042, started: Date.now() } };
    const invoke = w.__TAURI_INTERNALS__.invoke.bind(w.__TAURI_INTERNALS__);
    w.__TAURI_INTERNALS__.invoke = (cmd, ...rest) =>
      cmd === "automation_fleet" ? Promise.resolve(w.fleetRuns ?? []) : invoke(cmd, ...rest);
  }, profileId);

  const manual = page.getByRole("region", { name: "Other running profiles" });
  const showWindow = page.getByRole("button", { name: "Show the window of Sandbox" });
  await manual.getByRole("button", { name: "Show the window of Sandbox" }).click();
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as FleetMock).__shardxMock.log
      .filter(({ cmd }) => cmd === "profile_focus_window").map(({ args }) => args),
  )).toEqual([{ profileId }]);

  await page.evaluate((run) => { (window as unknown as ManualMock).fleetRuns = [run]; }, run);
  await expect(page.getByText("Fleet test", { exact: true })).toBeVisible();
  await expect(manual).toHaveCount(0);
  await expect(showWindow).toBeVisible();

  await page.evaluate((id) => {
    const w = window as unknown as ManualMock;
    delete w.__shardxMock.state.running[id];
    w.fleetRuns = [];
  }, profileId);
  await expect(page.getByText("Nothing is running.", { exact: true })).toBeVisible();
  await expect(showWindow).toHaveCount(0);
});

test("Fleet shows the browser window only for a worker with a running session", async ({ page }) => {
  const sandboxId = "f62a9d43";
  const worker = (profile_id: string, profile_name: string): WorkerState =>
    ({ profile_id, profile_name, pass: 1, step: 1, steps_total: 3, status: "running", note: "" });
  const run: RunState = {
    project_id: "fleet-test",
    project_name: "Fleet test",
    started_at: 1,
    running: true,
    workers: [worker(sandboxId, "Sandbox"), worker("aed41005", "Etsy craft shop")],
    log: [],
  };
  await openApp(page, { hash: "#/?fleet=1", idle: false });
  await page.evaluate(({ run, sandboxId }) => {
    const w = window as unknown as FleetMock;
    w.__shardxMock.state.running[sandboxId] = { pid: 12042, started: Date.now() };
    const invoke = w.__TAURI_INTERNALS__.invoke.bind(w.__TAURI_INTERNALS__);
    w.__TAURI_INTERNALS__.invoke = (cmd, ...rest) =>
      cmd === "automation_fleet" ? Promise.resolve([run]) : invoke(cmd, ...rest);
  }, { run, sandboxId });

  const showWindow = page.getByRole("button", { name: "Show the window of Sandbox" });
  await expect(showWindow).toBeVisible();
  await expect(page.getByText("Etsy craft shop")).toBeVisible();
  await expect(page.getByRole("button", { name: "Show the window of Etsy craft shop" })).toHaveCount(0);
  await showWindow.click();
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as FleetMock).__shardxMock.log
      .filter(({ cmd }) => cmd === "profile_focus_window").map(({ args }) => args),
  )).toEqual([{ profileId: sandboxId }]);

  await page.evaluate((id) => { delete (window as unknown as FleetMock).__shardxMock.state.running[id]; }, sandboxId);
  await expect(showWindow).toHaveCount(0);
});

test("Fleet shows the live sequence window and waits for cleanup when stopping", async ({ page }) => {
  await openApp(page, { section: "automation" });
  await page.getByRole("button", { name: "Fleet", exact: true }).click();
  await expect.poll(() => calls(page, "automation_fleet_window")).toBe(1);

  const currentId = "f62a9d43";
  const sequence: SequentialState = {
    running: true, phase: "starting", current: "Sandbox", current_id: currentId,
    total: 3, completed: 1, failed: 0, retryable_failed: 0, results: [],
  };
  type SequenceMock = FleetMock & { sequence: SequentialState; finishStop?: () => void };
  await openApp(page, { hash: "#/?fleet=1", idle: false });
  await page.evaluate((state) => {
    const w = window as unknown as SequenceMock;
    w.__shardxMock.state.running = {};
    w.sequence = state;
    const invoke = w.__TAURI_INTERNALS__.invoke.bind(w.__TAURI_INTERNALS__);
    w.__TAURI_INTERNALS__.invoke = (cmd, ...rest) => {
      if (cmd === "sequential_status") return Promise.resolve(w.sequence);
      if (cmd === "sequential_stop") {
        return new Promise<void>((resolve) => {
          w.finishStop = () => {
            if (w.sequence.current_id) delete w.__shardxMock.state.running[w.sequence.current_id];
            Object.assign(w.sequence, { running: false, phase: "stopped", current: null, current_id: null });
            resolve();
          };
        });
      }
      return invoke(cmd, ...rest);
    };
  }, sequence);

  await expect(page.getByText("Sequential automation", { exact: true })).toBeVisible();
  await expect(page.getByText("Sandbox", { exact: true })).toBeVisible();
  await expect(page.getByText("1/3 completed, 0 failed", { exact: true })).toBeVisible();
  await expect(page.getByText("Starting…", { exact: true })).toBeVisible();
  const showWindow = page.getByRole("button", { name: "Show the window of Sandbox" });
  await expect(showWindow).toHaveCount(0);

  await page.evaluate((id) => {
    const w = window as unknown as SequenceMock;
    w.sequence.phase = "navigating";
    w.__shardxMock.state.running[id] = { pid: 12042, started: Date.now() };
  }, currentId);
  await expect(page.getByText("Reading page content", { exact: true })).toBeVisible();
  await showWindow.click();
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as FleetMock).__shardxMock.log
      .filter(({ cmd }) => cmd === "profile_focus_window").map(({ args }) => args),
  )).toEqual([{ profileId: currentId }]);

  const stop = page.getByRole("button", { name: "Stop sequence" });
  await stop.click();
  await expect.poll(() => page.evaluate(() => Boolean((window as unknown as SequenceMock).finishStop))).toBe(true);
  await expect(page.getByText("Stopping…", { exact: true })).toBeVisible();
  await expect(stop).toBeDisabled();
  await expect(showWindow).toBeVisible();
  await page.evaluate(() => (window as unknown as SequenceMock).finishStop?.());
  await expect(page.getByText("Nothing is running.", { exact: true })).toBeVisible();
  await expect(stop).toHaveCount(0);
  await expect(showWindow).toHaveCount(0);
});
