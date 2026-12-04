import type { ProxyFolder } from "../../../entities/proxy/model/api";

export function folderPath(folders: ProxyFolder[], name: string) {
  const parentOf = new Map(folders.map((folder) => [folder.name, folder.parent]));
  const path: string[] = [];
  const seen = new Set<string>();
  let current = name;
  while (current && !seen.has(current)) {
    seen.add(current);
    path.unshift(current);
    current = parentOf.get(current) ?? "";
  }
  return path.join(" / ");
}

export function optionsFor(folders: ProxyFolder[], current = "") {
  const byParent = new Map<string, ProxyFolder[]>();
  for (const folder of folders) {
    const list = byParent.get(folder.parent) ?? [];
    list.push(folder);
    byParent.set(folder.parent, list);
  }
  const options: { value: string; label: string }[] = [];
  const blocked = new Set<string>();
  if (current) {
    const markDescendants = (parent: string) => {
      for (const folder of folders) {
        if (folder.parent === parent && !blocked.has(folder.name)) {
          blocked.add(folder.name);
          markDescendants(folder.name);
        }
      }
    };
    blocked.add(current);
    markDescendants(current);
  }
  const visit = (parent: string, depth: number, seen: Set<string>) => {
    for (const folder of (byParent.get(parent) ?? []).sort((a, b) => a.name.localeCompare(b.name))) {
      if (seen.has(folder.name) || blocked.has(folder.name)) continue;
      const next = new Set(seen);
      next.add(folder.name);
      options.push({ value: folder.name, label: `${"　".repeat(depth)}${folder.name}` });
      visit(folder.name, depth + 1, next);
    }
  };
  visit("", 0, new Set());
  return options;
}
