import { test } from "node:test";
import assert from "node:assert/strict";
import {
  PRODUCT_BRAND,
  PRODUCT_LAUNCHER_NAME,
  PRODUCT_REPOSITORY_LABEL,
  PRODUCT_REPOSITORY_URL,
  PRODUCT_VERSION_SERIES,
  formatProductVersion,
} from "./brand.ts";

test("brand constants expose ShardX identity and repository", () => {
  assert.equal(PRODUCT_BRAND, "ShardX");
  assert.equal(PRODUCT_LAUNCHER_NAME, "ShardX Launcher");
  assert.equal(PRODUCT_VERSION_SERIES, "v1.0");
  assert.equal(PRODUCT_REPOSITORY_URL, "https://github.com/shiranzby/ShardX");
  assert.equal(PRODUCT_REPOSITORY_LABEL, "shiranzby/ShardX");
});

test("formatProductVersion formats upstream and internal patch versions", () => {
  assert.equal(formatProductVersion("2.1.6"), "ShardX-v1.0-basedv2.1.6");
  assert.equal(formatProductVersion("2.1.6-pc23"), "ShardX-v1.0-basedv2.1.6");
  assert.equal(formatProductVersion("v2.1.6"), "ShardX-v1.0-basedv2.1.6");
  assert.equal(formatProductVersion(" v2.1.6-pc23 "), "ShardX-v1.0-basedv2.1.6");
  assert.equal(formatProductVersion("v1.0-based2.1.5"), "ShardX-v1.0-basedv2.1.5");
  assert.equal(formatProductVersion("ShardX-v1.0-basedv2.1.6"), "ShardX-v1.0-basedv2.1.6");
  assert.equal(formatProductVersion(""), "…");
  assert.equal(formatProductVersion("   "), "…");
  assert.equal(formatProductVersion(null), "…");
  assert.equal(formatProductVersion(undefined), "…");
});
