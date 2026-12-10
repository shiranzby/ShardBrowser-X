export type SpreadAutoFillOption = {
  value: string;
  disabled?: boolean;
  usedOutside?: number;
};

/** Picks up to `targetCount` assignable options in display order, keeping already-selected eligible IDs first. */
export function pickSpreadAutoFill(
  options: readonly SpreadAutoFillOption[],
  current: ReadonlySet<string>,
  targetCount: number,
  allowSharing = false,
): Set<string> {
  if (targetCount <= 0) return new Set();
  const eligible = options
    .filter((o) => o.value !== "" && !o.disabled && (allowSharing || !(o.usedOutside && o.usedOutside > 0)))
    .map((o) => o.value);
  const eligibleSet = new Set(eligible);
  const picked: string[] = [];
  for (const id of eligible) {
    if (picked.length >= targetCount) break;
    if (current.has(id) && eligibleSet.has(id)) picked.push(id);
  }
  const pickedSet = new Set(picked);
  for (const id of eligible) {
    if (pickedSet.size >= targetCount) break;
    if (!pickedSet.has(id)) pickedSet.add(id);
  }
  return pickedSet;
}

/** Matches a proxy's canonical folder name against `all`, `none`, or `folder:<name>`. */
export function spreadFolderMatches(entryFolder: string, filter: string): boolean {
  if (filter === "all") return true;
  if (filter === "none") return entryFolder === "";
  if (filter.startsWith("folder:")) return entryFolder === filter.slice("folder:".length);
  return true;
}
