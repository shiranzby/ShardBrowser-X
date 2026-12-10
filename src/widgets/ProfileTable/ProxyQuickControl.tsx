import { FirstHopSourceField, isManualFirstHop, ManualFirstHopFields } from "../../shared/ui/FirstHopSourceField";
import { useEffect, useId, useRef, useState } from "react";
import { Button } from "@proxyshard/shardx-ui-kit";
import { defaultProxyChain, proxyChainTest, settingsGet, settingsSave, type ProxyChainSettings, type ProxyChainTestResult } from "../../entities/settings";
import { useNav } from "../../shared/model/navigation";
import { RouteIcon } from "../../shared/icons";
import { useT } from "../../shared/i18n";
import { proxyChainErrorFromText, proxyChainErrorText } from "../../shared/lib/proxyChainError";
import { explainError } from "../../shared/lib/errors";
import { fmtTs } from "../../shared/lib/utils";
import { StatusDot } from "../../shared/ui/StatusDot";

function insideOwnedSelect(root: HTMLElement | null, target: Node | null) {
  if (!root || !target) return false;
  return Array.from(root.querySelectorAll('[role="combobox"][aria-controls]')).some((field) => {
    const id = field.getAttribute("aria-controls");
    return id && document.getElementById(id)?.contains(target);
  });
}

function hasOpenOwnedSelect(root: HTMLElement | null) {
  return Boolean(root?.querySelector('[role="combobox"][aria-expanded="true"]'));
}

/** Saved global routing and a fresh first-hop probe, never a profile's exit. */
export function ProxyQuickControl() {
  const t = useT();
  const id = useId();
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const sequence = useRef(0);
  const lifetime = useRef(0);
  const alive = useRef(false);
  const writePending = useRef(false);
  const [open, setOpen] = useState(false);
  const [config, setConfig] = useState<ProxyChainSettings | null>(null);
  const [draft, setDraft] = useState<Partial<ProxyChainSettings> | null>(null);
  const [portInvalid, setPortInvalid] = useState(false);
  const [result, setResult] = useState<ProxyChainTestResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const errorText = (e: unknown) => {
    const raw = e instanceof Error ? e.message : String(e);
    return proxyChainErrorText(t, proxyChainErrorFromText(raw) ?? { code: raw }) ?? explainError(e) ?? raw;
  };
  const refresh = async (probe: boolean) => {
    if (!alive.current || writePending.current) return;
    const request = ++sequence.current;
    setBusy(true); setError(null);
    try {
      const settings = await settingsGet();
      const value = settings.proxy_chain ?? defaultProxyChain();
      if (request !== sequence.current) return;
      setConfig(value);
      if (probe) {
        setResult(null);
        const next = await proxyChainTest(value.enabled ? "system" : "local", value);
        if (request === sequence.current) setResult(next);
      }
    } catch (e) { if (request === sequence.current) setError(errorText(e)); }
    finally { if (request === sequence.current) setBusy(false); }
  };
  useEffect(() => {
    alive.current = true; void refresh(false);
    return () => { alive.current = false; lifetime.current++; sequence.current++; clearTimeout(timer.current); };
  }, []);
  useEffect(() => {
    if (!open) return;
    void refresh(true);
    const dismiss = (event: PointerEvent) => {
      const target = event.target as Element | null;
      // Select renders its listbox in a portal. Treat that child overlay as
      // part of this control, otherwise its option click dismisses the
      // parent popover before Select can commit the new source.
      if (insideOwnedSelect(root.current, target) || target?.closest?.('[role="listbox"], [data-overlay-branch]')) return;
      if (!root.current?.contains(target)) setOpen(false);
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing) return;
      if (hasOpenOwnedSelect(root.current) || insideOwnedSelect(root.current, document.activeElement)) return;
      event.preventDefault(); event.stopPropagation(); setOpen(false); trigger.current?.focus();
    };
    document.addEventListener("pointerdown", dismiss);
    document.addEventListener("keydown", escape);
    return () => { document.removeEventListener("pointerdown", dismiss); document.removeEventListener("keydown", escape); };
  }, [open]);
  const saveRoute = async () => {
    if (writePending.current || !draft) return;
    const generation = lifetime.current;
    writePending.current = true;
    ++sequence.current; setSaving(true); setBusy(false); setError(null); setResult(null);
    let saved = false;
    try {
      const settings = await settingsGet();
      const value = { ...(settings.proxy_chain ?? defaultProxyChain()), ...draft, invalid: false };
      await settingsSave({ ...settings, proxy_chain: value });
      if (!alive.current || generation !== lifetime.current) return;
      const { password, hy2_obfs_password, ...publicValue } = value;
      setConfig({
        ...publicValue,
        password_saved: password === undefined ? publicValue.password_saved : Boolean(password),
        hy2_obfs_password_saved: hy2_obfs_password === undefined ? publicValue.hy2_obfs_password_saved : Boolean(hy2_obfs_password),
      });
      setDraft(null);
      saved = true;
    } catch (e) { if (alive.current && generation === lifetime.current) setError(errorText(e)); }
    finally { writePending.current = false; if (alive.current && generation === lifetime.current) setSaving(false); }
    if (saved && alive.current && generation === lifetime.current) {
      setOpen(false);
      trigger.current?.focus();
      void refresh(true);
    }
  };

  const editRoute = (patch: Partial<ProxyChainSettings>) => {
    setDraft((current) => ({ ...current, ...patch }));
    setError(null);
  };
  const editing = config ? { ...config, ...draft } : null;
  const manual = editing !== null && isManualFirstHop(editing);
  const canSave = Boolean(draft && editing && (
    !editing.enabled || (manual ? !portInvalid && editing.host.trim() && editing.port > 0
      : editing.mode !== "selected" || editing.selected_proxy_id)
  ));
  const keepOpen = () => { clearTimeout(timer.current); setOpen(true); };
  const failure = result ? proxyChainErrorText(t, result.kind === "local" ? result.local_network : result.system_proxy)
    ?? proxyChainErrorText(t, { code: result.exit_error_code, message: result.exit_error, route_ready: result.route_ready }) : null;
  const active = Boolean(config?.enabled);
  return <div ref={root} className="relative flex items-center" data-proxy-quick
    onMouseEnter={keepOpen}
    onMouseLeave={(event) => {
      // The Select list is portalled outside the root. Keep this surface open
      // while the pointer moves from its field into that list.
      const next = event.relatedTarget as Element | null;
      if (draft || insideOwnedSelect(root.current, next) || next?.closest?.('[role="listbox"], [data-overlay-branch]')) return;
      timer.current = setTimeout(() => {
        const focused = document.activeElement;
        if (!root.current?.contains(focused) && !insideOwnedSelect(root.current, focused)) setOpen(false);
      }, 250);
    }}>
    <Button ref={trigger} size="xsmall" mode="stroke" variant="neutral" leftIcon={<span className="relative flex">
      <RouteIcon className="size-3.5" /><StatusDot tone={active ? "success" : "outline"} className="absolute -right-1 -bottom-1" />
    </span>}
      aria-expanded={open} aria-controls={id} aria-haspopup="dialog" onClick={keepOpen}>
      {active ? t("proxyQuick.enabled") : t("proxyQuick.disabled")}
    </Button>
    {open && <div id={id} role="dialog" aria-label={t("proxyQuick.title")}
      className="absolute right-0 top-full z-(--layer-overlay) mt-1.5 w-[min(460px,calc(var(--viewport-w)-24px))] max-w-[calc(var(--viewport-w)-24px)] rounded-surface bg-bg-popover p-4 shadow-(--shadow-float) white-surface">
      {editing && <div className="flex flex-col gap-2" data-proxy-quick-route>
        <FirstHopSourceField config={editing} disabled={saving} onChange={editRoute} />
        {manual && <ManualFirstHopFields config={editing} disabled={saving} onChange={editRoute} onPortInvalid={setPortInvalid} />}
        {draft && <div className="flex justify-end gap-2">
          <Button size="xsmall" mode="ghost" variant="neutral" disabled={saving}
            onClick={() => { setDraft(null); setPortInvalid(false); setError(null); }}>{t("kit.cancel")}</Button>
          <Button size="xsmall" variant="neutral" disabled={!canSave || saving} isLoading={saving}
            onClick={() => void saveRoute()}>{t("editProxy.save")}</Button>
        </div>}
      </div>}
      <p className="my-2 text-ui">{active ? t("proxyQuick.firstExit") : t("proxyQuick.localExit")}</p>
      <div role="status" aria-live="polite" className="text-help text-text-sub-600">
        {busy ? t("proxyQuick.checking") : result?.exit_ip ? <>
          <div className="text-body text-text-strong-950" data-quick-ip>{result.exit_ip}</div>
          <div>{result.exit_geo ? [result.exit_geo.country, result.exit_geo.region, result.exit_geo.city].filter(Boolean).join(" / ") : t("proxyQuick.noRegion")}</div>
          <div>{t("proxyQuick.checkedAt", { time: fmtTs(result.tested_at) })}</div>
        </> : t("proxyQuick.noResult")}
      </div>
      {(error || failure) && <p role="alert" className={`my-2 text-help ${!error && result?.route_ready === true && (result.exit_error_code === "proxy_chain_profile_geo_failed" || result.exit_error_code === "proxy_chain_system_geo_failed") ? "text-warning-text" : "text-error-text"}`}>{error || failure}</p>}
      <div className="mt-3 flex items-center justify-between gap-2">
        <Button size="xsmall" mode="ghost" variant="neutral" disabled={busy || saving} onClick={() => void refresh(true)}>{t("proxyQuick.refresh")}</Button>
        <Button size="xsmall" mode="ghost" variant="neutral" disabled={saving} onClick={() => { setOpen(false); void useNav.getState().openSettings("proxy"); }}>{t("proxyQuick.settings")}</Button>
      </div>
    </div>}
  </div>;
}
