use anyhow::Context;
use anyhow::Result;
use std::path::{Path, PathBuf};

pub(crate) const ROOT_NAME: &str = "ShardXData";
pub(crate) const LEGACY_ROOT_NAME: &str = "ShyShardData";
pub(crate) const STORE_DIR: &str = "shardx-launcher";

/// Validate a destination before a long copy. This is deliberately a small
/// create-new probe so removable drives and network folders fail before any
/// snapshot is published. The caller still owns the final atomic rename.
pub(crate) fn ensure_writable_directory(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    let probe = path.join(format!(".shardx-write-check-{}", uuid::Uuid::new_v4()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .with_context(|| format!("{} is not writable", path.display()))?;
    use std::io::Write;
    file.write_all(b"ok")?;
    file.sync_all()?;
    drop(file);
    std::fs::remove_file(&probe)?;
    Ok(())
}

/// An adjacent directory opts a Windows launcher into Portable Mode.
/// Cache discovery for the lifetime of the process, even if the drive is removed.
pub(crate) fn root() -> Result<Option<PathBuf>> {
    #[cfg(all(windows, not(test)))]
    {
        use std::sync::OnceLock;
        static ROOT: OnceLock<Result<Option<PathBuf>, String>> = OnceLock::new();
        let root = ROOT.get_or_init(|| {
            std::env::current_exe()
                .map_err(anyhow::Error::from)
                .and_then(|exe| discover_at(&exe))
                .map_err(|error| format!("{error:#}"))
        });
        root.clone().map_err(anyhow::Error::msg)
    }
    #[cfg(not(all(windows, not(test))))]
    Ok(None)
}

#[cfg(any(windows, test))]
fn inspect_root_candidate(dir: &Path) -> Result<Option<PathBuf>> {
    match dir.symlink_metadata() {
        Ok(_) => {
            let path = dir
                .canonicalize()
                .with_context(|| format!("Open {}", dir.display()))?;
            anyhow::ensure!(path.is_dir(), "{} must be a directory", path.display());
            Ok(Some(path))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Open {}", dir.display())),
    }
}

#[cfg(any(windows, test))]
fn discover_at(exe: &std::path::Path) -> Result<Option<PathBuf>> {
    for name in [ROOT_NAME, LEGACY_ROOT_NAME] {
        if let Some(path) = inspect_root_candidate(&exe.with_file_name(name))? {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// Every existing portable data folder beside the current executable (`ShardXData`
/// and legacy `ShyShardData`), used to keep snapshots outside portable roots.
pub(crate) fn sibling_roots() -> Vec<PathBuf> {
    #[cfg(all(windows, not(test)))]
    {
        let Ok(exe) = std::env::current_exe() else {
            return Vec::new();
        };
        return [ROOT_NAME, LEGACY_ROOT_NAME]
            .into_iter()
            .filter_map(|name| exe.with_file_name(name).canonicalize().ok())
            .filter(|path| path.is_dir())
            .collect();
    }
    #[cfg(not(all(windows, not(test))))]
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::{discover_at, ensure_writable_directory, LEGACY_ROOT_NAME, ROOT_NAME};
    use std::fs;

    #[test]
    fn portable_root_is_discovered_again_beside_the_moved_launcher() {
        let work = crate::store::test_root("portable-move");
        let original = work.path.join("original");
        let moved = work.path.join("moved");
        fs::create_dir(&original).unwrap();
        let exe = original.join("ShardX.exe");
        assert_eq!(discover_at(&exe).unwrap(), None);
        let data = original.join(ROOT_NAME);
        fs::write(&data, b"not a directory").unwrap();
        assert!(discover_at(&exe).is_err());
        fs::remove_file(&data).unwrap();
        fs::create_dir(&data).unwrap();
        fs::write(data.join("settings.json"), b"{}").unwrap();
        assert_eq!(
            discover_at(&exe).unwrap(),
            Some(data.canonicalize().unwrap())
        );

        fs::rename(&original, &moved).unwrap();
        let data = discover_at(&moved.join("ShardX.exe")).unwrap().unwrap();
        assert_eq!(data, moved.join(ROOT_NAME).canonicalize().unwrap());
        assert_eq!(fs::read(data.join("settings.json")).unwrap(), b"{}");
    }

    #[test]
    fn portable_root_falls_back_to_legacy_shyshard_data_and_prefers_shardx_data() {
        let work = crate::store::test_root("portable-legacy-fallback");
        let exe = work.path.join("ShardX.exe");
        let legacy = work.path.join(LEGACY_ROOT_NAME);
        fs::create_dir(&legacy).unwrap();
        assert_eq!(
            discover_at(&exe).unwrap(),
            Some(legacy.canonicalize().unwrap())
        );

        let preferred = work.path.join(ROOT_NAME);
        fs::create_dir(&preferred).unwrap();
        assert_eq!(
            discover_at(&exe).unwrap(),
            Some(preferred.canonicalize().unwrap())
        );
    }

    #[test]
    fn writable_directory_probe_is_removed_after_a_successful_check() {
        let work = crate::store::test_root("portable-writable");
        let destination = work.path.join("removable-drive").join("exports");
        ensure_writable_directory(&destination).unwrap();
        assert!(destination.is_dir());
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
    }
}

/// The installer and each portable root have independent single-instance IDs.
pub(crate) fn configure(
    context: &mut tauri::Context<tauri::Wry>,
) -> Result<Option<tauri::utils::config::WindowConfig>> {
    use sha2::{Digest, Sha256};
    let Some(root) = root()? else { return Ok(None) };
    let webview = root.join("WebView2");
    std::fs::create_dir_all(&webview)?;
    let data = root.join(STORE_DIR);
    std::fs::create_dir_all(&data)?;
    let probe = data.join(format!(".write-check-{}", uuid::Uuid::new_v4()));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?
        .sync_all()?;
    std::fs::remove_file(probe)?;
    let digest = Sha256::digest(root.as_os_str().as_encoded_bytes());
    let config = context.config_mut();
    config.identifier = format!("{}.portable.{digest:x}", config.identifier);
    // WebView2 reads this for both the main window and dynamically created panels.
    // This runs before the Tauri runtime starts any threads.
    #[cfg(windows)]
    unsafe {
        std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", &webview);
    }
    // Build this window in the app's setup hook so launch errors can include
    // the portable data location instead of panicking inside Tauri setup.
    let main = config
        .app
        .windows
        .iter_mut()
        .find(|window| window.label == "main")
        .context("Portable launcher is missing its main window configuration")?;
    main.create = false;
    main.data_directory = Some(webview);
    Ok(Some(main.clone()))
}

pub(crate) fn report_start_error(error: &anyhow::Error) {
    let message =
        format!("无法启动便携模式。请检查 ShardXData 的目录权限，或将便携目录移到可写位置后重试。\n\n{error:#}");
    eprintln!("[launcher] {message}");
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
        let text: Vec<u16> = message.encode_utf16().chain([0]).collect();
        let title: Vec<u16> = "ShardX".encode_utf16().chain([0]).collect();
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_ICONERROR,
            );
        }
    }
}
