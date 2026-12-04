import { create } from "zustand";

const STORAGE_KEY = "shardx.sidebarLayout.v1";

export const SIDEBAR_ITEM_IDS = [
  "search",
  "profiles",
  "proxies",
  "fingerprints",
  "extensions",
  "bookmarks",
  "automation",
  "more",
  "pinned",
  "folders",
  "views",
  "space",
  "trash",
  "settings",
  "version",
  "api",
] as const;

export type SidebarItemId = typeof SIDEBAR_ITEM_IDS[number];

export const SIDEBAR_HIDEABLE_IDS = [
  "logo",
  "search",
  "profiles",
  "proxies",
  "fingerprints",
  "more",
  "extensions",
  "bookmarks",
  "automation",
  "pinned",
  "folders",
  "views",
  "space",
  "trash",
  "settings",
  "version",
  "api",
] as const;

export type SidebarHideableId = typeof SIDEBAR_HIDEABLE_IDS[number];
export type SidebarZone = "top" | "bottom";

export const DEFAULT_TOP_ORDER: readonly SidebarItemId[] = [
  "search",
  "profiles",
  "proxies",
  "fingerprints",
  "extensions",
  "bookmarks",
  "automation",
  "more",
  "pinned",
  "folders",
  "views",
];

export const DEFAULT_BOTTOM_ORDER: readonly SidebarItemId[] = [
  "space",
  "trash",
  "settings",
  "version",
  "api",
];

const TOP_DEFAULT_SET = new Set<SidebarItemId>(DEFAULT_TOP_ORDER);
const ALL_ITEM_SET = new Set<string>(SIDEBAR_ITEM_IDS);
const HIDEABLE_SET = new Set<string>(SIDEBAR_HIDEABLE_IDS);

export function normalizeSidebarOrder(
  rawTop: readonly string[] | undefined,
  rawBottom: readonly string[] | undefined,
): { topOrder: SidebarItemId[]; bottomOrder: SidebarItemId[] } {
  const seen = new Set<SidebarItemId>();
  const topOrder: SidebarItemId[] = [];
  const bottomOrder: SidebarItemId[] = [];

  for (const id of rawTop ?? []) {
    if (ALL_ITEM_SET.has(id) && !seen.has(id as SidebarItemId)) {
      const item = id as SidebarItemId;
      seen.add(item);
      topOrder.push(item);
    }
  }
  for (const id of rawBottom ?? []) {
    if (ALL_ITEM_SET.has(id) && !seen.has(id as SidebarItemId)) {
      const item = id as SidebarItemId;
      seen.add(item);
      bottomOrder.push(item);
    }
  }
  for (const id of SIDEBAR_ITEM_IDS) {
    if (seen.has(id)) continue;
    if (TOP_DEFAULT_SET.has(id)) topOrder.push(id);
    else bottomOrder.push(id);
  }
  return { topOrder, bottomOrder };
}

/** Anti-lockout invariant: if the Settings nav item is hidden, the top-left Logo
 *  cannot be hidden and clicking the Logo must navigate to Settings. */
export function normalizeSidebarVisibility(
  hidden: readonly SidebarHideableId[] | readonly string[] | undefined,
  logoOpensSettings: boolean,
): { hidden: SidebarHideableId[]; logoOpensSettings: boolean } {
  const validSet = new Set(
    (hidden ?? []).filter((id): id is SidebarHideableId => HIDEABLE_SET.has(id)),
  );
  const valid = SIDEBAR_HIDEABLE_IDS.filter((id) => validSet.has(id));
  if (valid.includes("settings")) {
    return {
      hidden: valid.filter((id) => id !== "logo"),
      logoOpensSettings: true,
    };
  }
  return { hidden: valid, logoOpensSettings };
}

export function moveSidebarItem(
  topOrder: readonly SidebarItemId[],
  bottomOrder: readonly SidebarItemId[],
  itemId: SidebarItemId,
  targetZone: SidebarZone,
  targetIndex: number,
): { topOrder: SidebarItemId[]; bottomOrder: SidebarItemId[] } {
  const nextTop = topOrder.filter((id) => id !== itemId);
  const nextBottom = bottomOrder.filter((id) => id !== itemId);
  const list = targetZone === "top" ? nextTop : nextBottom;
  const clamped = Math.max(0, Math.min(targetIndex, list.length));
  list.splice(clamped, 0, itemId);
  return { topOrder: nextTop, bottomOrder: nextBottom };
}

type PersistedLayout = {
  v: 1;
  topOrder: SidebarItemId[];
  bottomOrder: SidebarItemId[];
  hidden: SidebarHideableId[];
  logoOpensSettings: boolean;
};

function readPersisted(): PersistedLayout {
  try {
    const raw = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "null") as Partial<PersistedLayout> | null;
    if (!raw || typeof raw !== "object") {
      return {
        v: 1,
        topOrder: [...DEFAULT_TOP_ORDER],
        bottomOrder: [...DEFAULT_BOTTOM_ORDER],
        hidden: [],
        logoOpensSettings: true,
      };
    }
    const order = normalizeSidebarOrder(raw.topOrder, raw.bottomOrder);
    const vis = normalizeSidebarVisibility(raw.hidden, typeof raw.logoOpensSettings === "boolean" ? raw.logoOpensSettings : true);
    return { v: 1, ...order, ...vis };
  } catch {
    return {
      v: 1,
      topOrder: [...DEFAULT_TOP_ORDER],
      bottomOrder: [...DEFAULT_BOTTOM_ORDER],
      hidden: [],
      logoOpensSettings: true,
    };
  }
}

function writePersisted(data: PersistedLayout) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(data));
  } catch {
    // Current window only if storage is restricted.
  }
}

type SidebarLayoutState = {
  topOrder: SidebarItemId[];
  bottomOrder: SidebarItemId[];
  hidden: SidebarHideableId[];
  logoOpensSettings: boolean;
  /** Transient live preview overrides used by Settings > Appearance before Save. */
  previewHidden: SidebarHideableId[] | null;
  previewLogoOpensSettings: boolean | null;
  moveItem: (id: SidebarItemId, targetZone: SidebarZone, targetIndex: number) => void;
  setOrder: (topOrder: SidebarItemId[], bottomOrder: SidebarItemId[]) => void;
  setHidden: (hidden: SidebarHideableId[]) => void;
  setLogoOpensSettings: (enabled: boolean) => void;
  previewVisibility: (hidden?: SidebarHideableId[], logoOpensSettings?: boolean) => void;
  restoreVisibility: () => void;
  resetLayout: () => void;
};

const initial = readPersisted();

export const useSidebarLayout = create<SidebarLayoutState>((set, get) => ({
  topOrder: initial.topOrder,
  bottomOrder: initial.bottomOrder,
  hidden: initial.hidden,
  logoOpensSettings: initial.logoOpensSettings,
  previewHidden: null,
  previewLogoOpensSettings: null,

  moveItem: (id, targetZone, targetIndex) => {
    const cur = get();
    const next = moveSidebarItem(cur.topOrder, cur.bottomOrder, id, targetZone, targetIndex);
    if (
      JSON.stringify(next.topOrder) === JSON.stringify(cur.topOrder)
      && JSON.stringify(next.bottomOrder) === JSON.stringify(cur.bottomOrder)
    ) {
      return;
    }
    set(next);
  },

  setOrder: (rawTop, rawBottom) => {
    const cur = get();
    const order = normalizeSidebarOrder(rawTop, rawBottom);
    const vis = normalizeSidebarVisibility(cur.hidden, cur.logoOpensSettings);
    writePersisted({ v: 1, ...order, ...vis });
    set(order);
  },

  setHidden: (rawHidden) => {
    const cur = get();
    const order = normalizeSidebarOrder(cur.topOrder, cur.bottomOrder);
    const vis = normalizeSidebarVisibility(rawHidden, cur.logoOpensSettings);
    writePersisted({ v: 1, ...order, ...vis });
    set({ ...vis, previewHidden: null, previewLogoOpensSettings: null });
  },

  setLogoOpensSettings: (enabled) => {
    const cur = get();
    const order = normalizeSidebarOrder(cur.topOrder, cur.bottomOrder);
    const vis = normalizeSidebarVisibility(cur.hidden, enabled);
    writePersisted({ v: 1, ...order, ...vis });
    set({ ...vis, previewHidden: null, previewLogoOpensSettings: null });
  },

  previewVisibility: (rawHidden, rawLogo) => {
    const cur = get();
    const candidateHidden = rawHidden ?? cur.previewHidden ?? cur.hidden;
    const candidateLogo = rawLogo ?? cur.previewLogoOpensSettings ?? cur.logoOpensSettings;
    const vis = normalizeSidebarVisibility(candidateHidden, candidateLogo);
    set({ previewHidden: vis.hidden, previewLogoOpensSettings: vis.logoOpensSettings });
  },

  restoreVisibility: () => {
    set({ previewHidden: null, previewLogoOpensSettings: null });
  },

  resetLayout: () => {
    const next: PersistedLayout = {
      v: 1,
      topOrder: [...DEFAULT_TOP_ORDER],
      bottomOrder: [...DEFAULT_BOTTOM_ORDER],
      hidden: [],
      logoOpensSettings: true,
    };
    writePersisted(next);
    set({
      topOrder: next.topOrder,
      bottomOrder: next.bottomOrder,
      hidden: next.hidden,
      logoOpensSettings: next.logoOpensSettings,
      previewHidden: null,
      previewLogoOpensSettings: null,
    });
  },
}));
