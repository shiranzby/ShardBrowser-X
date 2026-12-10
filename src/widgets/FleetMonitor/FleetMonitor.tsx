import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Button } from "@proxyshard/shardx-ui-kit";
import {
  automationFleet, lastRunOf, sequentialStatus, sequentialStop,
  type RunState, type SequentialState, type WorkerState,
} from "../../entities/automation";
import { processList, profileFocusWindow, profileList } from "../../entities/profile/model/api";
import { useT } from "../../shared/i18n";

const TONE: Record<WorkerState["status"], string> = {
  queued: "text-text-soft-400",
  starting: "text-warning-text",
  running: "text-success-text",
  done: "text-text-sub-600",
  failed: "text-error-text",
  stopped: "text-text-soft-400",
};

type ActiveSequence = Pick<SequentialState, "phase" | "current" | "current_id" | "total" | "completed" | "failed">;
type FleetSnapshot = {
  runs: RunState[];
  sequence: ActiveSequence | null;
  focusableProfiles: string[];
  otherProfiles: { id: string; name: string }[];
};

function sequencePhase(t: ReturnType<typeof useT>, phase: string) {
  if (phase.startsWith("waiting ")) return t("sequential.waiting");
  switch (phase) {
    case "starting": return t("status.starting");
    case "navigating": return t("sequential.navigating");
    case "stopping": return t("status.stopping");
    case "cleanup failed": return t("sequential.cleanupFailed");
    default: return t("status.running");
  }
}

/** A second window showing the active sequence, project workers and other running profiles. */
export function FleetMonitor() {
  const [revision, setRevision] = useState(0);
  useEffect(() => {
    const subscription = listen("space-changed", () => setRevision((value) => value + 1))
      .catch(() => undefined);
    return () => { void subscription.then((unlisten) => unlisten?.()).catch(() => {}); };
  }, []);
  return <FleetStatus key={revision} />;
}

function FleetStatus() {
  const t = useT();
  const [fleet, setFleet] = useState<FleetSnapshot | null>(null);
  const [unavailable, setUnavailable] = useState(false);
  const [focusError, setFocusError] = useState<string | null>(null);
  const [stoppingSequence, setStoppingSequence] = useState(false);
  const [stopSequenceFailed, setStopSequenceFailed] = useState(false);
  const runs = fleet?.runs ?? null;
  const sequence = fleet?.sequence;
  const otherProfiles = fleet?.otherProfiles ?? [];

  const showWindow = async (profileId: string, name: string) => {
    setFocusError(null);
    try {
      await profileFocusWindow(profileId);
    } catch {
      setFocusError(name);
    }
  };

  const stopSequence = async () => {
    setStoppingSequence(true);
    setStopSequenceFailed(false);
    try {
      await sequentialStop();
    } catch {
      setStopSequenceFailed(true);
    } finally {
      setStoppingSequence(false);
    }
  };

  const windowButton = (profileId: string, name: string, className = "mt-1") =>
    !unavailable && fleet?.focusableProfiles.includes(profileId) && (
      <Button
        size="3xsmall"
        variant="neutral"
        mode="stroke"
        className={className}
        aria-label={t("profileList.showWindow", { name })}
        onClick={() => void showWindow(profileId, name)}
      >
        {t("commands.showWindow")}
      </Button>
    );

  useEffect(() => {
    let alive = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let last = "";
    let failed: boolean | undefined;
    const tick = () => {
      Promise.all([automationFleet(), sequentialStatus(), processList()])
        .then(async ([runs, state, sessions]) => {
          if (!alive) return;
          // Keep only the fields Fleet shows, including a browser still awaiting cleanup.
          let sequence: ActiveSequence | null = null;
          if (state && (state.running || state.current_id)) {
            const { phase, current, current_id, total, completed, failed } = state;
            sequence = { phase, current, current_id, total, completed, failed };
          }
          // Both kinds of run can be active before their browser has started.
          const workerProfiles = new Set(runs.filter((run) => run.running).flatMap((run) =>
            run.workers.filter((worker) => worker.status === "starting" || worker.status === "running")
              .map((worker) => worker.profile_id),
          ));
          if (sequence?.current_id) workerProfiles.add(sequence.current_id);
          const focusableProfiles = sessions.map((session) => session.profile_id).sort();
          const otherIds = new Set(focusableProfiles.filter((id) => !workerProfiles.has(id)));
          const otherProfiles = otherIds.size > 0
            ? (await profileList())
                .filter((profile) => otherIds.has(profile.id))
                .map(({ id, name }) => ({ id, name }))
                .sort((a, b) => a.name.localeCompare(b.name) || a.id.localeCompare(b.id))
            : [];
          if (!alive) return;
          if (failed !== false) {
            failed = false;
            setUnavailable(false);
          }
          // Unchanged: nothing to draw (PERF-23).
          const snapshot = { runs, sequence, focusableProfiles, otherProfiles };
          const json = JSON.stringify(snapshot);
          if (json !== last) { last = json; setFleet(snapshot); }
          // Every 0.7 s while a run is going, every 3 s while none is.
          timer = setTimeout(tick, sequence || runs.some((run) => run.running) ? 700 : 3000);
        })
        .catch(() => {
          if (!alive) return;
          if (!failed) {
            failed = true;
            setUnavailable(true);
          }
          timer = setTimeout(tick, 3000);
        });
    };
    tick();
    return () => { alive = false; clearTimeout(timer); };
  }, []);

  const active = (runs?.filter((r) => r.running).length ?? 0) + Number(Boolean(sequence));
  const status = {
    queued: t("fleetMonitor.queued"),
    starting: t("status.starting"),
    running: t("status.running"),
    done: t("fleetMonitor.finished"),
    finished: t("fleetMonitor.finished"),
    failed: t("fleetMonitor.failed"),
    stopped: t("fleetMonitor.stopped"),
  };

  return (
    <div className="flex h-screen flex-col gap-2 bg-bg-white-0 p-3 ring-1 ring-inset ring-stroke-soft-200">
      <div className="text-ui text-text-strong-950">
        {t("fleetMonitor.title")} {active > 0 && <span className="text-text-soft-400">({t("fleetMonitor.activeCount", { n: active })})</span>}
      </div>

      {focusError && (
        <p role="alert" className="m-0 text-secondary text-error-text">
          {t("profileList.showWindowFailed", { name: focusError })}
        </p>
      )}
      {stopSequenceFailed && (
        <p role="alert" className="m-0 text-secondary text-error-text">
          {t("sequential.stopFailed")}
        </p>
      )}
      {unavailable && (
        <p role="status" className="m-0 text-secondary text-text-sub-600">
          {runs?.length || sequence || otherProfiles.length ? t("fleetMonitor.stale") : t("fleetMonitor.unavailable")}
        </p>
      )}
      {runs === null ? (
        !unavailable && <p role="status" className="m-0 mt-6 text-center text-body text-text-soft-400">{t("listStates.loading")}</p>
      ) : runs.length === 0 && !sequence && otherProfiles.length === 0 ? (
        !unavailable &&
        <p className="m-0 mt-6 text-center text-balance text-body text-text-soft-400">
          {t("fleetMonitor.emptyState")}
        </p>
      ) : (
        <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto">
          {sequence && (
            <div className="tile">
              <div className="flex items-center justify-between gap-2 px-2.5 py-1.5">
                <span className="text-secondary font-medium text-text-strong-950">{t("sequential.title")}</span>
                <span role="status" className="text-right text-secondary text-text-sub-600">
                  {stoppingSequence ? t("status.stopping") : sequencePhase(t, sequence.phase)}
                </span>
              </div>
              <div className="px-2.5 py-1.5">
                {sequence.current && (
                  <div className="truncate text-secondary text-text-strong-950">{sequence.current}</div>
                )}
                <div className="text-secondary text-text-soft-400">
                  {t("sequential.progress", { completed: sequence.completed, total: sequence.total, failed: sequence.failed })}
                </div>
                <div className="flex flex-wrap gap-2">
                  {sequence.current_id && sequence.current && windowButton(sequence.current_id, sequence.current)}
                  {!unavailable && (
                    <Button
                      type="button"
                      size="3xsmall"
                      variant="neutral"
                      mode="stroke"
                      className="mt-1"
                      disabled={stoppingSequence}
                      onClick={() => void stopSequence()}
                    >
                      {t("sequential.stop")}
                    </Button>
                  )}
                </div>
              </div>
            </div>
          )}
          {runs.map((r) => (
            <div key={r.project_id} className="tile">
              <div className="flex items-center justify-between px-2.5 py-1.5">
                <span className="truncate text-secondary font-medium text-text-strong-950">{r.project_name}</span>
                <span className="text-secondary text-text-soft-400">
                  {r.running ? status.running : status[lastRunOf(r).outcome]}
                </span>
              </div>
              {/* Workers are the run's thread slots, in order; profile_id is empty until a slot takes one. */}
              {r.workers.map((w, i) => (
                <div
                  key={i}
                  className="grid grid-cols-[minmax(0,1fr)_auto_auto] items-center gap-2 px-2.5 py-1.5"
                >
                  <div className="min-w-0">
                    <div className="truncate text-secondary text-text-strong-950">
                      {w.profile_name}
                    </div>
                    {w.note && (
                      <div className="truncate text-secondary text-text-soft-400">{w.note}</div>
                    )}
                    {r.running && w.status === "running" && windowButton(w.profile_id, w.profile_name)}
                  </div>
                  <div className="text-secondary text-text-soft-400">
                    {w.steps_total > 0 ? `${w.step}/${w.steps_total}` : "—"}
                  </div>
                  <div className={`text-right text-secondary ${TONE[w.status]}`}>
                    {status[w.status]}
                    {w.pass > 0 && <span className="text-text-soft-400"> {t("fleetMonitor.pass", { n: w.pass })}</span>}
                  </div>
                </div>
              ))}
            </div>
          ))}
          {otherProfiles.length > 0 && (
            <section className="tile" aria-label={t("fleetMonitor.otherProfiles")}>
              <div className="px-2.5 py-1.5 text-secondary font-medium text-text-strong-950">
                {t("fleetMonitor.otherProfiles")}
              </div>
              <ul className="m-0 list-none p-0">
                {otherProfiles.map(({ id, name }) => (
                  <li key={id} className="flex items-center justify-between gap-2 px-2.5 py-1.5">
                    <span className="min-w-0 break-words text-secondary text-text-strong-950">{name}</span>
                    {windowButton(id, name, "shrink-0")}
                  </li>
                ))}
              </ul>
            </section>
          )}
        </div>
      )}
    </div>
  );
}
