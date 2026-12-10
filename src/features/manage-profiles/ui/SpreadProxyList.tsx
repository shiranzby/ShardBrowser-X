import { useEffect, useMemo, useState } from "react";
import { Button, Checkbox, Combobox, type ComboboxOption } from "@proxyshard/shardx-ui-kit";
import { useT } from "../../../shared/i18n";
import { SelectField } from "../../../shared/ui/SelectField";
import { useProfile } from "../../../entities/profile";
import { duplicateLabels, proxyFolder, proxyFoldersList, proxyStatus, useProxy, type ProxyFolder } from "../../../entities/proxy";
import { folderPath } from "../../manage-proxies";
import { pickSpreadAutoFill, spreadFolderMatches } from "../lib/spreadProxies";
import { useProxyOptions } from "./ProxySelect";

const NONE: ReadonlySet<string> = new Set();

/// The proxies to hand out (IFACE-03, picker part): a search over the list
/// with checks, "Unused only" to see the proxies no other profile has, optional
/// working-only and folder filters, a "Select N" auto-fill action, and each
/// proxy's last test so an expired one does not look like a working one.
/// Windowed by the Combobox above 100 proxies (it replaces D's WindowedRows).
/// A checked proxy stays in the list whatever the filter says. With `onDirect`
/// the first row is "No proxy", a choice of its own: checking it clears the
/// proxies, and checking a proxy clears it.
export function SpreadProxyList({ value, onChange, targets = NONE, allowSharing = false, direct = false, onDirect }: {
  value: Set<string>;
  onChange: (next: Set<string>) => void;
  /** The profiles being assigned: their own use of a proxy does not count as used. */
  targets?: ReadonlySet<string>;
  /** Whether proxies used outside these targets may be auto-filled. */
  allowSharing?: boolean;
  direct?: boolean;
  onDirect?: (on: boolean) => void;
}) {
  const t = useT();
  const proxies = useProfile((s) => s.proxies);
  const profiles = useProfile((s) => s.profiles);
  const snapshots = useProxy((s) => s.snapshots);
  // Never share by default (O9b): the proxies another profile uses start hidden.
  const [unusedOnly, setUnusedOnly] = useState(true);
  const [workingOnly, setWorkingOnly] = useState(false);
  const [folder, setFolder] = useState("all");
  const [savedFolders, setSavedFolders] = useState<ProxyFolder[]>([]);
  // The last tests live in the Proxies store; read them if that page was never opened.
  useEffect(() => { void useProxy.getState().loadLastTests(proxies.map((p) => p.id)); }, [proxies]);
  useEffect(() => {
    let active = true;
    void proxyFoldersList().then((state) => { if (active) setSavedFolders(state.folders); }).catch(() => {});
    return () => { active = false; };
  }, [proxies]);

  const all = useProxyOptions(proxies);
  const byId = useMemo(() => new Map(proxies.map((p) => [p.id, p])), [proxies]);
  const folderNames = useMemo(() => {
    const names = new Set<string>(savedFolders.map((f) => f.name));
    for (const p of proxies) {
      const f = proxyFolder(p);
      if (f) names.add(f);
    }
    return [...names].sort((a, b) => folderPath(savedFolders, a).localeCompare(folderPath(savedFolders, b)));
  }, [proxies, savedFolders]);
  const shared = useMemo(() => duplicateLabels(proxies), [proxies]);
  // How many profiles outside this assignment use each proxy.
  const usedOutside = useMemo(() => {
    const n = new Map<string, number>();
    for (const p of profiles) if (p.proxy_id && !targets.has(p.id)) n.set(p.proxy_id, (n.get(p.proxy_id) ?? 0) + 1);
    return n;
  }, [profiles, targets]);
  const options = useMemo(() => {
    const rows: ComboboxOption[] = [];
    for (const o of all) {
      if (o.value === "") { if (onDirect) rows.push(o); continue; }
      const used = usedOutside.get(o.value) ?? 0;
      const state = proxyStatus(snapshots[o.value]);
      const entry = byId.get(o.value);
      const kept = value.has(o.value);
      if (!kept) {
        if (unusedOnly && used > 0) continue;
        if (workingOnly && state !== "ok") continue;
        if (folder !== "all" && (!entry || !spreadFolderMatches(proxyFolder(entry), folder))) continue;
      }
      // The test result, and who else uses it; no address before them, which
      // would push them past the row's end on a long host (the search still
      // finds the host).
      const test = state === "ok" ? t("assign.hintWorks") : state === "failed" ? t("proxyTestResult.failed") : t("proxyTestResult.notTested");
      const facts = used > 0 ? `${t("assign.hintUsed", { n: used })}, ${test}` : test;
      // A name another proxy has too keeps its address and country in front
      // (`useProxyOptions`' hint), so the proxies can still be told apart.
      rows.push({ ...o, hint: shared.has(o.label) && o.hint ? `${o.hint}, ${facts}` : facts });
    }
    return rows;
  }, [all, byId, folder, onDirect, shared, snapshots, t, unusedOnly, usedOutside, value, workingOnly]);

  const autoFillIds = useMemo(
    () => pickSpreadAutoFill(
      options.map((o) => ({ value: o.value, disabled: o.disabled, usedOutside: usedOutside.get(o.value) ?? 0 })),
      value,
      targets.size,
      allowSharing,
    ),
    [allowSharing, options, targets.size, usedOutside, value],
  );
  const autoFillSame = autoFillIds.size === value.size && [...autoFillIds].every((id) => value.has(id));

  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-3">
          <Checkbox label={t("assignProxies.unusedOnly")} checked={unusedOnly} onChange={(e) => setUnusedOnly(e.target.checked)} />
          <Checkbox label={t("assignProxies.workingOnly")} checked={workingOnly} onChange={(e) => setWorkingOnly(e.target.checked)} />
        </div>
        {targets.size > 0 && (
          <Button
            variant="neutral"
            mode="stroke"
            size="3xsmall"
            data-spread-autofill
            disabled={autoFillIds.size === 0 || (!direct && autoFillSame)}
            onClick={() => {
              if (direct) onDirect?.(false);
              onChange(autoFillIds);
            }}
          >
            {t("assignProxies.selectCount", { n: autoFillIds.size > 0 ? autoFillIds.size : targets.size })}
          </Button>
        )}
      </div>
      {folderNames.length > 0 && (
        <SelectField
          aria-label={t("assignProxies.folderFilter")}
          value={folder}
          onChange={setFolder}
          options={[
            { value: "all", label: t("proxyDistributeModal.everyFolder") },
            { value: "none", label: t("proxyBulk.noFolder") },
            ...folderNames.map((name) => ({ value: `folder:${name}`, label: folderPath(savedFolders, name) })),
          ]}
        />
      )}
      <div className="tile">
        <Combobox
          multiple
          autoFocus={false}
          aria-label={t("assignProxies.spreadLabel")}
          placeholder={t("proxySelect.searchPlaceholder")}
          options={options}
          value={direct ? [""] : [...value]}
          maxListHeight={240}
          onChange={(id, checked) => {
            if (id === "") {
              onDirect?.(checked);
              if (checked) onChange(new Set());
              return;
            }
            if (direct) onDirect?.(false);
            const next = new Set(value);
            if (checked) next.add(id); else next.delete(id);
            onChange(next);
          }}
          emptyText={t("proxySelect.noMatches")}
        />
      </div>
    </div>
  );
}
