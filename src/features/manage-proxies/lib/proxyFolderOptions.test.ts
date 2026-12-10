import test from "node:test";
import assert from "node:assert/strict";
import { folderPath, optionsFor } from "./proxyFolderOptions.ts";

test("editing a proxy folder cannot choose itself or a descendant as its parent", () => {
  const folders = [
    { name: "Root", parent: "" },
    { name: "Child", parent: "Root" },
    { name: "Grandchild", parent: "Child" },
    { name: "Other", parent: "" },
    { name: "Other child", parent: "Other" },
  ];

  assert.deepEqual(
    optionsFor(folders, "Root").map(({ value }) => value),
    ["Other", "Other child"],
  );
  assert.deepEqual(
    optionsFor(folders, "Child").map(({ value }) => value),
    ["Other", "Other child", "Root"],
  );
});

test("proxy folder management shows the complete ancestor path", () => {
  const folders = [
    { name: "Root", parent: "" },
    { name: "Child", parent: "Root" },
    { name: "Grandchild", parent: "Child" },
  ];

  assert.equal(folderPath(folders, "Grandchild"), "Root / Child / Grandchild");
  assert.equal(folderPath(folders, "Root"), "Root");
});
