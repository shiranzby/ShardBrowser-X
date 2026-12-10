import test from "node:test";
import assert from "node:assert/strict";
import { formatProxyExportLine, formatProxyHostPort, proxyHasExportCredentials } from "./exportFormat.ts";
import { parseHy2Uri, readHy2Options } from "./hysteria2.ts";

test("formatProxyHostPort brackets bare IPv6 hosts once", () => {
  assert.equal(formatProxyHostPort("2001:db8::1", 1080), "[2001:db8::1]:1080");
  assert.equal(formatProxyHostPort("[2001:db8::1]", 1080), "[2001:db8::1]:1080");
  assert.equal(formatProxyHostPort("relay.example", 8443), "relay.example:8443");
});

test("formatProxyExportLine preserves IPv6 brackets and HY2 options for lossless round-trip", () => {
  const hy2Entry = {
    name: "SG IPv6 HY2",
    kind: "hy2" as const,
    host: "2001:db8::42",
    port: 9501,
    username: "",
    password: "pass:with/chars",
    provider_options: {
      hy2_sni: "www.apple.com",
      hy2_insecure: "true",
      hy2_obfs: "salamander",
      hy2_obfs_password: "obfs&secret=1",
      hy2_pin_sha256: "ABCDEF0123",
    },
  };

  assert.equal(proxyHasExportCredentials(hy2Entry), true);

  const fullLine = formatProxyExportLine(hy2Entry, true);
  assert.equal(
    fullLine,
    "hy2://pass%3Awith%2Fchars@[2001:db8::42]:9501/?sni=www.apple.com&insecure=1&obfs=salamander&obfs-password=obfs%26secret%3D1&pinSHA256=abcdef0123  # SG IPv6 HY2",
  );

  const parsed = parseHy2Uri(fullLine);
  assert.ok(parsed);
  assert.equal(parsed.host, "2001:db8::42");
  assert.equal(parsed.port, 9501);
  assert.equal(parsed.username, "");
  assert.equal(parsed.password, "pass:with/chars");
  assert.equal(parsed.name, "SG IPv6 HY2");
  assert.deepEqual(readHy2Options(parsed.provider_options), {
    sni: "www.apple.com",
    insecure: true,
    obfs: "salamander",
    obfsPassword: "obfs&secret=1",
    pinSha256: "abcdef0123",
  });

  const redactedLine = formatProxyExportLine(hy2Entry, false);
  assert.equal(
    redactedLine,
    "hy2://[2001:db8::42]:9501/?sni=www.apple.com&insecure=1&obfs=salamander&pinSHA256=abcdef0123  # SG IPv6 HY2",
  );
  assert.equal(redactedLine.includes("pass%3Awith"), false);
  assert.equal(redactedLine.includes("obfs-password"), false);
  assert.equal(redactedLine.includes("obfs%26secret"), false);
});

test("proxyHasExportCredentials detects HY2 obfs_password-only entries and brackets IPv6 default names", () => {
  const obfsOnly = {
    name: "[2001:db8::9]:443",
    kind: "hy2" as const,
    host: "2001:db8::9",
    port: 443,
    username: "",
    password: "",
    provider_options: { hy2_obfs: "salamander", hy2_obfs_password: "only-obfs" },
  };
  assert.equal(proxyHasExportCredentials(obfsOnly), true);
  assert.equal(formatProxyExportLine(obfsOnly, false), "hy2://[2001:db8::9]:443/?obfs=salamander");
  assert.equal(
    formatProxyExportLine({ ...obfsOnly, name: "2001:db8::9:443", kind: "socks5", provider_options: {} }, false),
    "socks5://[2001:db8::9]:443",
  );
});
