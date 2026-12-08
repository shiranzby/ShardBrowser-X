import test from "node:test";
import assert from "node:assert/strict";
import { pickSpreadAutoFill, spreadFolderMatches } from "./spreadProxies.ts";

test("pickSpreadAutoFill keeps valid current checks first, skips blank/disabled options, and fills in order", () => {
  const options = [
    { value: "" },
    { value: "p1" },
    { value: "p2", disabled: true },
    { value: "p3" },
    { value: "p4" },
    { value: "p5" },
  ];

  assert.deepEqual([...pickSpreadAutoFill(options, new Set(["p4"]), 3)], ["p4", "p1", "p3"]);
  assert.deepEqual([...pickSpreadAutoFill(options, new Set(["p2", "p4", "p5"]), 2)], ["p4", "p5"]);
  assert.deepEqual([...pickSpreadAutoFill(options, new Set(), 10)], ["p1", "p3", "p4", "p5"]);
  assert.deepEqual([...pickSpreadAutoFill(options, new Set(["p1"]), 0)], []);
});

test("pickSpreadAutoFill excludes proxies used outside targets unless allowSharing is true", () => {
  const options = [
    { value: "used-1", usedOutside: 2 },
    { value: "used-2", usedOutside: 1 },
    { value: "free-1", usedOutside: 0 },
    { value: "free-2", usedOutside: 0 },
  ];

  assert.deepEqual([...pickSpreadAutoFill(options, new Set(["used-1"]), 2, false)], ["free-1", "free-2"]);
  assert.deepEqual([...pickSpreadAutoFill(options, new Set(["used-1"]), 2, true)], ["used-1", "used-2"]);
});

test("spreadFolderMatches handles all, none, and folder-prefixed targets including literal 'all'/'none' names", () => {
  assert.equal(spreadFolderMatches("Clients", "all"), true);
  assert.equal(spreadFolderMatches("", "none"), true);
  assert.equal(spreadFolderMatches("Clients", "none"), false);
  assert.equal(spreadFolderMatches("all", "folder:all"), true);
  assert.equal(spreadFolderMatches("none", "folder:none"), true);
  assert.equal(spreadFolderMatches("Clients", "folder:Other"), false);
});
