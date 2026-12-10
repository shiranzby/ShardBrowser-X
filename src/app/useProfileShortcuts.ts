import { useEffect } from "react";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { processList, profileFocusWindow, useProfile } from "../entities/profile";
import { spaceEpoch } from "../shared/api/invoke";
import { inTeam } from "../entities/space";
import { toast } from "../shared/model/toast";
import { t } from "../shared/i18n";

type ShortcutRequest = { id: string; silent_launcher: boolean };
type FolderLaunchRequest = { profile_ids: string[]; epoch: number };

async function runWithDialogReveal<T>(silent: boolean, fn: () => Promise<T>): Promise<T> {
  const prompts = new MutationObserver(() => {
    if (document.querySelector('[role="dialog"], [role="alertdialog"]')) {
      prompts.disconnect();
      void invoke("profile_shortcut_show_launcher");
    }
  });
  if (silent) prompts.observe(document.body, { childList: true, subtree: true });
  try {
    return await fn();
  } finally {
    prompts.disconnect();
  }
}

/** A link or tray action asks the GUI to use the same password, direct-IP and launch path as Start. */
export function useProfileShortcuts() {
  const ready = useProfile((s) => s.status === "ready");
  useEffect(() => {
    if (!ready) return;
    let disposed = false;
    let unlistenShortcut: (() => void) | undefined;
    let unlistenFolder: (() => void) | undefined;
    let work = Promise.resolve();
    const consume = () => {
      work = work.then(async () => {
        if (disposed) return;
        const ids = await invoke<Array<string | ShortcutRequest>>("profile_shortcut_take_pending");
        for (const request of ids) {
          if (disposed) return;
          const id = typeof request === "string" ? request : request.id;
          const silentLauncher = typeof request !== "string" && request.silent_launcher;
          if (!silentLauncher && inTeam()) { await invoke("profile_shortcut_show_launcher"); toast.err(t("commands.shortcutPersonalOnly")); continue; }
          await useProfile.getState().reload();
          const state = useProfile.getState();
          const profile = state.profiles.find((p) => p.id === id);
          if (!profile) { await invoke("profile_shortcut_show_launcher"); toast.err(t("commands.shortcutMissing")); continue; }
          const running = await processList();
          if (running.some((p) => p.profile_id === id)) {
            await profileFocusWindow(id);
          } else if (!state.startBusy.has(id)) {
            const failure = await runWithDialogReveal(silentLauncher, () => state.startStop(profile, { startOnly: true }));
            if (failure && silentLauncher) await invoke("profile_shortcut_show_launcher");
          }
        }
        const folderRequests = (await invoke<FolderLaunchRequest[]>("tray_take_pending_folder_launches")) ?? [];
        for (const req of folderRequests) {
          if (disposed || req.profile_ids.length === 0) continue;
          if (spaceEpoch() !== undefined && req.epoch !== spaceEpoch()) continue;
          await useProfile.getState().reload();
          if (disposed || (spaceEpoch() !== undefined && req.epoch !== spaceEpoch())) continue;
          const failed = await runWithDialogReveal(true, () => useProfile.getState().launchMany(req.profile_ids));
          if (failed.length > 0) void invoke("profile_shortcut_show_launcher");
        }
      }).catch((detail) => {
        void invoke("profile_shortcut_show_launcher");
        toast.fail({ title: t("commands.shortcutStartFailed"), detail });
      });
    };
    // Subscribe first, then drain: cold startup and a second instance cannot
    // lose a request between the native setup and the first webview render.
    void Promise.all([
      listen("profile-shortcut-requested", consume),
      listen("tray-folder-launch-requested", consume),
    ]).then(([fn1, fn2]) => {
      if (disposed) { fn1(); fn2(); return; }
      unlistenShortcut = fn1;
      unlistenFolder = fn2;
      consume();
    });
    return () => { disposed = true; unlistenShortcut?.(); unlistenFolder?.(); };
  }, [ready]);
}
