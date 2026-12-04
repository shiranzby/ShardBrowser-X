import { Button, Checkbox, SegmentControl, Switch, type Theme } from "@proxyshard/shardx-ui-kit";
import { COLLAPSIBLE_PAGES, type CollapsiblePage } from "../../../shared/model/simpleNavigation";
import {
  normalizeSidebarVisibility,
  SIDEBAR_HIDEABLE_IDS,
  useSidebarLayout,
  type SidebarHideableId,
} from "../../../shared/model/sidebarLayout";
import { useT } from "../../../shared/i18n";
import { INTERFACE_SIZES, useInterfaceSize, type InterfaceSizeChoice } from "../../../shared/model/interfaceSize";
import { SelectField } from "../../../shared/ui/SelectField";
import { SettingRow, SettingsGroup, type SettingsProps } from "../SettingRow";

// Each shows at once, as a preview, and lives in this window's storage, not in
// settings.json: it is stored on Save, and Don't save puts the old one back.
export function AppearanceSection({ p, setP, saving }: SettingsProps) {
  const t = useT();
  const pageLabels: Record<CollapsiblePage, string> = {
    proxies: t("sidebar.navProxies"),
    fingerprints: t("sidebar.navFingerprints"),
    extensions: t("sidebar.navExtensions"),
    bookmarks: t("sidebar.navBookmarks"),
    automation: t("sidebar.navProjects"),
  };
  const sidebarLabels: Record<SidebarHideableId, string> = {
    logo: t("sidebar.logoItem"),
    search: t("sidebar.search"),
    profiles: t("sidebar.allProfiles"),
    proxies: t("sidebar.navProxies"),
    fingerprints: t("sidebar.navFingerprints"),
    more: t("sidebar.moreItem"),
    extensions: t("sidebar.navExtensions"),
    bookmarks: t("sidebar.navBookmarks"),
    automation: t("sidebar.navProjects"),
    pinned: t("sidebar.groupPinned"),
    folders: t("sidebar.groupFolders"),
    views: t("sidebar.groupViews"),
    space: t("sidebar.spaceItem"),
    trash: t("sidebar.navTrash"),
    settings: t("sidebar.navSettings"),
    version: t("sidebar.versionItem"),
    api: t("sidebar.apiItem"),
  };
  const auto = useInterfaceSize((s) => s.auto);
  const settingsHidden = p.sidebarHidden.includes("settings");

  const toggleSidebarItem = (id: SidebarHideableId, visible: boolean) => {
    const nextHidden = visible
      ? p.sidebarHidden.filter((x) => x !== id)
      : [...p.sidebarHidden, id];
    const normalized = normalizeSidebarVisibility(nextHidden, p.logoOpensSettings);
    setP("sidebarHidden", normalized.hidden);
    if (normalized.logoOpensSettings !== p.logoOpensSettings) {
      setP("logoOpensSettings", normalized.logoOpensSettings);
    }
  };

  return (
    <div className="flex flex-col gap-[32px]">
      <SettingsGroup>
        <SettingRow
          id="theme"
          title={t("settings.themeTitle")}
          control={({ labelId }) => (
            // One choice that switches no panel: a radio group (C26).
            <SegmentControl
              fit
              aria-labelledby={labelId}
              size="xsmall"
              value={p.theme}
              onChange={(v) => setP("theme", v as Theme)}
              items={[
                { value: "light", label: t("settings.themeLight") },
                { value: "dark", label: t("settings.themeDark") },
                { value: "system", label: t("settings.themeSystem") },
              ]}
            />
          )}
        />
        <SettingRow
          id="interface-size"
          title={t("settings.interfaceSizeTitle")}
          help={t("settings.interfaceSizeHelp")}
          control={({ labelId, helpId }) => (
            <div className="w-[200px]">
              <SelectField
                aria-labelledby={labelId}
                aria-describedby={helpId}
                value={p.size}
                onChange={(v) => setP("size", v)}
                options={[
                  { value: "auto" as InterfaceSizeChoice, label: t("settings.interfaceSizeAuto", { n: auto }) },
                  ...INTERFACE_SIZES.map((n) => ({ value: n as InterfaceSizeChoice, label: t("settings.interfaceSizePercent", { n }) })),
                ]}
              />
            </div>
          )}
        />
        <SettingRow
          id="motion"
          title={t("settings.reduceMotion")}
          help={t("settings.motionHelp")}
          control={({ labelId, helpId }) => <Switch aria-labelledby={labelId} aria-describedby={helpId} checked={p.reduceMotion} onChange={(on) => setP("reduceMotion", on)} />}
        />
        <SettingRow
          id="simple-navigation"
          title={t("settings.simpleNavigation")}
          help={t("settings.simpleNavigationHelp")}
          control={({ labelId, helpId }) => <Switch aria-labelledby={labelId} aria-describedby={helpId} disabled={saving} checked={p.simpleNavigation} onChange={(on) => setP("simpleNavigation", on)} />}
          below={p.simpleNavigation ? <fieldset className="m-0 border-0 p-0" disabled={saving}>
            <legend className="mb-2 text-help text-text-sub-600">{t("settings.collapsedPages")}</legend>
            <div className="grid grid-cols-2 gap-2">
              {COLLAPSIBLE_PAGES.map((id) => <Checkbox key={id} label={pageLabels[id]} checked={p.collapsedPages.includes(id)}
                onCheckedChange={(on) => setP("collapsedPages", on ? [...p.collapsedPages, id] : p.collapsedPages.filter((x) => x !== id))} />)}
            </div>
          </fieldset> : undefined}
        />
        <SettingRow
          id="hide-proxyshard"
          title={t("settings.hideProxyShard")}
          help={t("settings.hideProxyShardHelp")}
          control={({ labelId, helpId }) => <Switch aria-labelledby={labelId} aria-describedby={helpId} disabled={saving} checked={p.hideProxyShard} onChange={(on) => setP("hideProxyShard", on)} />}
        />
        <SettingRow
          id="hide-proxyshard-trial"
          title={t("settings.hideProxyShardTrial")}
          help={t("settings.hideProxyShardTrialHelp")}
          control={({ labelId, helpId }) => <Switch aria-labelledby={labelId} aria-describedby={helpId} disabled={saving} checked={p.hideProxyShardTrial} onChange={(on) => setP("hideProxyShardTrial", on)} />}
        />
      </SettingsGroup>

      <SettingsGroup title={t("settings.sidebarTitle")}>
        <SettingRow
          id="logo-opens-settings"
          title={t("settings.logoOpensSettings")}
          help={settingsHidden ? t("settings.logoLockedByHiddenSettings") : t("settings.logoOpensSettingsHelp")}
          control={({ labelId, helpId }) => (
            <Switch
              aria-labelledby={labelId}
              aria-describedby={helpId}
              disabled={saving || settingsHidden}
              checked={settingsHidden ? true : p.logoOpensSettings}
              onChange={(on) => setP("logoOpensSettings", on)}
            />
          )}
        />
        <SettingRow
          id="sidebar-visibility"
          title={t("settings.sidebarVisibility")}
          help={settingsHidden ? t("settings.logoLockedByHiddenSettings") : t("settings.sidebarVisibilityHelp")}
          below={
            <fieldset className="m-0 flex flex-col gap-3 border-0 p-0" disabled={saving}>
              <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
                {SIDEBAR_HIDEABLE_IDS.map((id) => {
                  const lockedLogo = id === "logo" && settingsHidden;
                  const visible = lockedLogo || !p.sidebarHidden.includes(id);
                  return (
                    <Checkbox
                      key={id}
                      data-sidebar-visibility={id}
                      label={sidebarLabels[id]}
                      checked={visible}
                      disabled={saving || lockedLogo}
                      onCheckedChange={(checked) => toggleSidebarItem(id, checked)}
                    />
                  );
                })}
              </div>
              <div className="flex items-center gap-2 pt-1">
                <Button
                  type="button"
                  variant="neutral"
                  mode="stroke"
                  size="xsmall"
                  disabled={saving}
                  onClick={() => {
                    useSidebarLayout.getState().resetLayout();
                    setP("sidebarHidden", []);
                    setP("logoOpensSettings", true);
                  }}
                >
                  {t("settings.resetSidebarLayout")}
                </Button>
              </div>
            </fieldset>
          }
        />
      </SettingsGroup>
    </div>
  );
}
