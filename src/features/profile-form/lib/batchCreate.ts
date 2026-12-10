export const BATCH_CREATE_MIN = 1;
export const BATCH_CREATE_MAX = 50;

/** Parses a batch count string (1..50), returning null for empty, non-integer, or out-of-range inputs. */
export function parseBatchCount(raw: string): number | null {
  const trimmed = raw.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const n = Number(trimmed);
  if (!Number.isSafeInteger(n) || n < BATCH_CREATE_MIN || n > BATCH_CREATE_MAX) return null;
  return n;
}

/** Generates `count` unique profile names, skipping any existing names when count > 1. */
export function buildBatchProfileNames(baseName: string, count: number, existingNames: ReadonlySet<string>): string[] {
  const trimmed = baseName.trim();
  if (!trimmed || count <= 0) return [];
  if (count === 1) return [trimmed];

  const match = /^(.*?)\s+(\d+)$/.exec(trimmed);
  const prefix = match && match[1].trim() ? match[1].trim() : trimmed;
  let seq = match && match[1].trim() ? Math.max(1, Number(match[2])) : 1;

  const taken = new Set(existingNames);
  const names: string[] = [];
  while (names.length < count) {
    const candidate = `${prefix} ${seq}`;
    seq += 1;
    if (taken.has(candidate)) continue;
    taken.add(candidate);
    names.push(candidate);
  }
  return names;
}

/** Picks a pool entry for batch item `index` starting from `seedOffset` without throwing on empty pools. */
export function pickBatchFingerprint<T extends { id: string }>(
  pool: readonly T[],
  index: number,
  seedOffset = 0,
): T | undefined {
  if (pool.length === 0) return undefined;
  const pos = ((seedOffset + index) % pool.length + pool.length) % pool.length;
  return pool[pos];
}

/** Extracts fields whose JSON representation differs between `draft` and `saved`, omitting `ignore` keys. */
export function changedFormFields<T extends Record<string, unknown>>(
  draft: T,
  saved: T,
  ignore: ReadonlySet<string> = new Set(),
): Partial<T> {
  const out: Partial<T> = {};
  for (const key of Object.keys(draft) as (keyof T)[]) {
    if (ignore.has(String(key))) continue;
    if (JSON.stringify(draft[key]) !== JSON.stringify(saved[key])) {
      out[key] = draft[key];
    }
  }
  return out;
}

const IDENTITY_IGNORE = new Set(["id", "rev", "cookies_file", "name", "gpu_preset_id"]);

/** Layers preset fingerprint identity fields onto `draftForm` while preserving template/`profile_defaults` and user edits. */
export function applyBatchFingerprint<T extends Record<string, unknown>>(
  draftForm: T,
  savedForm: T | null,
  fpOverlay: Partial<T>,
  name: string,
): T {
  const userEdits = savedForm ? changedFormFields(draftForm, savedForm, IDENTITY_IGNORE) : {};
  return {
    ...draftForm,
    ...fpOverlay,
    ...userEdits,
    id: "",
    rev: 0,
    name,
    ...(fpOverlay.gpu_preset_id !== undefined ? { gpu_preset_id: fpOverlay.gpu_preset_id } : {}),
  };
}
