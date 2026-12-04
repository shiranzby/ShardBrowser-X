import { useEffect, useMemo, useRef, useState } from "react";
import { Badge, Button, Combobox, Input, Popover, SegmentControl } from "@proxyshard/shardx-ui-kit";
import { AddIcon, AlertIcon } from "../../../../shared/icons";
import { CountryFlag } from "../../../../shared/ui/CountryFlag";
import { ProxySummary, proxyPickerOption } from "../../../../shared/ui/ProxySummary";
import { ProtocolPill } from "../../../../shared/ui/ProtocolPill";
import { ProxyAddress } from "../../../../shared/ui/ProxyAddress";
import { PropertyButton, PropertyRow } from "../../../../shared/ui/peek";
import { useT } from "../../../../shared/i18n";
import { storeBus } from "../../../../shared/lib/storeBus";
import { useDialogLife } from "../../../../shared/lib/useDialogLife";
import { proxyMissing, useProfile } from "../../../../entities/profile";
import { bindRefusal, teamRefusal, useInTeam, useRightsChange } from "../../../../entities/space";
import { proxyBulkParse, useProxy, type ProxyEntry } from "../../../../entities/proxy";
import { ProxyBulkImporter } from "../../../manage-proxies";

/** The choice that stands for the form's proxy still to be added. */
const NEW = "new:";

/// The proxy one pasted line describes, read by the same code bulk import
/// uses (a read, never a write), as it is typed: null while there is
/// nothing to read or it reads as no proxy.
export function useParsedLine(line: string): ProxyEntry | null {
  const [parsed, setParsed] = useState<{ line: string; entry: ProxyEntry | null } | null>(null);
  useEffect(() => {
    const text = line.trim();
    if (!text) return;
    let alive = true;
    // Each try is a round trip to the backend: not on every key.
    const timer = setTimeout(() => {
      proxyBulkParse(text, "socks5")
        .then((rows) => { if (alive) setParsed({ line, entry: rows[0] ?? null }); })
        .catch(() => { if (alive) setParsed({ line, entry: null }); });
    }, 180);
    return () => { alive = false; clearTimeout(timer); };
  }, [line]);
  return line.trim() && parsed?.line === line ? parsed.entry : null;
}

/// A profile's proxy as a property row, its picker in place: "No proxy",
/// then every proxy, searchable, with a second step that adds one from a
/// pasted line. The profile form keeps the line (`newLine`) and adds it when
/// the form is saved, the pick showing it marked New until then.
export function ProxyRow({ value, onChange, newLine = "", onNewLine }: {
  value: string | null;
  onChange: (id: string | null) => void;
  newLine?: string;
  onNewLine: (line: string) => void;
}) {
  const t = useT();
  const proxies = useProfile((s) => s.proxies);
  const snapshots = useProxy((s) => s.snapshots);
  const profiles = useProfile((s) => s.profiles);
  useEffect(() => { void useProxy.getState().init(); }, []);
  const [open, setOpen] = useState(false);
  const [adding, setAdding] = useState(false);
  const [providerOpen, setProviderOpen] = useState(false);
  const providerLife = useDialogLife(providerOpen);
  const anchor = useRef<HTMLButtonElement>(null);
  const pending = useParsedLine(newLine);
  const proxy = value ? proxies.find((p) => p.id === value) : undefined;
  // In a team a proxy off this member's list is one they may not see: it comes with the profile.
  const team = useInTeam();
  useRightsChange();
  const missing = !newLine && !team && proxyMissing({ proxy_id: value }, proxies);
  const hidden = !newLine && team && !!value && !proxy;
  // A team's new proxy needs Create on it (doors.rs InlineProxy).
  const noCreate = !!teamRefusal("create");
  const addLabel = t("profileForm.addNewProxy");
  // Built only while the picker is open: 1,000 proxies are 1,000 rows (PERF-15).
  const options = useMemo(() => {
    if (!open) return [];
    const usedBy = new Map<string, number>();
    for (const p of profiles) if (p.proxy_id) usedBy.set(p.proxy_id, (usedBy.get(p.proxy_id) ?? 0) + 1);
    return [
      ...(newLine ? [{ value: NEW, label: pending?.name || newLine.split(":")[0], hint: t("profileForm.newProxy") }] : []),
      { value: "", label: t("peek.noProxy") },
      ...proxies.map((p) => {
        const n = p.id === value ? 0 : usedBy.get(p.id) ?? 0;
        const used = n === 1 ? t("peek.proxyUsedByOne") : n > 1 ? t("peek.proxyUsedBy", { n }) : undefined;
        const refused = team && p.id !== value ? bindRefusal(p.id) : null;
        return {
          value: p.id,
          ...proxyPickerOption(p, snapshots[p.id], t("proxyRow.unknownLocation")),
          hint: refused ?? used,
          disabled: !!refused,
        };
      }),
    ];
  }, [open, proxies, snapshots, profiles, value, newLine, pending, t, team]);
  const close = () => { setOpen(false); anchor.current?.focus(); };
  return (
    <PropertyRow id="proxy" label={t("peek.proxy")}>
      {(labelId) => (
        <>
          <PropertyButton ref={anchor} labelledBy={labelId} empty={!value && !newLine} expanded={open} onClick={() => setOpen((v) => !v)}>
            {newLine ? (
              <>
                {pending?.country && <CountryFlag cc={pending.country} height={14} />}
                <span className="min-w-0 truncate">{pending ? pending.name || `${pending.host}:${pending.port}` : newLine.split(":")[0]}</span>
                {pending && <ProtocolPill kind={pending.kind} />}
                <Badge size="small" color="primary" className="shrink-0">{t("profileForm.newProxy")}</Badge>
              </>
            ) : missing ? (
              <>
                <AlertIcon className="size-3.5 shrink-0 text-warning-base" />
                <span className="truncate text-warning-text">{t("profileRow.proxyMissing")}</span>
              </>
            ) : hidden ? (
              <span data-proxy-hidden className="truncate">{t("profileRow.proxyHidden")}</span>
            ) : proxy ? (
              <ProxySummary proxy={proxy} snapshot={snapshots[proxy.id]} />
            ) : (
              <span className="truncate">{t("peek.noProxy")}</span>
            )}
          </PropertyButton>
          {/* The list, with the way to add a proxy under it: the one picker
              with a second step, so it holds both. */}
          <Popover
            open={open}
            onOpenChange={(o) => { setOpen(o); if (!o) setAdding(false); }}
            anchorRef={anchor}
            align="start"
            aria-label={adding ? addLabel : t("peek.proxy")}
          >
            <div className="w-[min(max(var(--anchor-w,520px),440px),calc(var(--viewport-w)-16px))] max-w-[calc(var(--viewport-w)-16px)]">
              {adding ? (
                <NewLinePanel
                  initial={newLine}
                  onCancel={() => setAdding(false)}
                  onOpenProvider={() => {
                    setAdding(false);
                    setOpen(false);
                    setProviderOpen(true);
                  }}
                  onAdd={(line) => { onNewLine(line); setAdding(false); close(); }}
                />
              ) : (
                <>
                  <Combobox
                    aria-label={t("peek.proxy")}
                    options={options}
                    value={newLine ? NEW : value ?? ""}
                    autoFocus
                    onChange={(v: string) => {
                      if (v !== NEW && ((v || null) !== value || newLine)) onChange(v || null);
                      close();
                    }}
                  />
                  {!noCreate && (
                    <div className="border-t border-stroke-soft-200 p-1">
                      <Button
                        variant="neutral" mode="ghost" size="3xsmall" contentAlign="start" className="w-full"
                        leftIcon={<AddIcon className="size-3.5" />}
                        onClick={() => setAdding(true)}
                      >
                        {addLabel}
                      </Button>
                    </div>
                  )}
                </>
              )}
            </div>
          </Popover>
          {providerLife.mounted && (
            <ProxyBulkImporter
              key={providerLife.session}
              open={providerOpen}
              initialSource="tnb"
              onAdded={(ids) => {
                storeBus.emit("proxies", "proxies");
                void useProfile.getState().refreshProxies().then(() => {
                  if (ids[0]) onChange(ids[0]);
                }).catch(() => {});
              }}
              onClose={() => {
                setProviderOpen(false);
                anchor.current?.focus();
              }}
            />
          )}
        </>
      )}
    </PropertyRow>
  );
}

/** Add one pasted line (kept until Save) or jump to provider extraction/generation. */
function NewLinePanel({
  initial,
  onCancel,
  onAdd,
  onOpenProvider,
}: {
  initial: string;
  onCancel: () => void;
  onAdd: (line: string) => void;
  onOpenProvider: () => void;
}) {
  const t = useT();
  const [line, setLine] = useState(initial);
  const parsed = useParsedLine(line);
  const add = () => { if (parsed) onAdd(line.trim()); };
  return (
    <div className="flex flex-col gap-2.5 p-2.5">
      <SegmentControl
        aria-label={t("profileForm.addProxyModeLabel")}
        size="xsmall"
        value="manual"
        items={[
          { value: "manual", label: t("profileForm.proxyAddManual") },
          { value: "provider", label: t("profileForm.proxyAddProvider") },
        ]}
        onChange={(mode) => {
          if (mode === "provider") onOpenProvider();
        }}
      />
      <Input
        autoFocus
        inputSize="xsmall"
        className="mono"
        aria-label={t("profileForm.proxyLineLabel")}
        value={line}
        onChange={(e) => setLine(e.target.value)}
        onKeyDown={(e) => {
          // Never the dialog's Save: Enter here adds the line.
          if (e.key === "Enter") { e.preventDefault(); add(); }
        }}
        placeholder={t("proxySelect.linePlaceholder")}
      />
      <div className="min-h-[34px] rounded-control bg-bg-weak-50 px-2.5 py-1.5 text-secondary">
        {parsed ? (
          <span className="text-text-sub-600">
            <strong className="text-text-strong-950">{parsed.name}</strong>
            {", "}
            <ProxyAddress kind={parsed.kind} host={parsed.host} port={parsed.port} country={parsed.country} />
            {parsed.username && `, ${parsed.username}`}
          </span>
        ) : (
          <span className="text-text-soft-400">{line.trim() ? t("proxySelect.parseFailed") : t("proxySelect.pasteHint")}</span>
        )}
      </div>
      <div className="flex justify-end gap-2 [&>button]:rounded-chip-sm">
        <Button variant="neutral" mode="ghost" size="3xsmall" onClick={onCancel}>{t("proxySelect.cancel")}</Button>
        <Button variant="primary" mode="filled" size="3xsmall" disabled={!parsed} onClick={add}>{t("profileForm.addProxyLine")}</Button>
      </div>
    </div>
  );
}
