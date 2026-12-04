import { useEffect, useRef, useState, type ReactNode } from "react";
import { Button, DialogModal, Input, Textarea, Tooltip, usePresence, useLatched, type MenuItem } from "@proxyshard/shardx-ui-kit";
import { SelectField } from "../../shared/ui/SelectField";
import { useGpuCompat, useGpuCompatReady, verdictsLoaded } from "../../shared/model/gpuCompat";
import { useNav } from "../../shared/model/navigation";
import { useT } from "../../shared/i18n";
import { useDialogLife } from "../../shared/lib/useDialogLife";
import { pageTitle, refocusIfLost } from "../../shared/lib/focus";
import { fmtTs } from "../../shared/lib/utils";
import { rowActionIcons } from "../../shared/ui/rowActionIcons";
import { PeekBody, PeekHeader, PeekPanel, PeekSection } from "../../shared/ui/peek";
import { fingerprintObserveRuntime, fingerprintOs, useFingerprint, type FingerprintEntry } from "../../entities/fingerprint";
import { automationAttached } from "../../entities/automation";
import { processList, profileGet, profileList, type ProfileMeta } from "../../entities/profile";
import { IncompatibleExplainer, IncompatibleWarningModal } from "../../features/gpu-compat";
import { openProfileForm } from "../../features/profile-form";
import { toast } from "../../shared/model/toast";
import { ApplyFingerprint } from "./ApplyFingerprint";

/// Puts the keyboard back on a fingerprint's card: its grid item, the element
/// that takes focus (F27). A card a filter hid is not there to return to: the
/// grid's one Tab stop takes it, else the page title (PC-080).
export function focusFingerprintCard(id: string) {
  requestAnimationFrame(() => {
    const card = document.querySelector<HTMLElement>(`[data-fingerprint-id="${CSS.escape(id)}"]`)?.closest<HTMLElement>("[data-row-id]");
    (card ?? document.querySelector<HTMLElement>("main [data-row-id][tabindex='0']") ?? pageTitle())?.focus();
  });
}

/** The card after this one in the library as shown, or the one before. */
function neighbourCard(id: string): string | null {
  const ids = [...document.querySelectorAll<HTMLElement>("[data-fingerprint-id]")].map((el) => el.dataset.fingerprintId!);
  const at = ids.indexOf(id);
  return at < 0 ? null : ids[at + 1] ?? ids[at - 1] ?? null;
}

/// The side panel for one library fingerprint: what it claims, whether this
/// machine can back it, and "New profile from this" in its header. The shell
/// (frame, header, sections, the way in and out) is every Peek's (F1).
export function FingerprintPeek() {
  const t = useT();
  const peekId = useFingerprint((s) => s.peekId);
  const closePeek = useFingerprint((s) => s.closePeek);
  const entry = useFingerprint((s) => (peekId ? s.items.find((e) => e.id === peekId) : undefined));
  const [editing, setEditing] = useState(false);

  // The fingerprint left the library (removed): Peek goes with it.
  const shownId = useRef<string | null>(null);
  useEffect(() => {
    if (entry) shownId.current = entry.id;
    else if (peekId && shownId.current === peekId) closePeek();
  }, [peekId, entry, closePeek]);
  useEffect(() => setEditing(false), [peekId]);

  // Kept through the exit: the panel leaves showing what it showed (FEEL-02).
  const open = peekId && entry ? entry : null;
  const presence = usePresence(open?.id ?? null, { maxExitMs: 250 });
  const shown = useLatched(open);
  if (!presence.mounted || !shown) return null;
  const close = () => { closePeek(); focusFingerprintCard(shown.id); };

  return (
    <PeekPanel kind="fingerprint" label={t("fingerprintPeek.label", { name: shown.label })} presence={presence}>
      {/* Keyed: a wait or a warning for one fingerprint never carries to the next. */}
      <FingerprintPeekHeader key={shown.id} entry={shown} onClose={close} />
      <PeekBody>
        <PeekSection id="details" title={t("fingerprintPeek.details")}>
          {editing ? <PayloadEditor entry={shown} onDone={() => setEditing(false)} /> : <Details entry={shown} onEdit={() => setEditing(true)} />}
        </PeekSection>
        <PeekSection id="tags" title={t("fingerprintPeek.tags")}><Tags entry={shown} /></PeekSection>
        <PeekSection id="field-checks" title={t("fingerprintPeek.fieldChecks")}><FieldChecks key={shown.id} entry={shown} /></PeekSection>
        <ObservedValues entry={shown} />
        <PeekSection id="compat" title={t("fingerprintPeek.compat")}><Compat entry={shown} /></PeekSection>
      </PeekBody>
    </PeekPanel>
  );
}

function FieldChecks({ entry }: { entry: FingerprintEntry }) {
  const t = useT();
  const fields = [
    ["webgl", t("fingerprintPeek.gpu")],
    ["webrtc", "WebRTC"],
    ["canvas", "Canvas"],
    ["fonts", t("fingerprintPeek.fieldFonts")],
    ["navigator", t("fingerprintPeek.fieldLanguage")],
    ["timezone", t("fingerprintPeek.fieldTimezone")],
    ["screen", t("fingerprintPeek.screen")],
  ] as const;
  const labels = {
    missing: t("fingerprintPeek.fieldMissing"),
    structure_valid: t("fingerprintPeek.fieldValid"),
    invalid: t("fingerprintPeek.fieldInvalid"),
  };
  const runtimeLabels = {
    missing: t("fingerprintPeek.runtimeCheckMissing"),
    valid: t("fingerprintPeek.runtimeCheckValid"),
    invalid: t("fingerprintPeek.runtimeCheckInvalid"),
  };
  const sourceLabels = {
    imported: t("fingerprintPeek.fieldImportedSource"),
    runtime_observed: t("fingerprintPeek.fieldRuntimeObservedSource"),
    unavailable: t("fingerprintPeek.fieldUnavailableSource"),
  };
  const statusLabels = {
    claimed: t("fingerprintPeek.fieldClaimedStatus"),
    observed: t("fingerprintPeek.fieldObservedStatus"),
    unavailable: t("fingerprintPeek.fieldUnavailableStatus"),
  };
  return (
    <>
      <p className="m-0 mb-2 text-secondary text-text-soft-400">{t("fingerprintPeek.fieldSource")}</p>
      {entry.builtin ? (
        <p className="m-0 mb-2 text-secondary text-text-soft-400">
          {t("fingerprintPeek.builtinRuntimeObservation")}
        </p>
      ) : (
        <RuntimeObservation entry={entry} />
      )}
      <dl className="m-0 grid grid-cols-[minmax(0,1fr)_auto] gap-x-3 gap-y-1 text-secondary">
        {fields.map(([field, label]) => {
          const status = entry.field_checks?.[field];
          const source = entry.field_sources?.[field] ?? "unavailable";
          const provenance = entry.field_status?.[field]
            ?? (source === "runtime_observed" ? "observed" : source === "imported" ? "claimed" : "unavailable");
          return (
            <div key={field} className="contents">
              <dt>{label}</dt>
              <dd className="m-0">
                {status ? labels[status] : t("fingerprintPeek.notChecked")}
                <span className="ms-1 text-text-soft-400" data-field-status={provenance}>
                  [{statusLabels[provenance]}]
                </span>
                <span className="ms-1 text-text-soft-400">({sourceLabels[source]})</span>
                {entry.runtime_checks?.[field] && (
                  <span className="ms-1 text-text-soft-400">
                    {runtimeLabels[entry.runtime_checks[field]]}
                  </span>
                )}
              </dd>
            </div>
          );
        })}
      </dl>
    </>
  );
}

function ObservedValues({ entry }: { entry: FingerprintEntry }) {
  const t = useT();
  const { navigator, timezone, screen, webgl, webrtc, canvas, fonts } = entry.runtime_observed ?? {};
  const source = entry.runtime_observation_source;
  const listText = (value: unknown) => Array.isArray(value)
    ? value.filter((item: unknown) => typeof item === "string" && item.length > 0).join(", ")
    : undefined;
  const dimensions = (width: unknown, height: unknown) =>
    typeof width === "number" && typeof height === "number"
      ? t("fingerprintPeek.runtimeDimensions", { w: width, h: height })
      : undefined;
  const webrtcProbe: unknown = webrtc?.candidate_probe;
  const iceComplete = webrtcProbe === "completed" && webrtc?.ice_gathering_state === "complete";
  const probeLabel = webrtc && (
    iceComplete ? t("fingerprintPeek.runtimeProbeSampled")
    : webrtcProbe === "timeout" ? t("fingerprintPeek.runtimeProbeTimedOut")
    : webrtcProbe === "error" ? t("fingerprintPeek.runtimeProbeFailed")
    : webrtcProbe === "completed" ? t("fingerprintPeek.runtimeProbeCompletionUnknown")
    : t("fingerprintPeek.runtimeUnavailable")
  );
  const checkedFonts = listText(fonts?.available);
  const rows: [string, unknown][] = [
    [t("fingerprintPeek.runtimeSampleProfile"), source?.profile_name],
    [t("fingerprintPeek.runtimeSampleProfileId"), source?.profile_id],
    [t("fingerprintPeek.runtimeSampleTime"), source && fmtTs(source.observed_at)],
    [t("fingerprintPeek.fieldLanguage"), navigator?.language],
    [t("fingerprintPeek.runtimeLanguages"), listText(navigator?.languages)],
    [t("fingerprintPeek.fieldTimezone"), timezone?.timezone],
    [t("fingerprintPeek.screen"), dimensions(screen?.width, screen?.height)],
    [t("fingerprintPeek.runtimeAvailableScreen"), dimensions(screen?.avail_width, screen?.avail_height)],
    [t("fingerprintPeek.runtimeColorDepth"), screen?.color_depth],
    [t("fingerprintPeek.runtimePixelDepth"), screen?.pixel_depth],
    [t("fingerprintPeek.runtimePixelRatio"), screen?.device_pixel_ratio],
    [t("fingerprintPeek.runtimeWebglVendor"), webgl?.vendor],
    [t("fingerprintPeek.runtimeWebglRenderer"), webgl?.renderer],
    [t("fingerprintPeek.runtimeWebrtcProbe"), probeLabel],
    [t("fingerprintPeek.runtimeWebrtcCandidateCount"), iceComplete ? webrtc?.candidate_count : undefined],
    [t("fingerprintPeek.runtimeWebrtcCandidateTypes"), iceComplete ? listText(webrtc?.candidate_types) : undefined],
    [t("fingerprintPeek.runtimeCanvasHash"), canvas?.supported === false ? t("fingerprintPeek.runtimeUnavailable") : canvas?.hash],
    [t("fingerprintPeek.runtimeFontChecks"), checkedFonts === "" ? t("fingerprintPeek.runtimeNoFontsPassed") : checkedFonts],
  ];
  const observed = rows.filter((row): row is [string, string | number] => {
    const value = row[1];
    return typeof value === "number" || (typeof value === "string" && value.length > 0);
  });
  if (observed.length === 0) return null;
  return (
    <PeekSection id="runtime-values" title={t("fingerprintPeek.runtimeLastObservation")}>
      <FingerprintValues rows={observed} />
      {checkedFonts !== undefined && (
        <p className="m-0 text-secondary text-text-soft-400">{t("fingerprintPeek.runtimeFontCheckHelp")}</p>
      )}
    </PeekSection>
  );
}

type RuntimeSession = { profile_id: string; pid: number; uptime_ms: number; cdp?: { port: number } };

function RuntimeObservation({ entry }: { entry: FingerprintEntry }) {
  const t = useT();
  const reload = useFingerprint((s) => s.reload);
  const [open, setOpen] = useState(false);
  const [profiles, setProfiles] = useState<ProfileMeta[]>([]);
  const [sessions, setSessions] = useState<RuntimeSession[]>([]);
  const [selected, setSelected] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const alive = useRef(true);
  useEffect(() => () => { alive.current = false; }, []);

  const load = async () => {
    setError(null);
    setBusy(true);
    try {
      const [rows, running] = await Promise.all([profileList(), processList()]);
      const withCdp = await Promise.all(
        (running as RuntimeSession[])
          .filter((session) => session.cdp)
          .map(async (session) => {
            try {
              const [attached, profile] = await Promise.all([
                automationAttached(session.profile_id),
                profileGet(session.profile_id),
              ]);
              return attached && profile?._meta?.gpu_preset_id === entry.id ? session : null;
            } catch {
              return null;
            }
          }),
      ).then((items) => items.filter((session): session is RuntimeSession => session !== null));
      if (!alive.current) return;
      setProfiles(rows);
      setSessions(withCdp);
      setSelected((current) => current && withCdp.some((session) => session.profile_id === current)
        ? current
        : withCdp[0]?.profile_id ?? "");
      setOpen(true);
    } catch (cause) {
      if (alive.current) setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      if (alive.current) setBusy(false);
    }
  };

  const observe = async () => {
    if (!selected) return;
    setBusy(true);
    setError(null);
    try {
      await fingerprintObserveRuntime(selected, entry.id);
      await reload();
      if (alive.current) setOpen(false);
    } catch (cause) {
      if (alive.current) setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      if (alive.current) setBusy(false);
    }
  };

  const profileName = new Map(profiles.map((profile) => [profile.id, profile.name]));
  const sessionOptions = sessions.map((session) => ({
    value: session.profile_id,
    label: `${profileName.get(session.profile_id) ?? session.profile_id} (PID ${session.pid})`,
  }));
  return (
    <>
      <div className="mb-3 flex flex-col gap-2 rounded-control bg-bg-weak-50 p-2">
        <p className="m-0 text-secondary text-text-sub-600">{t("fingerprintPeek.runtimeObservationHelp")}</p>
        <Button variant="neutral" mode="stroke" size="xsmall" isLoading={busy && !open} onClick={() => void load()}>
          {t("fingerprintPeek.observeRuntime")}
        </Button>
        {error && <p className="m-0 text-secondary text-error-text" role="alert">{error}</p>}
      </div>
      <DialogModal
        open={open}
        onClose={() => setOpen(false)}
        title={t("fingerprintPeek.runtimeObservationTitle")}
        confirmLabel={t("fingerprintPeek.observeRuntime")}
        onConfirm={() => void observe()}
        isLoading={busy}
        isDisabled={busy || !selected}
        cancelLabel={t("kit.cancel")}
        onCancel={() => setOpen(false)}
      >
        <div className="flex flex-col gap-3 py-4">
          <p className="m-0 text-secondary text-text-sub-600">{t("fingerprintPeek.runtimeObservationChoose")}</p>
          <SelectField
            label={t("fingerprintPeek.runtimeObservationProfile")}
            value={selected}
            placeholder={t("common.noResults")}
            disabled={busy || sessionOptions.length === 0}
            options={sessionOptions}
            onChange={setSelected}
          />
          {sessions.length === 0 && <p className="m-0 text-secondary text-text-soft-400">{t("common.noResults")}</p>}
          {error && <p className="m-0 text-secondary text-error-text" role="alert">{error}</p>}
        </div>
      </DialogModal>
    </>
  );
}

function Tags({ entry }: { entry: FingerprintEntry }) {
  const t = useT();
  const saveTags = useFingerprint((s) => s.saveTags);
  const [value, setValue] = useState((entry.tags ?? []).join(", "));
  const [saving, setSaving] = useState(false);
  useEffect(() => setValue((entry.tags ?? []).join(", ")), [entry.id, entry.tags]);
  const save = async () => {
    const tags = value.split(",").map((tag) => tag.trim()).filter(Boolean);
    setSaving(true);
    try { await saveTags(entry.id, tags); } finally { setSaving(false); }
  };
  return (
    <div className="flex flex-col gap-2">
      <Input
        label={t("fingerprintPeek.tagsInput")}
        value={value}
        placeholder={t("fingerprintPeek.tagsPlaceholder")}
        onChange={(e) => setValue(e.target.value)}
        onKeyDown={(e) => { if (e.key === "Enter") void save(); }}
      />
      <Button variant="neutral" mode="stroke" size="xsmall" isLoading={saving} onClick={() => void save()}>
        {t("fingerprintPeek.saveTags")}
      </Button>
    </div>
  );
}

function FingerprintPeekHeader({ entry, onClose }: { entry: FingerprintEntry; onClose: () => void }) {
  const t = useT();
  const remove = useFingerprint((s) => s.remove);
  const copyJson = useFingerprint((s) => s.copyJson);
  const { start, busy, warning } = useNewProfileFrom(entry);
  // The Fingerprint Peek's own menu (R9): a built-in one says why it can't go.
  const menuItems: MenuItem[] = [
    { label: t("fingerprintLibrary.export"), onSelect: () => void copyJson(entry) },
    entry.builtin
      ? { label: t("fingerprintPeek.removeItem"), icon: rowActionIcons.trash({ className: "size-3.5" }), disabled: true, hint: t("fingerprintPeek.builtin"), onSelect: () => {} }
      : {
          label: t("fingerprintPeek.removeItem"), icon: rowActionIcons.trash({ className: "size-3.5" }), danger: true,
          // Removed, its card and its Peek go: the keyboard goes to the next
          // card, else the one before, not to the page (Pair 18 review,
          // M12); the last one gone, to the page title (PC-080).
          onSelect: () => {
            const next = neighbourCard(entry.id);
            void remove(entry.id).then((gone) => {
              if (!gone) return;
              if (next) focusFingerprintCard(next);
              else refocusIfLost(pageTitle);
            });
          },
        },
  ];
  return (
    <>
      <PeekHeader
        subject={entry.id}
        title={<h2 className="m-0 min-w-0 truncate text-panel-title text-text-strong-950">{entry.label}</h2>}
        primary={
          // Short beside the title, so a long fingerprint name stays whole;
          // the spoken name says what it starts from (G3, WCAG 2.5.3).
          <Button variant="primary" mode="lighter" size="3xsmall" isLoading={busy} onClick={() => void start()} aria-label={t("fingerprintPeek.newProfile")}>
            {t("fingerprintPeek.newProfileShort")}
          </Button>
        }
        menuItems={menuItems}
        menuLabel={t("pageHeader.more")}
        closeLabel={t("peek.close")}
        onClose={onClose}
      />
      {warning}
    </>
  );
}

/// "New profile from this": waits for this machine's GPU check, asks first
/// when the machine can't back the fingerprint, then opens the new-profile
/// form on the Profiles page with this fingerprint chosen. Nothing is made
/// until Create profile (manual save). A card's menu runs it too.
export function useNewProfileFrom(entry: FingerprintEntry) {
  const closePeek = useFingerprint((s) => s.closePeek);
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  // One opening per press, even while this machine's GPU check still runs.
  const running = useRef(false);
  const compat = useGpuCompat((s) => s.byId[entry.id]);
  // The question stays mounted, with the verdict it showed, through its exit (FEEL-01).
  const askLife = useDialogLife(asking);
  const compatShown = useLatched(compat);

  const create = async () => {
    // The Profiles page, as New profile anywhere goes there; an open editor with unsaved changes may keep us here.
    const there = await useNav.getState().setSection("profiles");
    running.current = false;
    setBusy(false);
    if (!there) return;
    closePeek();
    openProfileForm({ mode: "create", tab: "basics", preset: { gpu_preset_id: entry.id } });
  };
  // Decided on this machine's verdict if it comes within a second; a hung check does not hold the form.
  const start = async () => {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    await verdictsLoaded();
    const { byId, suppressed } = useGpuCompat.getState();
    const verdict = byId[entry.id];
    if (verdict && !verdict.compatible && !suppressed) {
      running.current = false;
      setBusy(false);
      setAsking(true);
      return;
    }
    await create();
  };
  const warning = askLife.mounted && compatShown ? (
    <IncompatibleWarningModal
      key={askLife.session}
      open={asking}
      compat={compatShown}
      onKeep={() => { setAsking(false); running.current = true; void create(); }}
      onCancel={() => setAsking(false)}
    />
  ) : null;
  return { start, busy, warning };
}

function FingerprintValues({ rows }: { rows: [string, ReactNode][] }) {
  return (
    <dl className="m-0 grid grid-cols-[auto_1fr] items-baseline gap-x-4 gap-y-[14px]">
      {rows.map(([label, value]) => (
        <div key={label} className="contents">
          <dt className="text-secondary text-text-soft-400">{label}</dt>
          <dd data-selectable className="m-0 min-w-0 break-words text-ui text-text-strong-950">{value}</dd>
        </div>
      ))}
    </dl>
  );
}

function Details({ entry, onEdit }: { entry: FingerprintEntry; onEdit: () => void }) {
  const t = useT();
  const nav = entry.payload?.navigator ?? {};
  const screen = entry.payload?.screen ?? {};
  const rows: [string, ReactNode][] = [
    [t("fingerprintPeek.os"), fingerprintOs(entry)],
    [t("fingerprintPeek.chrome"), entry.chrome || "—"],
    [t("fingerprintPeek.gpu"), entry.gpu || "—"],
    [t("fingerprintPeek.screen"), screen.width && screen.height
      // device_pixel_ratio is the FingerprintConfig field.
      ? t("fingerprintPeek.screenValue", { w: screen.width, h: screen.height, r: screen.device_pixel_ratio ?? screen.pixel_ratio ?? 1 })
      : "—"],
    [t("fingerprintPeek.cores"), nav.hardware_concurrency ?? "—"],
    [t("fingerprintPeek.memory"), nav.device_memory ? t("fingerprintPeek.memoryValue", { n: nav.device_memory }) : "—"],
  ];
  return (
    <>
      <FingerprintValues rows={rows} />
      {nav.user_agent && (
        <div className="flex flex-col gap-[6px]">
          <span className="text-secondary text-text-soft-400">{t("fingerprintPeek.userAgent")}</span>
          <p data-selectable className="m-0 [overflow-wrap:anywhere] rounded-control bg-bg-weak-50 p-2 text-mono leading-[18px] text-text-sub-600">{nav.user_agent}</p>
        </div>
      )}
      <div className="flex flex-wrap gap-2">
        <Tooltip content={t("fingerprintPeek.builtinEdit")} disabled={!entry.builtin}>
          <Button
            variant="neutral"
            mode="stroke"
            size="xsmall"
            disabled={entry.builtin}
            onClick={onEdit}
          >
            {t("fingerprintPeek.editJson")}
          </Button>
        </Tooltip>
        <ApplyFingerprint key={entry.id} entry={entry} />
      </div>
    </>
  );
}

function PayloadEditor({ entry, onDone }: { entry: FingerprintEntry; onDone: () => void }) {
  const t = useT();
  const updatePayload = useFingerprint((s) => s.updatePayload);
  const rollbackPayload = useFingerprint((s) => s.rollbackPayload);
  const [value, setValue] = useState(() => JSON.stringify(entry.payload, null, 2));
  const [saving, setSaving] = useState(false);
  const save = async () => {
    setSaving(true);
    try {
      JSON.parse(value);
      await updatePayload(entry.id, value);
      onDone();
    } catch (error) {
      // Parse errors and backend validation errors both stay in the editor so
      // the user can correct the payload without losing their draft.
      if (error instanceof SyntaxError) {
        toast.fail({ title: t("fingerprintPeek.invalidJson") });
      }
    } finally {
      setSaving(false);
    }
  };
  const rollback = async () => {
    setSaving(true);
    try {
      await rollbackPayload(entry.id);
      onDone();
    } catch {
      // The store reports the backend error. Keep the editor open so the
      // current payload is still available to the user.
    } finally {
      setSaving(false);
    }
  };
  return (
    <div className="flex flex-col gap-2">
      <Textarea
        label={t("fingerprintPeek.editJson")}
        rows={14}
        className="mono w-full"
        value={value}
        onChange={(e) => setValue(e.target.value)}
      />
      <div className="flex gap-2">
        <Button variant="primary" size="xsmall" isLoading={saving} onClick={() => void save()}>{t("fingerprintPeek.saveJson")}</Button>
        <Button variant="neutral" mode="stroke" size="xsmall" disabled={saving} onClick={() => void rollback()}>{t("fingerprintPeek.rollbackJson")}</Button>
        <Button variant="neutral" mode="stroke" size="xsmall" disabled={saving} onClick={onDone}>{t("fingerprintPeek.cancelEdit")}</Button>
      </div>
    </div>
  );
}

function Compat({ entry }: { entry: FingerprintEntry }) {
  const t = useT();
  useGpuCompatReady();
  const loaded = useGpuCompat((s) => s.loaded);
  const compat = useGpuCompat((s) => s.byId[entry.id]);
  // No verdict is not a clean one: say so rather than "can run it".
  if (!loaded || !compat) return <p className="m-0 text-secondary text-text-soft-400">{t("fingerprintPeek.notChecked")}</p>;
  if (compat.compatible) return <p className="m-0 text-secondary text-success-text">{t("fingerprintPeek.compatible")}</p>;
  return <IncompatibleExplainer compat={compat} />;
}
