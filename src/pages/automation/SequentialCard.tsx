import { useEffect, useRef, useState } from "react";
import { Button, Card, IconButton, Input } from "@proxyshard/shardx-ui-kit";
import {
  sequentialResume,
  sequentialRetryFailed,
  sequentialStart,
  sequentialStatus,
  sequentialStop,
  type SequentialFailurePolicy,
  type SequentialState,
} from "../../entities/automation";
import { useProfile } from "../../entities/profile";
import { ChevronDownIcon, CloseIcon } from "../../shared/icons";
import { useT } from "../../shared/i18n";
import { toast } from "../../shared/model/toast";
import { NumField } from "../../shared/ui/NumField";
import { SelectField } from "../../shared/ui/SelectField";

const initial = {
  start: 1,
  end: 1,
  url: "https://example.com/",
  wait_seconds: 15,
  start_timeout_seconds: 90,
  navigation_timeout_seconds: 60,
  on_failure: "continue" as SequentialFailurePolicy,
};

const MAX_PROFILES = 1000;
const DRAFT_KEY = "shyshard.automation.sequential-draft";

type Selection = "range" | "ordered";
type Draft = {
  config: typeof initial;
  selection: Selection;
  profileIds: string[];
};

function readDraft(): Draft {
  const fallback: Draft = { config: initial, selection: "range", profileIds: [] };
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(DRAFT_KEY) ?? "null");
    if (!raw || typeof raw !== "object") return fallback;
    const value = raw as Partial<Draft>;
    const saved = value.config;
    const config: typeof initial = saved && typeof saved === "object"
      ? {
          start: Number.isFinite(saved.start) ? saved.start : initial.start,
          end: Number.isFinite(saved.end) ? saved.end : initial.end,
          url: typeof saved.url === "string" ? saved.url : initial.url,
          wait_seconds: Number.isFinite(saved.wait_seconds) ? saved.wait_seconds : initial.wait_seconds,
          start_timeout_seconds: Number.isFinite(saved.start_timeout_seconds)
            ? saved.start_timeout_seconds
            : initial.start_timeout_seconds,
          navigation_timeout_seconds: Number.isFinite(saved.navigation_timeout_seconds)
            ? saved.navigation_timeout_seconds
            : initial.navigation_timeout_seconds,
          on_failure: saved.on_failure === "pause" ? "pause" : initial.on_failure,
        }
      : initial;
    return {
      config,
      selection: value.selection === "ordered" ? "ordered" : "range",
      profileIds: Array.isArray(value.profileIds)
        ? value.profileIds.filter((id): id is string => typeof id === "string").slice(0, MAX_PROFILES)
        : [],
    };
  } catch {
    return fallback;
  }
}

function phaseLabel(t: ReturnType<typeof useT>, phase: string) {
  if (phase.startsWith("waiting ")) return t("sequential.waiting");
  switch (phase) {
    case "starting": return t("status.starting");
    case "navigating": return t("sequential.navigating");
    case "stopping": return t("status.stopping");
    case "stopped": return t("sequential.stopped");
    case "paused": return t("sequential.pausedAfterFailure");
    case "interrupted": return t("sequential.interrupted");
    case "cleanup failed": return t("sequential.cleanupFailed");
    default: return null;
  }
}

export function SequentialCard() {
  const t = useT();
  const profiles = useProfile((s) => s.profiles);
  const [draft] = useState(readDraft);
  const [config, setConfig] = useState(draft.config);
  const [selection, setSelection] = useState<Selection>(draft.selection);
  const [profileIds, setProfileIds] = useState<string[]>(draft.profileIds);
  const [state, setState] = useState<SequentialState | null>(null);
  const [pending, setPending] = useState(false);
  const aliveRef = useRef(true);

  useEffect(() => {
    try {
      localStorage.setItem(DRAFT_KEY, JSON.stringify({ config, selection, profileIds }));
    } catch {
      // Private windows may not provide writable local storage.
    }
  }, [config, selection, profileIds]);

  useEffect(() => {
    aliveRef.current = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const read = () => {
      void sequentialStatus(true).then((next) => {
        if (!aliveRef.current) return;
        setState(next);
        const busy = !!next?.running || next?.current_id != null;
        timer = setTimeout(read, busy ? 800 : 2500);
      }).catch(() => {
        if (aliveRef.current) timer = setTimeout(read, 2500);
      });
    };
    read();
    return () => { aliveRef.current = false; clearTimeout(timer); };
  }, []);

  const active = !!state?.running || state?.current_id != null;
  const disabled = active || pending;
  const retryable = state?.retryable_failed ?? 0;
  const remaining = state && !state.archived ? state.total - state.completed - state.failed : 0;
  const phase = state && phaseLabel(t, state.phase);
  const selectedIds = new Set(profileIds);
  const profilesById = new Map(profiles.map((profile) => [profile.id, profile]));
  const queuedProfilesExist = profileIds.length > 0 && profileIds.every((id) => profilesById.has(id));
  const update = <K extends keyof typeof initial>(key: K, value: (typeof initial)[K]) =>
    setConfig((current) => ({ ...current, [key]: value }));

  const act = async (operation: () => Promise<void>, errorTitle: string) => {
    setPending(true);
    try {
      await operation();
    } catch (error) {
      toast.fail({ title: errorTitle, detail: error });
    } finally {
      try {
        const next = await sequentialStatus(true);
        if (aliveRef.current) setState(next);
      } catch {
        // Polling will refresh the last known status when the launcher responds.
      }
      if (aliveRef.current) setPending(false);
    }
  };

  const start = () => {
    const { start, end, ...settings } = config;
    const targets = selection === "range" ? { start, end } : { profile_ids: profileIds };
    return act(() => sequentialStart({ ...settings, ...targets }), t("sequential.startFailed"));
  };

  const move = (from: number, to: number) => setProfileIds((ids) => {
    const next = [...ids];
    const [id] = next.splice(from, 1);
    next.splice(to, 0, id);
    return next;
  });

  return (
    <Card className="mb-3 p-4" data-sequential-card>
      <form onSubmit={(event) => {
        event.preventDefault();
        if (!disabled && (selection === "range" || queuedProfilesExist)) void start();
      }}>
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0">
            <h2 className="m-0 text-section-title">{t("sequential.title")}</h2>
            <p className="m-0 mt-1 text-secondary text-text-soft-400">{t("sequential.help")}</p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            {active ? (
              <Button type="button" variant="neutral" mode="stroke" size="xsmall" disabled={pending} onClick={() => void act(sequentialStop, t("sequential.stopFailed"))}>
                {t("sequential.stop")}
              </Button>
            ) : (
              <>
                {remaining > 0 && (
                  <Button type="button" variant="neutral" mode="stroke" size="xsmall" disabled={pending}
                    onClick={() => void act(sequentialResume, t("sequential.resumeFailed"))}>
                    {t("sequential.resume", { n: remaining })}
                  </Button>
                )}
                {retryable > 0 && (
                  <Button type="button" variant="neutral" mode="stroke" size="xsmall" disabled={pending}
                    onClick={() => void act(sequentialRetryFailed, t("sequential.retryFailed"))}>
                    {t("sequential.retry", { n: retryable })}
                  </Button>
                )}
                <Button type="submit" variant="primary" mode="filled" size="xsmall"
                  disabled={pending || (selection === "ordered" && !queuedProfilesExist)}>
                  {t("sequential.start")}
                </Button>
              </>
            )}
          </div>
        </div>
        <div className="mt-3 grid gap-2 sm:grid-cols-3">
          <SelectField<"range" | "ordered"> label={t("sequential.selection")} value={selection} disabled={disabled} onChange={setSelection}
            options={[
              { value: "range", label: t("sequential.range") },
              { value: "ordered", label: t("sequential.ordered") },
            ]}
          />
          {selection === "range" ? (
            <>
              <NumField min={1} max={4294967295} label={t("sequential.startProfile")} value={config.start} disabled={disabled} onChange={(v) => update("start", v)} />
              <NumField min={config.start} max={Math.min(config.start + MAX_PROFILES - 1, 4294967295)} label={t("sequential.endProfile")} value={config.end} disabled={disabled} onChange={(v) => update("end", v)} />
            </>
          ) : (
            <div className="min-w-0 sm:col-span-2">
              <SelectField label={t("projectEditor.chooseProfile")} value="" disabled={disabled || profileIds.length >= MAX_PROFILES}
                placeholder={t("projectEditor.chooseProfile")} isSearchable searchPlaceholder={t("kit.search")}
                onChange={(id) => setProfileIds((ids) => ids.includes(id) ? ids : [...ids, id])}
                options={profiles.filter(({ id }) => !selectedIds.has(id)).map(({ id, name, folder }) => ({
                  value: id,
                  label: name,
                  hint: folder || undefined,
                }))}
              />
            </div>
          )}
        </div>
        {selection === "ordered" && profileIds.length > 0 && (
          <ol className="m-0 mt-2 max-h-[144px] list-none overflow-y-auto p-0" aria-label={t("sequential.queue")}>
            {profileIds.map((id, index) => (
              <li key={id} className="flex items-center justify-between gap-2 py-0.5">
                <span className="min-w-0 truncate text-secondary">
                  <span className="mr-2 tabular-nums text-text-soft-400">{index + 1}.</span>
                  {profilesById.get(id)?.name ?? id}
                </span>
                <div className="flex shrink-0 gap-1">
                  <IconButton size="2xsmall" label={t("listOrder.moveUp")}
                    icon={<ChevronDownIcon className="size-3.5 rotate-180" />}
                    disabled={disabled || index === 0} onClick={() => move(index, index - 1)} />
                  <IconButton size="2xsmall" label={t("listOrder.moveDown")}
                    icon={<ChevronDownIcon className="size-3.5" />}
                    disabled={disabled || index === profileIds.length - 1} onClick={() => move(index, index + 1)} />
                  <IconButton size="2xsmall" label={t("kit.remove")} icon={<CloseIcon className="size-3.5" />}
                    disabled={disabled} onClick={() => setProfileIds((ids) => ids.filter((entry) => id !== entry))} />
                </div>
              </li>
            ))}
          </ol>
        )}
        <div className="mt-2 grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
          <div className="min-w-0 sm:col-span-2">
            <Input inputSize="xsmall" type="url" label={t("sequential.url")} value={config.url} disabled={disabled} required onChange={(e) => update("url", e.target.value)} />
          </div>
          <NumField min={1} max={86400} label={t("sequential.wait")} value={config.wait_seconds} disabled={disabled} onChange={(v) => update("wait_seconds", v)} />
          <NumField min={1} max={600} label={t("sequential.startTimeout")} value={config.start_timeout_seconds} disabled={disabled} onChange={(v) => update("start_timeout_seconds", v)} />
          <NumField min={1} max={600} label={t("sequential.navigationTimeout")} value={config.navigation_timeout_seconds} disabled={disabled} onChange={(v) => update("navigation_timeout_seconds", v)} />
          <SelectField<SequentialFailurePolicy>
            label={t("sequential.onFailure")}
            value={config.on_failure}
            disabled={disabled}
            onChange={(value) => update("on_failure", value)}
            options={[
              { value: "continue", label: t("sequential.continueOnFailure") },
              { value: "pause", label: t("sequential.pauseOnFailure") },
            ]}
          />
        </div>
        {state && (
          <p className="m-0 mt-2 flex flex-wrap gap-x-2 text-secondary text-text-soft-400" aria-live="polite">
            {state.archived && <span>{t("sequential.archived")}</span>}
            {phase && <span>{phase}</span>}
            {state.total > 0 && (
              <span>{t("sequential.progress", { completed: state.completed, total: state.total, failed: state.failed })}</span>
            )}
            {active && state.current && <span>{state.current}</span>}
          </p>
        )}
        {state?.error && <p role="alert" className="m-0 mt-2 break-words text-secondary text-error-text">{state.error}</p>}
        {state?.history_save_failed && (
          <p role="status" className="m-0 mt-2 text-secondary text-text-soft-400">{t("sequential.historySaveFailed")}</p>
        )}
        {!!state?.results.length && (
          <ul className="m-0 mt-2 max-h-[128px] list-none overflow-y-auto p-0" aria-label={t("sequential.results")}>
            {state.results.map(({ name, status, error, content_bytes }, index) => (
              <li key={index} className="flex flex-wrap items-baseline gap-x-2 py-0.5 text-secondary">
                <span>{name}</span>
                <span className="text-text-soft-400">
                  {status === "completed" ? t("sequential.completed") : status === "failed" ? t("sequential.failed") : t("status.cancelled")}
                </span>
                {content_bytes !== undefined && (
                  <span className="tabular-nums text-text-soft-400">{t("sequential.contentBytes", { n: content_bytes })}</span>
                )}
                {error && <span className="min-w-0 break-words text-text-soft-400">{error}</span>}
              </li>
            ))}
          </ul>
        )}
      </form>
    </Card>
  );
}
