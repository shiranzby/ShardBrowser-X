/** Preserves requested ID order without duplicates while separating cloneable vs refused profiles. */
export function partitionCloneableProfiles<T extends { id: string }>(
  profiles: readonly T[],
  ids: readonly string[],
  refusalOf: (profile: T) => string | null,
): { allowed: T[]; refused: { profile: T; reason: string }[] } {
  const byId = new Map(profiles.map((p) => [p.id, p]));
  const allowed: T[] = [];
  const refused: { profile: T; reason: string }[] = [];
  const seen = new Set<string>();
  for (const id of ids) {
    if (seen.has(id)) continue;
    seen.add(id);
    const profile = byId.get(id);
    if (!profile) continue;
    const reason = refusalOf(profile);
    if (reason !== null) refused.push({ profile, reason });
    else allowed.push(profile);
  }
  return { allowed, refused };
}
