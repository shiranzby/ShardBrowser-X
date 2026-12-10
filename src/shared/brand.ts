export const PRODUCT_BRAND = "ShardX";
export const PRODUCT_LAUNCHER_NAME = `${PRODUCT_BRAND} Launcher`;
export const PRODUCT_VERSION_SERIES = "v1.0";
export const PRODUCT_REPOSITORY_URL = "https://github.com/shiranzby/ShardX";
export const PRODUCT_REPOSITORY_LABEL = "shiranzby/ShardX";

/** Formats an internal launcher/upstream version (e.g. "2.1.6", "2.1.6-pc23",
 *  "v2.1.6", "v1.0-based2.1.5") for display as "ShardX-v1.0-basedv2.1.6". */
export function formatProductVersion(version?: string | null): string {
  const trimmed = version?.trim() ?? "";
  if (!trimmed) return "…";
  if (trimmed.startsWith(`${PRODUCT_BRAND}-`)) return trimmed;
  const legacyBased = /^v?(\d+(?:\.\d+)*)-basedv?(.+)$/i.exec(trimmed);
  if (legacyBased) {
    return `${PRODUCT_BRAND}-v${legacyBased[1]}-basedv${legacyBased[2]}`;
  }
  const normalized = trimmed.replace(/^v/i, "").replace(/-pc\d+$/i, "");
  if (!normalized) return "…";
  return `${PRODUCT_BRAND}-${PRODUCT_VERSION_SERIES}-basedv${normalized}`;
}
