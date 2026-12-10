//! System tray menu model, live refresh, and profile/folder actions.

use crate::space::folders::FolderState;
use crate::space::profile::ProfileMeta;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const MAX_MENU_PROFILES: usize = 40;
const REFRESH_DEBOUNCE: Duration = Duration::from_millis(120);
const FOLDER_LAUNCH_STAGGER: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayLang {
    En = 0,
    Zh = 1,
    Ru = 2,
}

impl TrayLang {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Zh,
            2 => Self::Ru,
            _ => Self::En,
        }
    }

    pub fn parse(lang: &str) -> Self {
        let lower = lang.trim().to_ascii_lowercase();
        if lower.starts_with("zh") {
            Self::Zh
        } else if lower.starts_with("ru") {
            Self::Ru
        } else {
            Self::En
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayAction {
    ShowLauncher,
    LaunchOrFocusProfile(String),
    FocusProfile(String),
    StopProfile(String),
    LaunchFolderAll(String), // "" means unfiled
    StopFolderAll(String),   // "" means unfiled
    StopAllRunning,
    Refresh,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayProfileItem {
    pub id: String,
    pub label: String,
    pub action: TrayAction,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayRunningProfile {
    pub id: String,
    pub label: String,
    pub focus_label: String,
    pub stop_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayRunningSection {
    pub label: String,
    pub stop_all_label: String,
    pub profiles: Vec<TrayRunningProfile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayQuickLaunchSection {
    pub label: String,
    pub items: Vec<TrayProfileItem>,
    pub overflow_label: Option<String>,
    pub empty_label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayFolderItem {
    pub folder_key: String,
    pub label: String,
    pub start_all_label: String,
    pub start_all_enabled: bool,
    pub launchable_idle_count: usize,
    pub running_count: usize,
    pub total_count: usize,
    pub stop_all_label: Option<String>,
    pub profiles: Vec<TrayProfileItem>,
    pub overflow_label: Option<String>,
    pub empty_label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayFoldersSection {
    pub label: String,
    pub folders: Vec<TrayFolderItem>,
    pub empty_label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayModel {
    pub show_launcher_label: String,
    pub running_section: Option<TrayRunningSection>,
    pub quick_launch: TrayQuickLaunchSection,
    pub folders_section: TrayFoldersSection,
    pub refresh_label: String,
    pub quit_label: String,
}

struct Labels {
    show_launcher: &'static str,
    quick_launch: &'static str,
    folders: &'static str,
    unfiled: &'static str,
    focus_window: &'static str,
    stop: &'static str,
    no_profiles: &'static str,
    no_folders: &'static str,
    refresh: &'static str,
    quit: &'static str,
}

impl TrayLang {
    fn labels(self) -> Labels {
        match self {
            Self::Zh => Labels {
                show_launcher: "显示主窗口",
                quick_launch: "快速启动配置",
                folders: "文件夹",
                unfiled: "未分组",
                focus_window: "聚焦窗口",
                stop: "停止",
                no_profiles: "暂无配置",
                no_folders: "暂无文件夹",
                refresh: "刷新菜单",
                quit: "退出",
            },
            Self::Ru => Labels {
                show_launcher: "Показать окно",
                quick_launch: "Быстрый запуск",
                folders: "Папки",
                unfiled: "Без папки",
                focus_window: "Перейти к окну",
                stop: "Остановить",
                no_profiles: "Нет профилей",
                no_folders: "Нет папок",
                refresh: "Обновить",
                quit: "Выход",
            },
            Self::En => Labels {
                show_launcher: "Show Launcher",
                quick_launch: "Quick Launch",
                folders: "Folders",
                unfiled: "Unfiled",
                focus_window: "Focus Window",
                stop: "Stop",
                no_profiles: "No profiles",
                no_folders: "No folders",
                refresh: "Refresh",
                quit: "Quit",
            },
        }
    }

    fn running_label(self, count: usize) -> String {
        match self {
            Self::Zh => format!("运行中 ({count})"),
            Self::Ru => format!("Запущено ({count})"),
            Self::En => format!("Running ({count})"),
        }
    }

    fn stop_all_label(self, count: usize) -> String {
        match self {
            Self::Zh => format!("■ 全部停止 ({count})"),
            Self::Ru => format!("■ Остановить все ({count})"),
            Self::En => format!("■ Stop All ({count})"),
        }
    }

    fn start_all_label(self, count: usize) -> String {
        match self {
            Self::Zh => format!("▶ 全部启动 ({count})"),
            Self::Ru => format!("▶ Запустить все ({count})"),
            Self::En => format!("▶ Start All ({count})"),
        }
    }

    fn overflow_label(self, extra: usize) -> String {
        match self {
            Self::Zh => format!("还有 {extra} 个配置…"),
            Self::Ru => format!("И ещё {extra}…"),
            Self::En => format!("+{extra} more profiles…"),
        }
    }
}

pub fn profile_folders_of(p: &ProfileMeta) -> Vec<String> {
    let mut out = Vec::new();
    let source: Vec<&str> = if !p.folders.is_empty() {
        p.folders.iter().map(String::as_str).collect()
    } else if !p.folder.trim().is_empty() {
        vec![p.folder.as_str()]
    } else {
        Vec::new()
    };
    for raw in source {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

pub fn folder_path(name: &str, parents: &BTreeMap<String, String>) -> String {
    if name.is_empty() {
        return String::new();
    }
    let mut parts = Vec::new();
    let mut seen = HashSet::new();
    let mut at = name;
    while !at.is_empty() && seen.insert(at) {
        parts.push(at);
        at = parents.get(at).map(String::as_str).unwrap_or("");
    }
    parts.reverse();
    parts.join(" / ")
}

fn inside_folder<'a>(mut name: &'a str, ancestor: &str, parents: &'a BTreeMap<String, String>) -> bool {
    if name.is_empty() || ancestor.is_empty() {
        return false;
    }
    let mut seen = HashSet::new();
    while !name.is_empty() && seen.insert(name) {
        if name == ancestor {
            return true;
        }
        name = parents.get(name).map(String::as_str).unwrap_or("");
    }
    false
}

pub fn in_any_folder(
    p: &ProfileMeta,
    target: &str,
    parents: &BTreeMap<String, String>,
) -> bool {
    let folders = profile_folders_of(p);
    if target.is_empty() {
        return folders.is_empty();
    }
    folders
        .iter()
        .any(|name| inside_folder(name, target, parents))
}

fn non_empty_str(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|v| !v.is_empty())
}

fn compare_profiles(a: &ProfileMeta, b: &ProfileMeta) -> std::cmp::Ordering {
    b.pinned
        .cmp(&a.pinned)
        .then_with(
            || match (
                non_empty_str(a.last_launched_at.as_deref()),
                non_empty_str(b.last_launched_at.as_deref()),
            ) {
                (Some(ta), Some(tb)) => tb.cmp(ta),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            },
        )
        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        .then_with(|| a.name.cmp(&b.name))
        .then_with(|| a.id.cmp(&b.id))
}

fn display_name_of(p: &ProfileMeta) -> &str {
    let trimmed = p.name.trim();
    if trimmed.is_empty() {
        p.id.as_str()
    } else {
        trimmed
    }
}

fn format_profile_label(p: &ProfileMeta, is_running: bool) -> String {
    let prefix = if is_running {
        "● "
    } else if p.pinned {
        "★ "
    } else {
        ""
    };
    let suffix = if p.protected { " 🔒" } else { "" };
    format!("{prefix}{}{suffix}", display_name_of(p))
}

fn build_profile_items(
    sorted_profiles: &[&ProfileMeta],
    running_ids: &HashSet<String>,
    lang: TrayLang,
) -> (Vec<TrayProfileItem>, Option<String>) {
    let items = sorted_profiles
        .iter()
        .take(MAX_MENU_PROFILES)
        .map(|p| {
            let is_running = running_ids.contains(&p.id);
            TrayProfileItem {
                id: p.id.clone(),
                label: format_profile_label(p, is_running),
                action: TrayAction::LaunchOrFocusProfile(p.id.clone()),
            }
        })
        .collect();
    let overflow = if sorted_profiles.len() > MAX_MENU_PROFILES {
        Some(lang.overflow_label(sorted_profiles.len() - MAX_MENU_PROFILES))
    } else {
        None
    };
    (items, overflow)
}

fn display_folder_keys(profiles: &[ProfileMeta], folder_state: &FolderState) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for name in &folder_state.registry {
        let trimmed = name.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            keys.push(trimmed.to_string());
        }
    }

    let mut has_unfiled = false;
    for p in profiles {
        let pf = profile_folders_of(p);
        if pf.is_empty() {
            has_unfiled = true;
        } else {
            for f in pf {
                if seen.insert(f.clone()) {
                    keys.push(f);
                }
            }
        }
    }

    if has_unfiled {
        keys.push(String::new());
    }
    keys
}

pub fn build_tray_model(
    profiles: &[ProfileMeta],
    folder_state: &FolderState,
    running_ids: &HashSet<String>,
    lang: TrayLang,
) -> TrayModel {
    let labels = lang.labels();

    let mut sorted_all: Vec<&ProfileMeta> = profiles.iter().collect();
    sorted_all.sort_by(|a, b| compare_profiles(a, b));

    // Running section
    let running_section = if running_ids.is_empty() {
        None
    } else {
        let mut by_id: HashMap<&str, &ProfileMeta> = HashMap::with_capacity(profiles.len());
        for p in profiles {
            by_id.insert(p.id.as_str(), p);
        }

        let mut running_profiles: Vec<TrayRunningProfile> = Vec::new();
        for p in &sorted_all {
            if running_ids.contains(&p.id) {
                let name = display_name_of(p);
                let label = if p.protected {
                    format!("{name} 🔒")
                } else {
                    name.to_string()
                };
                running_profiles.push(TrayRunningProfile {
                    id: p.id.clone(),
                    label,
                    focus_label: labels.focus_window.to_string(),
                    stop_label: labels.stop.to_string(),
                });
            }
        }

        let mut extras: Vec<&String> = running_ids
            .iter()
            .filter(|id| !by_id.contains_key(id.as_str()))
            .collect();
        extras.sort();
        for id in extras {
            running_profiles.push(TrayRunningProfile {
                id: id.clone(),
                label: id.clone(),
                focus_label: labels.focus_window.to_string(),
                stop_label: labels.stop.to_string(),
            });
        }

        let count = running_profiles.len();
        Some(TrayRunningSection {
            label: lang.running_label(count),
            stop_all_label: lang.stop_all_label(count),
            profiles: running_profiles,
        })
    };

    // Quick launch section
    let (quick_items, quick_overflow) = build_profile_items(&sorted_all, running_ids, lang);
    let quick_empty = if sorted_all.is_empty() {
        Some(labels.no_profiles.to_string())
    } else {
        None
    };

    // Folders section
    let folder_keys = display_folder_keys(profiles, folder_state);
    let mut folder_items = Vec::with_capacity(folder_keys.len());

    for key in folder_keys {
        let matching: Vec<&ProfileMeta> = sorted_all
            .iter()
            .copied()
            .filter(|p| in_any_folder(p, &key, &folder_state.parents))
            .collect();
        let total_count = matching.len();
        let running_count = matching
            .iter()
            .filter(|p| running_ids.contains(&p.id))
            .count();
    let launchable_idle_count = matching
        .iter()
        .filter(|p| {
            !running_ids.contains(&p.id)
                && !p.protected
                && p.open_on.is_none()
                && p.rights.as_ref().is_none_or(|r| r.start)
        })
        .count();

        let display_name = if key.is_empty() {
            labels.unfiled.to_string()
        } else {
            folder_path(&key, &folder_state.parents)
        };
        let label = if running_count > 0 {
            format!("{display_name} ({running_count}/{total_count})")
        } else {
            format!("{display_name} ({total_count})")
        };

        let (folder_profiles, folder_overflow) =
            build_profile_items(&matching, running_ids, lang);
        let folder_empty = if matching.is_empty() {
            Some(labels.no_profiles.to_string())
        } else {
            None
        };

        folder_items.push(TrayFolderItem {
            start_all_label: lang.start_all_label(launchable_idle_count),
            start_all_enabled: launchable_idle_count > 0,
            launchable_idle_count,
            running_count,
            total_count,
            stop_all_label: (running_count > 0).then(|| lang.stop_all_label(running_count)),
            folder_key: key,
            label,
            profiles: folder_profiles,
            overflow_label: folder_overflow,
            empty_label: folder_empty,
        });
    }

    let folders_empty = if folder_items.is_empty() {
        Some(labels.no_folders.to_string())
    } else {
        None
    };

    TrayModel {
        show_launcher_label: labels.show_launcher.to_string(),
        running_section,
        quick_launch: TrayQuickLaunchSection {
            label: labels.quick_launch.to_string(),
            items: quick_items,
            overflow_label: quick_overflow,
            empty_label: quick_empty,
        },
        folders_section: TrayFoldersSection {
            label: labels.folders.to_string(),
            folders: folder_items,
            empty_label: folders_empty,
        },
        refresh_label: labels.refresh.to_string(),
        quit_label: labels.quit.to_string(),
    }
}

// ---- Language & Debounced Refresher ----

static LANG: AtomicU8 = AtomicU8::new(0);
static LANG_INIT: OnceLock<()> = OnceLock::new();

static ACTIONS: OnceLock<Mutex<HashMap<String, TrayAction>>> = OnceLock::new();
static NEXT_ACTION_ID: AtomicU64 = AtomicU64::new(1);
static PENDING_FOLDER_LAUNCHES: Mutex<Vec<FolderLaunchRequest>> = Mutex::new(Vec::new());

#[derive(Clone, Debug, serde::Serialize)]
pub struct FolderLaunchRequest {
    pub profile_ids: Vec<String>,
    pub epoch: u64,
}

pub fn take_pending_folder_launches() -> Vec<FolderLaunchRequest> {
    std::mem::take(&mut *PENDING_FOLDER_LAUNCHES.lock().unwrap_or_else(|e| e.into_inner()))
}

fn enqueue_folder_launch(profile_ids: Vec<String>, epoch: u64) {
    {
        let mut pending = PENDING_FOLDER_LAUNCHES
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        pending.push(FolderLaunchRequest { profile_ids, epoch });
    }
    crate::notify_event("tray-folder-launch-requested", serde_json::Value::Null);
}

#[cfg(windows)]
fn escape_menu_label(label: &str) -> String {
    label.replace('&', "&&")
}

#[cfg(not(windows))]
fn escape_menu_label(label: &str) -> String {
    label.to_string()
}

static DIRTY: AtomicBool = AtomicBool::new(false);
static REFRESH_NOTIFY: OnceLock<tokio::sync::Notify> = OnceLock::new();
static REFRESHER_STARTED: OnceLock<()> = OnceLock::new();
static REFRESH_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

fn actions_map() -> &'static Mutex<HashMap<String, TrayAction>> {
    ACTIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_action_id(map: &mut HashMap<String, TrayAction>, action: TrayAction) -> String {
    let id = format!("tray_act_{}", NEXT_ACTION_ID.fetch_add(1, Ordering::Relaxed));
    map.insert(id.clone(), action);
    id
}

fn refresh_notify() -> &'static tokio::sync::Notify {
    REFRESH_NOTIFY.get_or_init(tokio::sync::Notify::new)
}

fn refresh_lock() -> &'static tokio::sync::Mutex<()> {
    REFRESH_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

pub fn default_lang() -> TrayLang {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        match lang_id & 0x03ff {
            0x04 => TrayLang::Zh,
            0x19 => TrayLang::Ru,
            _ => TrayLang::En,
        }
    }
    #[cfg(not(windows))]
    {
        let locale = std::env::var("LC_ALL")
            .or_else(|_| std::env::var("LC_MESSAGES"))
            .or_else(|_| std::env::var("LANG"))
            .unwrap_or_default();
        TrayLang::parse(&locale)
    }
}

fn current_lang() -> TrayLang {
    LANG_INIT.get_or_init(|| {
        LANG.store(default_lang() as u8, Ordering::Relaxed);
    });
    TrayLang::from_u8(LANG.load(Ordering::Relaxed))
}

pub fn set_language(lang: &str) {
    let _ = current_lang();
    let next = TrayLang::parse(lang) as u8;
    let prev = LANG.swap(next, Ordering::Relaxed);
    if prev != next {
        request_refresh();
    }
}

pub fn request_refresh() {
    let Some(app) = crate::app_handle() else {
        return;
    };
    DIRTY.store(true, Ordering::SeqCst);
    REFRESHER_STARTED.get_or_init(|| {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            refresher_loop(app).await;
        });
    });
    refresh_notify().notify_one();
}

async fn refresher_loop(app: tauri::AppHandle) {
    let notify = refresh_notify();
    loop {
        if !DIRTY.swap(false, Ordering::SeqCst) {
            notify.notified().await;
            continue;
        }
        tokio::time::sleep(REFRESH_DEBOUNCE).await;
        DIRTY.store(false, Ordering::SeqCst);
        if let Err(e) = refresh_now(&app).await {
            eprintln!("[tray] menu refresh failed: {e}");
        }
    }
}

// ---- Tauri Menu Construction ----

fn build_tauri_menu(
    app: &tauri::AppHandle,
    model: &TrayModel,
) -> tauri::Result<(tauri::menu::Menu<tauri::Wry>, HashMap<String, TrayAction>)> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};

    let mut map = HashMap::new();
    let menu = Menu::new(app)?;

    let show_id = next_action_id(&mut map, TrayAction::ShowLauncher);
    menu.append(&MenuItem::with_id(
        app,
        show_id,
        escape_menu_label(&model.show_launcher_label),
        true,
        None::<&str>,
    )?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;

    if let Some(running) = &model.running_section {
        let running_menu = Submenu::new(app, escape_menu_label(&running.label), true)?;
        let stop_all_id = next_action_id(&mut map, TrayAction::StopAllRunning);
        running_menu.append(&MenuItem::with_id(
            app,
            stop_all_id,
            escape_menu_label(&running.stop_all_label),
            true,
            None::<&str>,
        )?)?;
        running_menu.append(&PredefinedMenuItem::separator(app)?)?;

        for rp in &running.profiles {
            let sub = Submenu::new(app, escape_menu_label(&rp.label), true)?;
            let focus_id = next_action_id(&mut map, TrayAction::FocusProfile(rp.id.clone()));
            let stop_id = next_action_id(&mut map, TrayAction::StopProfile(rp.id.clone()));
            sub.append(&MenuItem::with_id(
                app,
                focus_id,
                escape_menu_label(&rp.focus_label),
                true,
                None::<&str>,
            )?)?;
            sub.append(&MenuItem::with_id(
                app,
                stop_id,
                escape_menu_label(&rp.stop_label),
                true,
                None::<&str>,
            )?)?;
            running_menu.append(&sub)?;
        }
        menu.append(&running_menu)?;
    }

    let quick_menu = Submenu::new(app, escape_menu_label(&model.quick_launch.label), true)?;
    if let Some(empty) = &model.quick_launch.empty_label {
        let id = next_action_id(&mut map, TrayAction::Refresh);
        quick_menu.append(&MenuItem::with_id(
            app,
            id,
            escape_menu_label(empty),
            false,
            None::<&str>,
        )?)?;
    } else {
        for item in &model.quick_launch.items {
            let id = next_action_id(&mut map, item.action.clone());
            quick_menu.append(&MenuItem::with_id(
                app,
                id,
                escape_menu_label(&item.label),
                true,
                None::<&str>,
            )?)?;
        }
        if let Some(overflow) = &model.quick_launch.overflow_label {
            let id = next_action_id(&mut map, TrayAction::Refresh);
            quick_menu.append(&MenuItem::with_id(
                app,
                id,
                escape_menu_label(overflow),
                false,
                None::<&str>,
            )?)?;
        }
    }
    menu.append(&quick_menu)?;

    let folders_menu = Submenu::new(app, escape_menu_label(&model.folders_section.label), true)?;
    if let Some(empty) = &model.folders_section.empty_label {
        let id = next_action_id(&mut map, TrayAction::Refresh);
        folders_menu.append(&MenuItem::with_id(
            app,
            id,
            escape_menu_label(empty),
            false,
            None::<&str>,
        )?)?;
    } else {
        for folder in &model.folders_section.folders {
            let f_menu = Submenu::new(app, escape_menu_label(&folder.label), true)?;
            let start_id = next_action_id(
                &mut map,
                TrayAction::LaunchFolderAll(folder.folder_key.clone()),
            );
            f_menu.append(&MenuItem::with_id(
                app,
                start_id,
                escape_menu_label(&folder.start_all_label),
                folder.start_all_enabled,
                None::<&str>,
            )?)?;
            if let Some(stop_label) = &folder.stop_all_label {
                let stop_id = next_action_id(
                    &mut map,
                    TrayAction::StopFolderAll(folder.folder_key.clone()),
                );
                f_menu.append(&MenuItem::with_id(
                    app,
                    stop_id,
                    escape_menu_label(stop_label),
                    true,
                    None::<&str>,
                )?)?;
            }
            f_menu.append(&PredefinedMenuItem::separator(app)?)?;
            if let Some(empty) = &folder.empty_label {
                let id = next_action_id(&mut map, TrayAction::Refresh);
                f_menu.append(&MenuItem::with_id(
                    app,
                    id,
                    escape_menu_label(empty),
                    false,
                    None::<&str>,
                )?)?;
            } else {
                for item in &folder.profiles {
                    let id = next_action_id(&mut map, item.action.clone());
                    f_menu.append(&MenuItem::with_id(
                        app,
                        id,
                        escape_menu_label(&item.label),
                        true,
                        None::<&str>,
                    )?)?;
                }
                if let Some(overflow) = &folder.overflow_label {
                    let id = next_action_id(&mut map, TrayAction::Refresh);
                    f_menu.append(&MenuItem::with_id(
                        app,
                        id,
                        escape_menu_label(overflow),
                        false,
                        None::<&str>,
                    )?)?;
                }
            }
            folders_menu.append(&f_menu)?;
        }
    }
    menu.append(&folders_menu)?;

    menu.append(&PredefinedMenuItem::separator(app)?)?;
    let refresh_id = next_action_id(&mut map, TrayAction::Refresh);
    menu.append(&MenuItem::with_id(
        app,
        refresh_id,
        escape_menu_label(&model.refresh_label),
        true,
        None::<&str>,
    )?)?;
    let quit_id = next_action_id(&mut map, TrayAction::Quit);
    menu.append(&MenuItem::with_id(
        app,
        quit_id,
        escape_menu_label(&model.quit_label),
        true,
        None::<&str>,
    )?)?;

    Ok((menu, map))
}

async fn refresh_now(app: &tauri::AppHandle) -> anyhow::Result<()> {
    let _guard = refresh_lock().lock().await;
    if crate::migrate::reset_pending() {
        return Ok(());
    }
    crate::space::ready().await;

    let (profiles, folder_state) = tauri::async_runtime::spawn_blocking(|| {
        let profiles = crate::space::profile::list_all().unwrap_or_default();
        let folders = crate::space::folders::list().unwrap_or_default();
        (profiles, folders)
    })
    .await
    .unwrap_or_default();

    let running_ids: HashSet<String> = crate::space::running()
        .into_iter()
        .map(|r| r.profile_id)
        .collect();

    let model = build_tray_model(&profiles, &folder_state, &running_ids, current_lang());
    let (menu, new_actions) = build_tauri_menu(app, &model)?;
    if let Ok(mut guard) = actions_map().lock() {
        *guard = new_actions;
    }
    if let Some(tray) = app.tray_by_id("main") {
        tray.set_menu(Some(menu))?;
    }
    Ok(())
}

pub fn init(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let lang = current_lang();
    let initial_model = build_tray_model(&[], &FolderState::default(), &HashSet::new(), lang);
    let (menu, new_actions) = build_tauri_menu(app, &initial_model)?;
    if let Ok(mut guard) = actions_map().lock() {
        *guard = new_actions;
    }

    if let Some(icon) = app.default_window_icon().cloned() {
        let builder = TrayIconBuilder::with_id("main").icon(icon);
        // The macOS menu bar wants a stencil: drawn from the icon's
        // shape alone, so it is dark on a light bar and light on a
        // dark one instead of staying purple in both.
        #[cfg(target_os = "macos")]
        let builder = builder.icon_as_template(true);
        builder
            .tooltip("ShardX Launcher")
            .menu(&menu)
            .show_menu_on_left_click(false)
            .on_menu_event(|app, e| handle_menu_event(app, e.id.as_ref()))
            .on_tray_icon_event(|tray, e| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = e
                {
                    crate::show_main_window(tray.app_handle());
                }
            })
            .build(app)?;
    }

    Ok(())
}

fn handle_menu_event(app: &tauri::AppHandle, id: &str) {
    let action = actions_map()
        .lock()
        .ok()
        .and_then(|guard| guard.get(id).cloned());
    let Some(action) = action else {
        return;
    };

    match action {
        TrayAction::ShowLauncher => crate::show_main_window(app),
        TrayAction::Quit => crate::quit(app),
        other => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                execute_action(app, other).await;
            });
        }
    }
}

async fn focus_profile(id: &str) {
    if !crate::space::profile::in_active_space(id)
        || !crate::process::Tracker::shared().is_running(id)
    {
        return;
    }
    let bus_ok = crate::bus().await.ok().is_some_and(|b| b.focus(id));
    if !bus_ok {
        let win_ok = crate::process::Tracker::shared()
            .running_pid(id)
            .is_some_and(crate::win_window::focus_pid);
        if !win_ok {
            crate::notify_warning("Could not bring the profile window to front.");
        }
    }
}

async fn kill_profile_or_warn(id: &str) {
    if let Err(e) = crate::process::Tracker::shared().kill(id).await {
        crate::notify_warning(format!("Stop failed: {e}"));
    }
}

async fn execute_action(app: tauri::AppHandle, action: TrayAction) {
    match action {
        TrayAction::ShowLauncher => crate::show_main_window(&app),
        TrayAction::Quit => crate::quit(&app),
        TrayAction::Refresh => {
            if let Err(e) = refresh_now(&app).await {
                eprintln!("[tray] refresh failed: {e}");
            }
        }
        TrayAction::FocusProfile(id) => focus_profile(&id).await,
        TrayAction::StopProfile(id) => {
            kill_profile_or_warn(&id).await;
        }
        TrayAction::StopAllRunning => {
            let running = crate::space::running();
            for item in running {
                kill_profile_or_warn(&item.profile_id).await;
            }
        }
        TrayAction::LaunchOrFocusProfile(id) => {
            if crate::process::Tracker::shared().is_running(&id) {
                focus_profile(&id).await;
                return;
            }
            if crate::main_window().is_some() {
                crate::profile_shortcut::enqueue(&id, true);
                return;
            }
            if crate::space::profile::is_protected(&id) {
                crate::profile_shortcut::enqueue_and_show(&app, &id);
                return;
            }
            let b = match crate::bus().await {
                Ok(b) => b,
                Err(e) => {
                    crate::notify_warning(format!("Launch failed: {e}"));
                    crate::show_main_window(&app);
                    return;
                }
            };
            if let Err(e) = crate::launch::launch_profile_unlocked(
                &id,
                false,
                false,
                b.port,
                &b.token,
                None,
            )
            .await
            {
                crate::notify_warning(format!("Launch failed: {e}"));
                crate::show_main_window(&app);
            }
        }
        TrayAction::LaunchFolderAll(folder) => launch_folder_all(&folder).await,
        TrayAction::StopFolderAll(folder) => stop_folder_all(&folder).await,
    }
}

async fn launch_folder_all(folder: &str) {
    if crate::migrate::in_progress() {
        crate::notify_warning(crate::launch::LOCKED);
        return;
    }
    if crate::space::switching() {
        crate::notify_warning(crate::space::LAUNCH_WHILE_SWITCHING);
        return;
    }
    if !crate::sequential::launch_allowed() {
        crate::notify_warning("A sequential batch controls profile launches.");
        return;
    }

    crate::space::ready().await;
    let ticket = crate::space::Ticket::now();
    let (profiles, folder_state) = tauri::async_runtime::spawn_blocking(|| {
        let profiles = crate::space::profile::list_all().unwrap_or_default();
        let folders = crate::space::folders::list().unwrap_or_default();
        (profiles, folders)
    })
    .await
    .unwrap_or_default();

    if ticket.read_current().is_err() {
        crate::notify_warning(crate::space::LAUNCH_WHILE_SWITCHING);
        return;
    }

    let running_ids: HashSet<String> = crate::space::running()
        .into_iter()
        .map(|r| r.profile_id)
        .collect();

    let mut matching: Vec<&ProfileMeta> = profiles
        .iter()
        .filter(|p| in_any_folder(p, folder, &folder_state.parents))
        .collect();
    matching.sort_by(|a, b| compare_profiles(a, b));

    if crate::main_window().is_some() {
        let ids: Vec<String> = matching
            .iter()
            .filter(|p| !running_ids.contains(&p.id))
            .map(|p| p.id.clone())
            .collect();
        if !ids.is_empty() {
            enqueue_folder_launch(ids, ticket.epoch());
        }
        return;
    }

    let mut launch_ids: Vec<String> = Vec::new();
    let mut skipped_protected: usize = 0;

    for p in matching {
        if running_ids.contains(&p.id)
            || p.open_on.is_some()
            || p.rights.as_ref().is_some_and(|r| !r.start)
        {
            continue;
        }
        if p.protected {
            skipped_protected += 1;
            continue;
        }
        launch_ids.push(p.id.clone());
    }

    if skipped_protected > 0 {
        let msg = match current_lang() {
            TrayLang::Zh => format!("已跳过 {skipped_protected} 个受密码保护的配置。"),
            TrayLang::Ru => {
                format!("Пропущено защищённых паролем профилей: {skipped_protected}.")
            }
            TrayLang::En => {
                format!("Skipped {skipped_protected} password-protected profile(s).")
            }
        };
        crate::notify_warning(msg);
    }

    if launch_ids.is_empty() {
        return;
    }

    let b = match crate::bus().await {
        Ok(b) => b,
        Err(e) => {
            crate::notify_warning(format!("Launch failed: {e}"));
            return;
        }
    };

    for (idx, id) in launch_ids.iter().enumerate() {
        if crate::safe_close::active()
            || ticket.read_current().is_err()
            || crate::migrate::in_progress()
        {
            break;
        }
        if idx > 0 {
            tokio::time::sleep(FOLDER_LAUNCH_STAGGER).await;
            if crate::safe_close::active()
                || ticket.read_current().is_err()
                || crate::migrate::in_progress()
            {
                break;
            }
        }
        if crate::process::Tracker::shared().is_running(id) {
            continue;
        }
        if let Err(e) =
            crate::launch::launch_profile_unlocked(id, false, false, b.port, &b.token, None).await
        {
            crate::notify_warning(format!("Launch failed: {e}"));
        }
    }
}

async fn stop_folder_all(folder: &str) {
    crate::space::ready().await;
    let ticket = crate::space::Ticket::now();
    let (profiles, folder_state) = tauri::async_runtime::spawn_blocking(|| {
        let profiles = crate::space::profile::list_all().unwrap_or_default();
        let folders = crate::space::folders::list().unwrap_or_default();
        (profiles, folders)
    })
    .await
    .unwrap_or_default();

    if ticket.read_current().is_err() {
        return;
    }

    let running_ids: HashSet<String> = crate::space::running()
        .into_iter()
        .map(|r| r.profile_id)
        .collect();

    for p in profiles {
        if running_ids.contains(&p.id) && in_any_folder(&p, folder, &folder_state.parents) {
            kill_profile_or_warn(&p.id).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::profile::Origin;

    fn profile(id: &str, name: &str) -> ProfileMeta {
        ProfileMeta {
            proxy_route: None,
            proxy_chain_policy: Default::default(),
            gpu_preset_id: None,
            id: id.into(),
            name: name.into(),
            notes: String::new(),
            proxy_id: None,
            last_launched_at: None,
            created_at: None,
            pinned: false,
            folder: String::new(),
            folders: Vec::new(),
            total_runtime_ms: 0,
            color: None,
            extensions: Vec::new(),
            mobile: false,
            android_media: false,
            origin: Origin::Personal,
            rights: None,
            open_on: None,
            tags: None,
            sync: None,
            conflict_of: None,
            protected: false,
        }
    }

    #[test]
    fn profile_folders_of_prefers_non_empty_folders_and_deduplicates() {
        let mut p = profile("1", "Alpha");
        p.folder = "Legacy".into();
        assert_eq!(profile_folders_of(&p), vec!["Legacy"]);

        p.folders = vec![
            "  Work ".into(),
            "".into(),
            "Work".into(),
            "Social".into(),
        ];
        assert_eq!(profile_folders_of(&p), vec!["Work", "Social"]);

        let empty = profile("2", "Beta");
        assert!(profile_folders_of(&empty).is_empty());
    }

    #[test]
    fn folder_path_and_in_any_folder_handle_hierarchy_and_cycles() {
        let mut parents = BTreeMap::new();
        parents.insert("Ads".into(), "Work".into());
        parents.insert("US".into(), "Ads".into());
        assert_eq!(folder_path("US", &parents), "Work / Ads / US");

        let mut p_leaf = profile("1", "Leaf");
        p_leaf.folders = vec!["US".into()];
        assert!(in_any_folder(&p_leaf, "Work", &parents));
        assert!(in_any_folder(&p_leaf, "Ads", &parents));
        assert!(in_any_folder(&p_leaf, "US", &parents));
        assert!(!in_any_folder(&p_leaf, "Other", &parents));
        assert!(!in_any_folder(&p_leaf, "", &parents));

        let unfiled = profile("2", "Unfiled");
        assert!(in_any_folder(&unfiled, "", &parents));
        assert!(!in_any_folder(&unfiled, "Work", &parents));

        // Corrupt cycle must terminate cleanly.
        let mut cyclic = BTreeMap::new();
        cyclic.insert("A".into(), "B".into());
        cyclic.insert("B".into(), "A".into());
        assert_eq!(folder_path("A", &cyclic), "B / A");
        let mut p_cyc = profile("3", "Cyc");
        p_cyc.folder = "A".into();
        assert!(in_any_folder(&p_cyc, "B", &cyclic));
        assert!(!in_any_folder(&p_cyc, "C", &cyclic));
    }

    #[test]
    fn build_tray_model_sorts_quick_launch_and_caps_at_40() {
        let mut profiles = Vec::new();
        let mut p_pin_old = profile("id-pin-old", "beta");
        p_pin_old.pinned = true;
        p_pin_old.last_launched_at = Some("2026-01-01T00:00:00Z".into());

        let mut p_pin_new = profile("id-pin-new", "Zeta");
        p_pin_new.pinned = true;
        p_pin_new.last_launched_at = Some("2026-02-01T00:00:00Z".into());

        let mut p_recent = profile("id-recent", "delta");
        p_recent.last_launched_at = Some("2026-03-01T00:00:00Z".into());

        let p_alpha = profile("id-alpha", "alpha");
        let mut p_charlie = profile("id-charlie", "Charlie");
        p_charlie.protected = true;

        profiles.push(p_charlie);
        profiles.push(p_alpha);
        profiles.push(p_recent);
        profiles.push(p_pin_old);
        profiles.push(p_pin_new);

        for i in 0..40 {
            profiles.push(profile(&format!("extra-{i:02}"), &format!("z-{i:02}")));
        }

        let mut running = HashSet::new();
        running.insert("id-alpha".into());

        let model = build_tray_model(&profiles, &FolderState::default(), &running, TrayLang::En);
        assert_eq!(model.quick_launch.items.len(), 40);
        assert_eq!(
            model.quick_launch.overflow_label.as_deref(),
            Some("+5 more profiles…")
        );

        let top5: Vec<&str> = model.quick_launch.items[..5]
            .iter()
            .map(|i| i.label.as_str())
            .collect();
        assert_eq!(
            top5,
            vec![
                "★ Zeta",
                "★ beta",
                "delta",
                "● alpha",
                "Charlie 🔒",
            ]
        );
    }

    #[test]
    fn build_tray_model_folders_counts_protected_exclusion_and_unfiled() {
        let mut folder_state = FolderState {
            registry: vec!["Work".into(), "Ads".into(), "Empty".into()],
            meta: BTreeMap::new(),
            parents: BTreeMap::new(),
        };
        folder_state.parents.insert("Ads".into(), "Work".into());

        let mut p1 = profile("1", "IdleOpen");
        p1.folder = "Ads".into();

        let mut p2 = profile("2", "ProtectedIdle");
        p2.folder = "Ads".into();
        p2.protected = true;

        let mut p3 = profile("3", "RunningInWork");
        p3.folder = "Work".into();

        let p4 = profile("4", "LooseProfile");

        let mut p5 = profile("5", "UnregisteredFolder");
        p5.folders = vec!["AdHoc".into()];

        let mut running = HashSet::new();
        running.insert("3".into());

        let model = build_tray_model(
            &[p1, p2, p3, p4, p5],
            &folder_state,
            &running,
            TrayLang::Zh,
        );

        // Running section
        let run = model.running_section.as_ref().expect("running section");
        assert_eq!(run.label, "运行中 (1)");
        assert_eq!(run.stop_all_label, "■ 全部停止 (1)");
        assert_eq!(run.profiles.len(), 1);
        assert_eq!(run.profiles[0].id, "3");
        assert_eq!(run.profiles[0].focus_label, "聚焦窗口");
        assert_eq!(run.profiles[0].stop_label, "停止");

        // Folder order: Work, Ads, Empty (registry), AdHoc (profile ref), "" (unfiled)
        let keys: Vec<&str> = model
            .folders_section
            .folders
            .iter()
            .map(|f| f.folder_key.as_str())
            .collect();
        assert_eq!(keys, vec!["Work", "Ads", "Empty", "AdHoc", ""]);

        // Work includes p1, p2 (via Ads) and p3 (direct) -> total 3, running 1, launchable idle 1 (p1 only, p2 protected)
        let work = &model.folders_section.folders[0];
        assert_eq!(work.label, "Work (1/3)");
        assert_eq!(work.total_count, 3);
        assert_eq!(work.running_count, 1);
        assert_eq!(work.launchable_idle_count, 1);
        assert!(work.start_all_enabled);
        assert_eq!(work.start_all_label, "▶ 全部启动 (1)");
        assert_eq!(work.stop_all_label.as_deref(), Some("■ 全部停止 (1)"));

        // Ads has p1 and p2 -> total 2, running 0, launchable idle 1
        let ads = &model.folders_section.folders[1];
        assert_eq!(ads.label, "Work / Ads (2)");
        assert_eq!(ads.launchable_idle_count, 1);
        assert!(ads.start_all_enabled);
        assert_eq!(ads.stop_all_label, None);

        // Empty folder
        let empty = &model.folders_section.folders[2];
        assert_eq!(empty.label, "Empty (0)");
        assert!(!empty.start_all_enabled);
        assert_eq!(empty.empty_label.as_deref(), Some("暂无配置"));

        // Unfiled bucket
        let unfiled = &model.folders_section.folders[4];
        assert_eq!(unfiled.label, "未分组 (1)");
        assert_eq!(unfiled.folder_key, "");
    }

    #[test]
    fn build_tray_model_omits_running_and_unfiled_when_absent_and_localizes_ru() {
        let mut p1 = profile("1", "Shop");
        p1.folder = "Store".into();

        let model = build_tray_model(
            &[p1],
            &FolderState::default(),
            &HashSet::new(),
            TrayLang::Ru,
        );

        assert!(model.running_section.is_none());
        assert_eq!(model.show_launcher_label, "Показать окно");
        assert_eq!(model.quick_launch.label, "Быстрый запуск");
        assert_eq!(model.folders_section.label, "Папки");
        assert_eq!(model.refresh_label, "Обновить");
        assert_eq!(model.quit_label, "Выход");
        assert_eq!(model.folders_section.folders.len(), 1);
        assert_eq!(model.folders_section.folders[0].folder_key, "Store");
        assert_eq!(
            model.folders_section.folders[0].start_all_label,
            "▶ Запустить все (1)"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_menu_label_escapes_ampersands() {
        assert_eq!(escape_menu_label("A & B"), "A && B");
    }
}
