import { useEffect, useMemo, useState, type RefObject } from "react";
import { Combobox, Popover, type ComboboxOption } from "@proxyshard/shardx-ui-kit";
import { proxyFolder, proxyFolderAdd, proxyFoldersList, useProxy, type ProxyFolder } from "../../entities/proxy";
import { useInTeam } from "../../entities/space";
import { folderPath } from "../../features/manage-proxies";
import { useT } from "../../shared/i18n";
import type { ChainPolicy } from "../../shared/model/proxyChain";
import { toast } from "../../shared/model/toast";

const NONE_FOLDER = "__none__";
const FOLDER_PREFIX = "folder:";
const POLICY_VALUES: readonly ChainPolicy[] = ["inherit", "enabled", "disabled", "prefer_first_hop"];

export function proxyRowAnchorPoint(id: string | undefined): { x: number; y: number } {
  if (id && typeof document !== "undefined") {
    const escaped = typeof CSS !== "undefined" && typeof CSS.escape === "function" ? CSS.escape(id) : id.replace(/["\\]/g, "\\$&");
    const el = document.querySelector<HTMLElement>(`[role='row'][data-proxy-id="${escaped}"]`);
    if (el) {
      const rect = el.getBoundingClientRect();
      return { x: Math.round(rect.left + Math.min(rect.width * 0.4, 240)), y: Math.round(rect.bottom) };
    }
  }
  const w = typeof window !== "undefined" ? window.innerWidth : 1280;
  return { x: Math.round(w / 2 - 130), y: 120 };
}

export function ProxyFolderBulkPicker({ open, proxyIds, anchorRef, anchorPoint, onClose }: {
  open: boolean;
  proxyIds: string[];
  anchorRef?: RefObject<HTMLElement | null>;
  anchorPoint?: { x: number; y: number };
  onClose: () => void;
}) {
  const t = useT();
  const team = useInTeam();
  const proxies = useProxy((s) => s.proxies);
  const [savedFolders, setSavedFolders] = useState<ProxyFolder[]>([]);

  useEffect(() => {
    if (!open) return;
    let active = true;
    void proxyFoldersList().then((state) => { if (active) setSavedFolders(state.folders); }).catch(() => {});
    return () => { active = false; };
  }, [open]);

  const targets = useMemo(() => {
    const wanted = new Set(proxyIds);
    return proxies.filter((p) => wanted.has(p.id));
  }, [proxies, proxyIds]);

  const shared = useMemo(() => {
    if (targets.length === 0) return null;
    const first = proxyFolder(targets[0]);
    if (!targets.every((p) => proxyFolder(p) === first)) return null;
    return first ? `${FOLDER_PREFIX}${first}` : NONE_FOLDER;
  }, [targets]);

  const options = useMemo<ComboboxOption[]>(() => {
    const counts = new Map<string, number>();
    let unfoldered = 0;
    const names = new Set<string>(savedFolders.map((f) => f.name));
    for (const p of proxies) {
      const f = proxyFolder(p);
      if (f) {
        names.add(f);
        counts.set(f, (counts.get(f) ?? 0) + 1);
      } else {
        unfoldered += 1;
      }
    }
    const sorted = [...names]
      .map((name) => ({ name, label: folderPath(savedFolders, name) }))
      .sort((a, b) => a.label.localeCompare(b.label));
    return [
      { value: NONE_FOLDER, label: t("proxyBulk.noFolder"), hint: String(unfoldered) },
      ...sorted.map(({ name, label }) => ({
        value: `${FOLDER_PREFIX}${name}`,
        label,
        hint: String(counts.get(name) ?? 0),
      })),
    ];
  }, [proxies, savedFolders, t]);

  const handleSelect = (chosen: string) => {
    onClose();
    if (chosen === shared) return;
    const targetFolder = chosen === NONE_FOLDER ? "" : chosen.slice(FOLDER_PREFIX.length);
    void useProxy.getState().bulkMoveFolder(proxyIds, targetFolder);
  };

  const handleCreate = team ? undefined : (name: string) => {
    const trimmed = name.trim();
    if (!trimmed) return;
    void (async () => {
      try {
        const state = await proxyFolderAdd(trimmed, "");
        setSavedFolders(state.folders);
      } catch (e) {
        toast.fail({ title: t("proxyFolder.saveFailed"), detail: e });
        return;
      }
      onClose();
      await useProxy.getState().bulkMoveFolder(proxyIds, trimmed);
    })();
  };

  return (
    <Popover
      open={open}
      onOpenChange={(o) => { if (!o) onClose(); }}
      anchorRef={anchorRef}
      anchorPoint={anchorPoint}
      triggerRef={anchorRef}
      align="start"
      aria-label={t("proxyBulk.moveTitle")}
      className="w-[260px] p-0"
    >
      <Combobox
        aria-label={t("proxyBulk.findFolder")}
        placeholder={t("proxyBulk.findFolder")}
        options={options}
        value={shared}
        onChange={handleSelect}
        onCreate={handleCreate}
        createLabel={(name) => t("folderPicker.create", { name })}
        emptyText={t("folderPicker.empty")}
      />
    </Popover>
  );
}

export function ProxyChainPolicyBulkPicker({ open, proxyIds, anchorRef, anchorPoint, onClose }: {
  open: boolean;
  proxyIds: string[];
  anchorRef?: RefObject<HTMLElement | null>;
  anchorPoint?: { x: number; y: number };
  onClose: () => void;
}) {
  const t = useT();
  const proxies = useProxy((s) => s.proxies);

  const shared = useMemo<ChainPolicy | null>(() => {
    const wanted = new Set(proxyIds);
    const targets = proxies.filter((p) => wanted.has(p.id));
    if (targets.length === 0) return null;
    const first = targets[0].proxy_chain_policy ?? "inherit";
    return targets.every((p) => (p.proxy_chain_policy ?? "inherit") === first) ? first : null;
  }, [proxies, proxyIds]);

  const options = useMemo<ComboboxOption[]>(() => [
    { value: "inherit", label: t("proxyChain.policyInherit") },
    { value: "enabled", label: t("proxyChain.policyEnabled") },
    { value: "disabled", label: t("proxyChain.policyDisabled") },
    { value: "prefer_first_hop", label: t("proxyChain.policyPreferFirstHop") },
  ], [t]);

  const handleSelect = (chosen: string) => {
    onClose();
    if (!POLICY_VALUES.includes(chosen as ChainPolicy)) return;
    if (chosen === shared) return;
    void useProxy.getState().bulkSetChainPolicy(proxyIds, chosen as ChainPolicy);
  };

  return (
    <Popover
      open={open}
      onOpenChange={(o) => { if (!o) onClose(); }}
      anchorRef={anchorRef}
      anchorPoint={anchorPoint}
      triggerRef={anchorRef}
      align="start"
      aria-label={t("proxyBulk.chainPolicyTitle")}
      className="w-[300px] p-0"
    >
      <Combobox
        aria-label={t("proxyBulk.findPolicy")}
        placeholder={t("proxyBulk.findPolicy")}
        options={options}
        value={shared}
        onChange={handleSelect}
        emptyText={t("folderPicker.empty")}
      />
    </Popover>
  );
}
