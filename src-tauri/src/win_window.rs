//! Windows browser-window title cleanup and taskbar grouping.

fn strip_shardx_brand<'a>(raw_title: &'a str, trimmed_name: &str) -> Option<&'a str> {
    let em_prefix = format!("ShardX ({trimmed_name}) — ");
    let hyphen_prefix = format!("ShardX ({trimmed_name}) - ");
    let bare = format!("ShardX ({trimmed_name})");
    let rest = raw_title
        .strip_prefix(&em_prefix)
        .or_else(|| raw_title.strip_prefix(&hyphen_prefix))
        .or_else(|| (raw_title == bare).then_some(""))?;
    let trimmed_end = rest.trim_end();
    Some(
        trimmed_end
            .strip_suffix(" - ShardX")
            .or_else(|| trimmed_end.strip_suffix(" — ShardX"))
            .unwrap_or(trimmed_end)
            .trim(),
    )
}

/// Rewrites Chromium's `"ShardX (<profile name>) — <page title> - ShardX"` title
/// into `"<profile name> — <page title>"` (or `"<profile name>"` when bare).
///
/// Returns `None` when `profile_name` is blank, the title does not carry the
/// `"ShardX (<profile name>)"` prefix, or it is already formatted.
pub fn format_profile_window_title(raw_title: &str, profile_name: &str) -> Option<String> {
    let profile_name = profile_name.trim();
    if profile_name.is_empty() {
        return None;
    }
    if raw_title == profile_name || raw_title.starts_with(&format!("{profile_name} — ")) {
        return None;
    }
    let page = strip_shardx_brand(raw_title, profile_name)?;
    if page.is_empty() {
        Some(profile_name.to_string())
    } else {
        Some(format!("{profile_name} — {page}"))
    }
}

/// Strips the profile name (both raw `"ShardX (<name>) — <page> - ShardX"` and
/// previously formatted `"<name> — <page>"`) when `show_profile_name` is off.
pub fn hide_profile_name_in_window_title(
    raw_title: &str,
    profile_name: &str,
    prev_applied_name: Option<&str>,
) -> Option<String> {
    let trimmed = profile_name.trim();
    if !trimmed.is_empty() {
        if let Some(page) = strip_shardx_brand(raw_title, trimmed) {
            if !page.is_empty() {
                return Some(page.to_string());
            }
        }
        if let Some(stripped) = rewrite_applied_window_title(raw_title, trimmed, None) {
            return Some(stripped);
        }
    }
    prev_applied_name.and_then(|prev| rewrite_applied_window_title(raw_title, prev, None))
}

/// Rewrites an already-formatted window title when a running profile is renamed
/// or when `show_profile_name` is turned off (`next_name` is `None`).
pub fn rewrite_applied_window_title(
    raw_title: &str,
    prev_name: &str,
    next_name: Option<&str>,
) -> Option<String> {
    let prev = prev_name.trim();
    if prev.is_empty() {
        return None;
    }
    let page = if raw_title == prev {
        ""
    } else if let Some(rest) = raw_title.strip_prefix(&format!("{prev} — ")) {
        rest.trim()
    } else {
        return None;
    };
    match next_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(next) if next == prev => None,
        Some(next) if page.is_empty() => Some(next.to_string()),
        Some(next) => Some(format!("{next} — {page}")),
        None if page.is_empty() => None,
        None => Some(page.to_string()),
    }
}

pub fn ensure_watcher_started() {
    imp::ensure_watcher_started();
}

pub fn sync_all_running() {
    imp::sync_all_running();
}

pub fn schedule_launch_sync() {
    imp::schedule_launch_sync();
}

pub fn prune_stale_hwnds() {
    imp::prune_stale_hwnds();
}

pub fn focus_pid(pid: u32) -> bool {
    imp::focus_pid(pid)
}

#[cfg(windows)]
mod imp {
    use super::{
        format_profile_window_title, hide_profile_name_in_window_title,
        rewrite_applied_window_title,
    };
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, EnumWindows, GetClassNameW, GetMessageW, GetWindow, GetWindowTextLengthW,
        GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
        SetForegroundWindow, SetWindowTextW, ShowWindow, TranslateMessage, GW_OWNER, MSG,
        SW_RESTORE,
    };

    const SHARED_MERGED_APP_ID: &str = "ShardX.MergedProfiles";
    const CHROME_WIDGET_CLASS: &str = "Chrome_WidgetWin_1";

    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
    const EVENT_OBJECT_CREATE: u32 = 0x8000;
    const EVENT_OBJECT_NAMECHANGE: u32 = 0x800C;
    const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
    const OBJID_WINDOW: i32 = 0;
    const CHILDID_SELF: i32 = 0;
    const VT_LPWSTR: u16 = 31;

    static ORIGINAL_APP_IDS: OnceLock<Mutex<HashMap<isize, Option<String>>>> = OnceLock::new();
    static LAST_APPLIED_NAMES: OnceLock<Mutex<HashMap<isize, String>>> = OnceLock::new();
    static SYNC_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    static SYNC_GEN: AtomicU64 = AtomicU64::new(0);
    static WATCHER_STARTED: OnceLock<()> = OnceLock::new();
    static SHOW_PROFILE_NAME: AtomicBool = AtomicBool::new(true);
    static MERGE_TASKBAR_ICONS: AtomicBool = AtomicBool::new(false);
    static FLAGS_INITIALIZED: OnceLock<()> = OnceLock::new();

    fn original_app_ids() -> &'static Mutex<HashMap<isize, Option<String>>> {
        ORIGINAL_APP_IDS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn last_applied_names() -> &'static Mutex<HashMap<isize, String>> {
        LAST_APPLIED_NAMES.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn sync_lock() -> &'static Mutex<()> {
        SYNC_LOCK.get_or_init(|| Mutex::new(()))
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    struct PropertyKey {
        fmtid: Guid,
        pid: u32,
    }

    const IID_IPROPERTY_STORE: Guid = Guid {
        data1: 0x886d8eeb,
        data2: 0x8cf2,
        data3: 0x4446,
        data4: [0x8d, 0x02, 0xcd, 0xba, 0x1d, 0xbd, 0xcf, 0x99],
    };

    const PKEY_APP_USER_MODEL_ID: PropertyKey = PropertyKey {
        fmtid: Guid {
            data1: 0x9f4c2855,
            data2: 0x9f79,
            data3: 0x4b39,
            data4: [0xa8, 0xd0, 0xe1, 0xd4, 0x2d, 0xe1, 0xd5, 0xf3],
        },
        pid: 5,
    };

    #[repr(C)]
    union PropVariantData {
        pwsz: *mut u16,
        _align64: u64,
        _two_ptrs: [*mut u8; 2],
    }

    #[repr(C)]
    struct PropVariant {
        vt: u16,
        reserved1: u16,
        reserved2: u16,
        reserved3: u16,
        data: PropVariantData,
    }

    impl PropVariant {
        fn zeroed() -> Self {
            Self {
                vt: 0,
                reserved1: 0,
                reserved2: 0,
                reserved3: 0,
                data: PropVariantData { _align64: 0 },
            }
        }
    }

    #[repr(C)]
    struct IPropertyStoreVtbl {
        query_interface: unsafe extern "system" fn(
            *mut IPropertyStore,
            *const Guid,
            *mut *mut c_void,
        ) -> i32,
        add_ref: unsafe extern "system" fn(*mut IPropertyStore) -> u32,
        release: unsafe extern "system" fn(*mut IPropertyStore) -> u32,
        get_count: unsafe extern "system" fn(*mut IPropertyStore, *mut u32) -> i32,
        get_at: unsafe extern "system" fn(*mut IPropertyStore, u32, *mut PropertyKey) -> i32,
        get_value:
            unsafe extern "system" fn(*mut IPropertyStore, *const PropertyKey, *mut PropVariant) -> i32,
        set_value: unsafe extern "system" fn(
            *mut IPropertyStore,
            *const PropertyKey,
            *const PropVariant,
        ) -> i32,
        commit: unsafe extern "system" fn(*mut IPropertyStore) -> i32,
    }

    #[repr(C)]
    struct IPropertyStore {
        vtbl: *const IPropertyStoreVtbl,
    }

    type WinEventProc = unsafe extern "system" fn(
        h_win_event_hook: *mut c_void,
        event: u32,
        hwnd: HWND,
        id_object: i32,
        id_child: i32,
        dw_event_thread: u32,
        dwms_event_time: u32,
    );

    #[link(name = "user32")]
    extern "system" {
        fn SetWinEventHook(
            event_min: u32,
            event_max: u32,
            hmod_win_event_proc: *mut c_void,
            pfn_win_event_proc: Option<WinEventProc>,
            id_process: u32,
            id_thread: u32,
            dw_flags: u32,
        ) -> *mut c_void;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
        fn PropVariantClear(pvar: *mut PropVariant) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHGetPropertyStoreForWindow(
            hwnd: HWND,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32;
    }

    struct ComScope {
        should_uninit: bool,
    }

    impl ComScope {
        fn enter() -> Self {
            // S_OK (0) and S_FALSE (1) require a matching CoUninitialize; RPC_E_CHANGED_MODE means
            // COM is already initialized on this thread with another concurrency model.
            let hr = unsafe {
                CoInitializeEx(
                    std::ptr::null_mut(),
                    COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
                )
            };
            Self {
                should_uninit: hr == 0 || hr == 1,
            }
        }
    }

    impl Drop for ComScope {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct PropertyStoreGuard(*mut IPropertyStore);

    impl Drop for PropertyStoreGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    ((*(*self.0).vtbl).release)(self.0);
                }
            }
        }
    }

    struct OwnedPropVariant(PropVariant);

    impl Drop for OwnedPropVariant {
        fn drop(&mut self) {
            unsafe {
                PropVariantClear(&mut self.0);
            }
        }
    }

    fn open_property_store(hwnd: HWND) -> Option<PropertyStoreGuard> {
        let mut raw: *mut c_void = std::ptr::null_mut();
        let hr = unsafe { SHGetPropertyStoreForWindow(hwnd, &IID_IPROPERTY_STORE, &mut raw) };
        if hr < 0 || raw.is_null() {
            return None;
        }
        Some(PropertyStoreGuard(raw.cast::<IPropertyStore>()))
    }

    fn read_app_user_model_id(store: &PropertyStoreGuard) -> Option<String> {
        let mut pv = OwnedPropVariant(PropVariant::zeroed());
        let hr = unsafe { ((*(*store.0).vtbl).get_value)(store.0, &PKEY_APP_USER_MODEL_ID, &mut pv.0) };
        if hr < 0 {
            return None;
        }
        if pv.0.vt != VT_LPWSTR {
            return Some(String::new());
        }
        let ptr = unsafe { pv.0.data.pwsz };
        if ptr.is_null() {
            return Some(String::new());
        }
        let mut len = 0usize;
        unsafe {
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            Some(String::from_utf16_lossy(slice))
        }
    }

    fn write_app_user_model_id(store: &PropertyStoreGuard, app_id: Option<&str>) -> bool {
        let mut wide: Vec<u16>;
        let pv = match app_id {
            Some(id) if !id.is_empty() => {
                wide = id.encode_utf16().chain(std::iter::once(0)).collect();
                PropVariant {
                    vt: VT_LPWSTR,
                    reserved1: 0,
                    reserved2: 0,
                    reserved3: 0,
                    data: PropVariantData {
                        pwsz: wide.as_mut_ptr(),
                    },
                }
            }
            _ => PropVariant::zeroed(),
        };
        let hr = unsafe { ((*(*store.0).vtbl).set_value)(store.0, &PKEY_APP_USER_MODEL_ID, &pv) };
        if hr < 0 {
            return false;
        }
        let commit_hr = unsafe { ((*(*store.0).vtbl).commit)(store.0) };
        commit_hr >= 0
    }

    fn is_chrome_top_level_window(hwnd: HWND) -> bool {
        unsafe {
            if !GetWindow(hwnd, GW_OWNER).is_null() {
                return false;
            }
            let mut buf = [0u16; 64];
            let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if n <= 0 {
                return false;
            }
            String::from_utf16_lossy(&buf[..n as usize]) == CHROME_WIDGET_CLASS
        }
    }

    fn read_window_title(hwnd: HWND) -> Option<String> {
        unsafe {
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return Some(String::new());
            }
            let mut buf = vec![0u16; (len as usize) + 1];
            let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if copied <= 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buf[..copied as usize]))
        }
    }

    fn write_window_title(hwnd: HWND, title: &str) {
        let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            SetWindowTextW(hwnd, wide.as_ptr());
        }
    }

    fn sync_hwnd(
        hwnd: HWND,
        profile_name: &str,
        show_profile_name: bool,
        merge_taskbar_icons: bool,
    ) {
        let key = hwnd as isize;
        let trimmed_name = profile_name.trim();

        if show_profile_name {
            if let Some(title) = read_window_title(hwnd) {
                let prev_name = last_applied_names()
                    .lock()
                    .ok()
                    .and_then(|map| map.get(&key).cloned());
                let updated = format_profile_window_title(&title, trimmed_name).or_else(|| {
                    prev_name
                        .as_deref()
                        .and_then(|prev| rewrite_applied_window_title(&title, prev, Some(trimmed_name)))
                });
                if let Some(formatted) = updated {
                    write_window_title(hwnd, &formatted);
                }
                if !trimmed_name.is_empty() {
                    if let Ok(mut map) = last_applied_names().lock() {
                        map.insert(key, trimmed_name.to_string());
                    }
                }
            }
        } else {
            let prev_name = last_applied_names()
                .lock()
                .ok()
                .and_then(|mut map| map.remove(&key));
            if let Some(title) = read_window_title(hwnd) {
                if let Some(stripped) =
                    hide_profile_name_in_window_title(&title, trimmed_name, prev_name.as_deref())
                {
                    write_window_title(hwnd, &stripped);
                }
            }
        }

        if merge_taskbar_icons {
            let Some(store) = open_property_store(hwnd) else {
                return;
            };
            let Some(current) = read_app_user_model_id(&store) else {
                return;
            };
            if current != SHARED_MERGED_APP_ID {
                if let Ok(mut map) = original_app_ids().lock() {
                    map.entry(key)
                        .or_insert_with(|| (!current.is_empty()).then_some(current));
                }
                let _ = write_app_user_model_id(&store, Some(SHARED_MERGED_APP_ID));
            }
        } else {
            let saved = original_app_ids()
                .lock()
                .ok()
                .and_then(|map| map.get(&key).cloned());
            let Some(store) = open_property_store(hwnd) else {
                return;
            };
            let Some(current) = read_app_user_model_id(&store) else {
                return;
            };
            match saved {
                Some(Some(original)) => {
                    if current != original {
                        let _ = write_app_user_model_id(&store, Some(&original));
                    }
                }
                Some(None) => {
                    if !current.is_empty() {
                        let _ = write_app_user_model_id(&store, None);
                    }
                }
                None if current == SHARED_MERGED_APP_ID => {
                    let _ = write_app_user_model_id(&store, None);
                }
                None => {}
            }
        }
    }

    fn load_window_flags() -> (bool, bool) {
        match crate::settings::load() {
            Ok(s) => (s.show_profile_name, s.merge_taskbar_icons),
            Err(_) => (true, false),
        }
    }

    fn cached_window_flags() -> (bool, bool) {
        FLAGS_INITIALIZED.get_or_init(|| {
            let (show, merge) = load_window_flags();
            SHOW_PROFILE_NAME.store(show, Ordering::Relaxed);
            MERGE_TASKBAR_ICONS.store(merge, Ordering::Relaxed);
        });
        (
            SHOW_PROFILE_NAME.load(Ordering::Relaxed),
            MERGE_TASKBAR_ICONS.load(Ordering::Relaxed),
        )
    }

    fn refresh_window_flags() -> (bool, bool) {
        let (show, merge) = load_window_flags();
        let _ = FLAGS_INITIALIZED.set(());
        SHOW_PROFILE_NAME.store(show, Ordering::Relaxed);
        MERGE_TASKBAR_ICONS.store(merge, Ordering::Relaxed);
        (show, merge)
    }

    unsafe extern "system" fn win_event_proc(
        _h_win_event_hook: *mut c_void,
        _event: u32,
        hwnd: HWND,
        id_object: i32,
        id_child: i32,
        _dw_event_thread: u32,
        _dwms_event_time: u32,
    ) {
        if id_object != OBJID_WINDOW || id_child != CHILDID_SELF || hwnd.is_null() {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let Some(profile_name) = crate::process::Tracker::shared().profile_name_for_pid(pid) else {
            return;
        };
        if !is_chrome_top_level_window(hwnd) {
            return;
        }
        let (show_profile_name, merge_taskbar_icons) = cached_window_flags();
        sync_hwnd(hwnd, &profile_name, show_profile_name, merge_taskbar_icons);
    }

    pub fn ensure_watcher_started() {
        let _ = cached_window_flags();
        WATCHER_STARTED.get_or_init(|| {
            let _ = std::thread::Builder::new()
                .name("win-window-watcher".into())
                .spawn(|| {
                    let _com = ComScope::enter();
                    let create_hook = unsafe {
                        SetWinEventHook(
                            EVENT_OBJECT_CREATE,
                            EVENT_OBJECT_CREATE,
                            std::ptr::null_mut(),
                            Some(win_event_proc),
                            0,
                            0,
                            WINEVENT_OUTOFCONTEXT,
                        )
                    };
                    let name_hook = unsafe {
                        SetWinEventHook(
                            EVENT_OBJECT_NAMECHANGE,
                            EVENT_OBJECT_NAMECHANGE,
                            std::ptr::null_mut(),
                            Some(win_event_proc),
                            0,
                            0,
                            WINEVENT_OUTOFCONTEXT,
                        )
                    };
                    if create_hook.is_null() && name_hook.is_null() {
                        return;
                    }
                    let mut msg: MSG = unsafe { std::mem::zeroed() };
                    unsafe {
                        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                });
        });
    }

    pub fn sync_all_running() {
        let _guard = sync_lock().lock().unwrap_or_else(|e| e.into_inner());
        let (show_profile_name, merge_taskbar_icons) = refresh_window_flags();
        let tracked = crate::process::Tracker::shared().tracked_windows();
        if tracked.is_empty() {
            return;
        }
        let _com = ComScope::enter();
        struct State<'a> {
            tracked: &'a [(u32, String)],
            show_profile_name: bool,
            merge_taskbar_icons: bool,
        }
        unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let state = unsafe { &*(lparam as *const State<'_>) };
            let mut pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut pid);
            }
            let Some((_, profile_name)) = state.tracked.iter().find(|(p, _)| *p == pid) else {
                return 1;
            };
            if !is_chrome_top_level_window(hwnd) {
                return 1;
            }
            sync_hwnd(
                hwnd,
                profile_name,
                state.show_profile_name,
                state.merge_taskbar_icons,
            );
            1
        }
        let state = State {
            tracked: &tracked,
            show_profile_name,
            merge_taskbar_icons,
        };
        unsafe {
            EnumWindows(Some(each), &state as *const State<'_> as LPARAM);
        }
    }

    pub fn schedule_launch_sync() {
        let gen = SYNC_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        tokio::spawn(async move {
            for delay_ms in [300u64, 600, 1100] {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                if SYNC_GEN.load(Ordering::SeqCst) != gen {
                    return;
                }
                sync_all_running();
            }
        });
    }

    pub fn prune_stale_hwnds() {
        if let Some(map) = ORIGINAL_APP_IDS.get() {
            if let Ok(mut guard) = map.lock() {
                guard.retain(|&hwnd, _| unsafe { IsWindow(hwnd as HWND) != 0 });
            }
        }
        if let Some(map) = LAST_APPLIED_NAMES.get() {
            if let Ok(mut guard) = map.lock() {
                guard.retain(|&hwnd, _| unsafe { IsWindow(hwnd as HWND) != 0 });
            }
        }
    }

    pub fn focus_pid(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        struct FocusState {
            pid: u32,
            focused: bool,
        }
        unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let state = unsafe { &mut *(lparam as *mut FocusState) };
            if unsafe { IsWindowVisible(hwnd) == 0 } || !is_chrome_top_level_window(hwnd) {
                return 1;
            }
            let mut win_pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut win_pid);
            }
            if win_pid != state.pid {
                return 1;
            }
            unsafe {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                state.focused = SetForegroundWindow(hwnd) != 0;
            }
            0
        }
        let mut state = FocusState {
            pid,
            focused: false,
        };
        unsafe {
            EnumWindows(Some(each), &mut state as *mut FocusState as LPARAM);
        }
        state.focused
    }

    #[cfg(test)]
    pub(super) mod test_helpers {
        use super::*;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_OVERLAPPEDWINDOW,
        };

        pub fn dummy_window_roundtrip() {
            let _com = ComScope::enter();
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let initial_title: Vec<u16> = "ShardX (My Profile) — Welcome - ShardX\0"
                .encode_utf16()
                .collect();
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    initial_title.as_ptr(),
                    WS_OVERLAPPEDWINDOW,
                    0,
                    0,
                    100,
                    100,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            assert!(!hwnd.is_null(), "CreateWindowExW returned null");

            let title = read_window_title(hwnd).expect("read initial title");
            let formatted = format_profile_window_title(&title, "My Profile")
                .expect("format profile window title");
            assert_eq!(formatted, "My Profile — Welcome");
            write_window_title(hwnd, &formatted);
            assert_eq!(
                read_window_title(hwnd).as_deref(),
                Some("My Profile — Welcome")
            );

            let store = open_property_store(hwnd).expect("SHGetPropertyStoreForWindow");
            let initial_id = read_app_user_model_id(&store).expect("read initial AppUserModelID");
            assert_eq!(initial_id, "");
            assert!(write_app_user_model_id(&store, Some(SHARED_MERGED_APP_ID)));
            assert_eq!(
                read_app_user_model_id(&store).as_deref(),
                Some(SHARED_MERGED_APP_ID)
            );
            assert!(write_app_user_model_id(&store, None));
            assert_eq!(read_app_user_model_id(&store).as_deref(), Some(""));
            assert!(write_app_user_model_id(&store, Some("ShardX.Profile.Test")));
            assert_eq!(
                read_app_user_model_id(&store).as_deref(),
                Some("ShardX.Profile.Test")
            );

            unsafe {
                DestroyWindow(hwnd);
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn ensure_watcher_started() {}
    pub fn sync_all_running() {}
    pub fn schedule_launch_sync() {}
    pub fn prune_stale_hwnds() {}
    pub fn focus_pid(_pid: u32) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{
        format_profile_window_title, hide_profile_name_in_window_title,
        rewrite_applied_window_title,
    };

    #[test]
    fn rewrites_em_dash_title_and_strips_trailing_brand() {
        assert_eq!(
            format_profile_window_title("ShardX (Amazon US) — Google - ShardX", "Amazon US")
                .as_deref(),
            Some("Amazon US — Google")
        );
        assert_eq!(
            format_profile_window_title("ShardX (Amazon US) - Google — ShardX", "Amazon US")
                .as_deref(),
            Some("Amazon US — Google")
        );
        assert_eq!(
            format_profile_window_title("ShardX (Amazon US) — Google - ShardX", "  Amazon US  ")
                .as_deref(),
            Some("Amazon US — Google")
        );
    }

    #[test]
    fn rewrites_renamed_and_hidden_applied_titles() {
        assert_eq!(
            rewrite_applied_window_title("OldName — Example", "OldName", Some("NewName"))
                .as_deref(),
            Some("NewName — Example")
        );
        assert_eq!(
            rewrite_applied_window_title("OldName", "OldName", Some("NewName")).as_deref(),
            Some("NewName")
        );
        assert_eq!(
            rewrite_applied_window_title("OldName — Example", "OldName", None).as_deref(),
            Some("Example")
        );
        assert_eq!(
            rewrite_applied_window_title("OldName — Example", "OldName", Some("OldName")),
            None
        );
    }

    #[test]
    fn hides_profile_name_across_repeated_title_changes() {
        assert_eq!(
            hide_profile_name_in_window_title("Name — Page 1", "Name", Some("Name")).as_deref(),
            Some("Page 1")
        );
        assert_eq!(
            hide_profile_name_in_window_title("ShardX (Name) — Page 2 - ShardX", "Name", None)
                .as_deref(),
            Some("Page 2")
        );
        assert_eq!(
            hide_profile_name_in_window_title("Page 2", "Name", None),
            None
        );
    }

    #[test]
    fn handles_profile_name_with_parentheses() {
        assert_eq!(
            format_profile_window_title("ShardX (a (1)) — New Tab - ShardX", "a (1)").as_deref(),
            Some("a (1) — New Tab")
        );
    }

    #[test]
    fn handles_bare_shardx_prefix_without_page_title() {
        assert_eq!(
            format_profile_window_title("ShardX (Name)", "Name").as_deref(),
            Some("Name")
        );
        assert_eq!(
            format_profile_window_title("ShardX (Name) —  - ShardX", "Name").as_deref(),
            Some("Name")
        );
    }

    #[test]
    fn idempotent_for_already_formatted_titles() {
        assert_eq!(format_profile_window_title("Name", "Name"), None);
        assert_eq!(format_profile_window_title("Name — Google", "Name"), None);
    }

    #[test]
    fn leaves_unrelated_and_blank_profile_titles_untouched() {
        assert_eq!(
            format_profile_window_title("DevTools - example.com", "Name"),
            None
        );
        assert_eq!(
            format_profile_window_title("ShardX (Other) — Page - ShardX", "Name"),
            None
        );
        assert_eq!(
            format_profile_window_title("ShardX (Name) — Page - ShardX", "   "),
            None
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_property_store_and_title_roundtrip_on_dummy_window() {
        super::imp::test_helpers::dummy_window_roundtrip();
    }

    #[test]
    fn focus_pid_zero_returns_false() {
        assert!(!super::focus_pid(0));
    }
}
