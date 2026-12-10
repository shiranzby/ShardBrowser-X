import { useEffect, useRef, useState } from "react";
import { Button, Checkbox, DialogModal, Select } from "@proxyshard/shardx-ui-kit";
import type { FingerprintEntry } from "../../entities/fingerprint";
import { profileApplyFingerprint, profileGet, profileList, useProfile, type ProfileMeta } from "../../entities/profile";
import { forgetForm } from "../../entities/profile/lib/formCache";
import { useInTeam } from "../../entities/space";
import { spaceEpoch, withEpoch } from "../../shared/api/invoke";
import { AUTO_LANG } from "../../shared/constants";
import { useT } from "../../shared/i18n";
import { deriveAcceptLanguage, deriveLanguagesArray } from "../../shared/lib/utils";
import { toast } from "../../shared/model/toast";

type Config = Record<string, unknown>;
type Profile = Config & {
  _meta: {
    id: string;
    rev: number;
    gpu_preset_id?: string;
    lock?: unknown;
    real_gpu?: boolean;
    screen_custom?: boolean;
  };
};
type Fields = Record<string, readonly string[] | true>;
type Change = { label: string; before: Config; after: Config };

const record = (value: unknown): Config | undefined =>
  value && typeof value === "object" && !Array.isArray(value) ? value as Config : undefined;

const owns = (value: Config, key: string): boolean =>
  Object.prototype.hasOwnProperty.call(value, key);

/** Combine selected groups that share a section such as navigator. */
function overlay(current: Config, library: Config): Config {
  const replacements = Object.entries(library).map(([key, value]) => {
    const old = owns(current, key) ? record(current[key]) : undefined;
    const next = record(value);
    return [key, old && next ? overlay(old, next) : value];
  });
  return { ...current, ...Object.fromEntries(replacements) };
}

function diffValues(
  current: unknown,
  source: unknown,
  members?: readonly string[],
): { before: unknown; after: unknown } | undefined {
  const fields = record(source);
  if (!fields) {
    if (members || JSON.stringify(current) === JSON.stringify(source)) return undefined;
    return { before: current ?? null, after: source };
  }
  const old = record(current) ?? {};
  const changes = Object.entries(fields).flatMap(([key, value]) => {
    if (members && !members.includes(key)) return [];
    const change = diffValues(owns(old, key) ? old[key] : undefined, value);
    return change ? [[key, change] as const] : [];
  });
  if (!changes.length) return undefined;
  return {
    before: Object.fromEntries(changes.map(([key, change]) => [key, change.before])),
    after: Object.fromEntries(changes.map(([key, change]) => [key, change.after])),
  };
}

function changesFor(label: string, fields: Fields, profile: Profile, library: Config): Change[] {
  const before: Config = {};
  const after: Config = {};
  for (const [key, members] of Object.entries(fields)) {
    const source = library[key];
    if (source === undefined) continue;
    const change = diffValues(profile[key], source, members === true ? undefined : members);
    if (!change) continue;
    before[key] = change.before;
    after[key] = change.after;
  }
  return Object.keys(after).length ? [{ label, before, after }] : [];
}

function withLanguageDefaults(library: Config): Config {
  const navigator = record(library.navigator);
  const language = navigator?.language;
  if (typeof language !== "string" || !language) return library;
  const auto = language === AUTO_LANG;
  return {
    icu_locale: auto ? null : language,
    ...library,
    navigator: {
      languages: auto ? null : deriveLanguagesArray(language),
      accept_language: auto ? null : deriveAcceptLanguage(language),
      ...navigator,
    },
  };
}

function canvasChanges(profile: Profile, library: Config): Change[] {
  const changes = changesFor("Canvas", { canvas: true }, profile, library);
  const enabled = record(record(library.noise)?.canvas)?.enabled;
  const current = record(record(profile.noise)?.canvas)?.enabled;
  if (typeof enabled !== "boolean" || enabled === current) return changes;
  const change = changes[0];
  return [{
    label: "Canvas",
    before: { ...change?.before, noise: { canvas: { enabled: current ?? null } } },
    after: { ...change?.after, noise: { canvas: { enabled } } },
  }];
}

export function ApplyFingerprint({ entry }: { entry: FingerprintEntry }) {
  const t = useT();
  const inTeam = useInTeam();
  const [open, setOpen] = useState(false);
  if (inTeam) return null;
  return (
    <>
      <Button variant="neutral" mode="stroke" size="xsmall" onClick={() => setOpen(true)}>
        {t("fingerprintApply.action")}
      </Button>
      {open && <ApplyDialog entry={entry} onClose={() => setOpen(false)} />}
    </>
  );
}

function ApplyDialog({ entry, onClose }: { entry: FingerprintEntry; onClose: () => void }) {
  const t = useT();
  const [{ id, payload, epoch }] = useState(() => ({
    id: entry.id,
    payload: record(entry.payload) ?? {},
    epoch: spaceEpoch(),
  }));
  const [profiles, setProfiles] = useState<ProfileMeta[] | null>(null);
  const [profileId, setProfileId] = useState("");
  const [profile, setProfile] = useState<Profile | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const loadSeq = useRef(0);
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    void profileList()
      .then((rows) => { if (alive.current) setProfiles(rows.filter((p) => !p.protected && p.gpu_preset_id === id)); })
      .catch((cause) => { if (alive.current) setError(String(cause)); });
    return () => { alive.current = false; loadSeq.current++; };
  }, [id]);

  const load = async (nextProfileId: string) => {
    const seq = ++loadSeq.current;
    setProfileId(nextProfileId);
    setProfile(null);
    setSelected([]);
    setError(null);
    setLoading(true);
    try {
      const stored: Profile = await profileGet(nextProfileId);
      if (!alive.current || seq !== loadSeq.current) return;
      if (stored._meta.id !== nextProfileId || stored._meta.lock || stored._meta.gpu_preset_id !== id || spaceEpoch() !== epoch) {
        throw new Error(t("fingerprintApply.profileChanged"));
      }
      setProfile(stored);
    } catch (cause) {
      if (alive.current && seq === loadSeq.current) {
        setError(cause instanceof Error ? cause.message : String(cause));
      }
    } finally {
      if (alive.current && seq === loadSeq.current) setLoading(false);
    }
  };

  // Identity and locale fields are selected together to keep their related
  // values in step. The window, local GPU choice and custom screen size stay
  // under the profile's own controls.
  const libraryGpu = profile && !profile._meta.real_gpu &&
    (profile.webgl != null || profile.webgpu != null);
  const changes = profile ? [
    ...changesFor(t("fingerprintApply.identity"), {
      navigator: ["user_agent", "app_version", "platform", "platform_version", "max_touch_points"],
      client_hints: true,
    }, profile, payload),
    ...changesFor(t("fingerprintPeek.fieldLanguage"), {
      navigator: ["language", "languages", "accept_language"], icu_locale: true,
    }, profile, withLanguageDefaults(payload)),
    ...changesFor(t("fingerprintPeek.fieldTimezone"), { timezone: true }, profile, payload),
    ...changesFor(t("fingerprintPeek.cores"), { navigator: ["hardware_concurrency"] }, profile, payload),
    ...changesFor(t("fingerprintPeek.memory"), { navigator: ["device_memory"] }, profile, payload),
    ...(libraryGpu ? changesFor(t("fingerprintPeek.gpu"), { webgl: true, webgpu: true }, profile, payload) : []),
    ...changesFor(t("fingerprintPeek.screen"), {
      screen: profile._meta.screen_custom
        ? ["color_depth", "pixel_depth"]
        : ["width", "height", "avail_width", "avail_height", "device_pixel_ratio", "color_depth", "pixel_depth"],
    }, profile, payload),
    ...changesFor(t("fingerprintPeek.fieldFonts"), { fonts: true }, profile, payload),
    ...canvasChanges(profile, payload),
    ...changesFor("WebRTC", { webrtc: true }, profile, payload),
  ] : [];

  const save = async () => {
    if (!profile || selected.length === 0 || saving) return;
    setSaving(true);
    setError(null);
    try {
      if (spaceEpoch() !== epoch) {
        throw new Error(t("fingerprintApply.profileChanged"));
      }
      const patch = changes.filter(({ label }) => selected.includes(label))
        .reduce<Config>((combined, change) => overlay(combined, change.after), {});
      const saved = await withEpoch(epoch, () => profileApplyFingerprint({
        profileId: profile._meta.id,
        fingerprintId: id,
        expectedRev: profile._meta.rev,
        patchJson: JSON.stringify(patch),
      }));
      forgetForm(saved.id);
      void useProfile.getState().reload();
      toast.ok(t("fingerprintApply.saved", { name: saved.name }));
      onClose();
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : String(cause);
      setError(message === "fingerprint_apply_profile_changed" ? t("fingerprintApply.profileChanged") : message);
    } finally {
      setSaving(false);
    }
  };

  const close = () => { if (!saving) onClose(); };
  return (
    <DialogModal
      open
      onClose={close}
      onCancel={close}
      title={t("fingerprintApply.title")}
      confirmLabel={t("fingerprintApply.confirm")}
      onConfirm={() => void save()}
      isDisabled={selected.length === 0 || !!error}
      isLoading={saving}
    >
      <div className="flex flex-col gap-3 py-4">
        <p className="m-0 text-secondary text-text-sub-600">{t("fingerprintApply.help")}</p>
        <Select
          label={t("fingerprintApply.profile")}
          size="xsmall"
          value={profileId}
          options={(profiles ?? []).map((p) => ({ value: p.id, label: p.name }))}
          placeholder={t("fingerprintApply.choose")}
          disabled={!profiles?.length || loading || saving}
          onChange={(id) => void load(id)}
          isSearchable
        />
        {profiles?.length === 0 && <p className="m-0 text-secondary text-text-soft-400">{t("fingerprintApply.empty")}</p>}
        {profile && changes.length === 0 && <p className="m-0 text-secondary text-text-soft-400">{t("fingerprintApply.noChanges")}</p>}
        {changes.map(({ label, before, after }) => (
          <div key={label} className="min-w-0 border-t border-stroke-soft-200 pt-2">
            <Checkbox
              label={label}
              checked={selected.includes(label)}
              disabled={saving}
              onCheckedChange={(checked) => {
                setError(null);
                setSelected((current) => checked ? [...current, label] : current.filter((item) => item !== label));
              }}
            />
            <details className="mt-1 text-secondary text-text-sub-600">
              <summary className="cursor-pointer">{t("fingerprintApply.compare")}</summary>
              <div className="mt-2 grid grid-cols-2 gap-2">
                {([[t("fingerprintApply.current"), before], [t("fingerprintApply.library"), after]] as const).map(([title, values]) => (
                  <div className="min-w-0" key={title}>
                    <span>{title}</span>
                    <pre className="my-1 max-h-[160px] overflow-auto whitespace-pre-wrap rounded-control bg-bg-weak-50 p-2 text-mono [overflow-wrap:anywhere]">{JSON.stringify(values, null, 2)}</pre>
                  </div>
                ))}
              </div>
            </details>
          </div>
        ))}
        {error && (
          <div>
            <p className="m-0 text-secondary text-error-text" role="alert">{error}</p>
            {profileId && <Button variant="neutral" mode="stroke" size="xsmall" onClick={() => void load(profileId)}>{t("fingerprintApply.reload")}</Button>}
          </div>
        )}
      </div>
    </DialogModal>
  );
}
