//! Moving the data root. Copy, verify, then delete — a rename cannot cross
//! disks. `launch` checks the lock, so the UI is not the only guard.

use crate::{settings, store};
use anyhow::{Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Emitter;

static MIGRATING: AtomicBool = AtomicBool::new(false);
/// A Delete all data that has not finished: its journal
/// (`reset-in-progress.json`) is in the config folder (reset.rs).
static RESET_PENDING: AtomicBool = AtomicBool::new(false);

/// True while the data is being moved or reset, or while a reset that did
/// not finish waits to be undone or finished: nothing starts, runs, writes
/// through the local API, or moves meanwhile.
pub fn in_progress() -> bool {
    moving() || RESET_PENDING.load(Ordering::SeqCst)
}

/// A move or reset that currently holds the disk lock. A recovery journal on
/// disk blocks data writes, but the launcher can be closed and reopened.
pub(crate) fn moving() -> bool {
    MIGRATING.load(Ordering::SeqCst)
}

pub fn set_reset_pending(on: bool) {
    RESET_PENDING.store(on, Ordering::SeqCst);
}

pub fn reset_pending() -> bool {
    RESET_PENDING.load(Ordering::SeqCst)
}

/// Delete all data (reset.rs) takes the same lock, so nothing starts, runs
/// or moves while it moves the data aside. False when a move (or a reset)
/// holds it.
pub fn hold() -> bool {
    if MIGRATING.swap(true, Ordering::SeqCst) {
        return false;
    }
    if crate::safe_close::active() {
        release();
        return false;
    }
    true
}

pub fn release() {
    MIGRATING.store(false, Ordering::SeqCst);
}

/// Keeps the data lock with the task that is doing the work.
pub(crate) struct Guard(());

impl Guard {
    pub(crate) fn acquire() -> Result<Self> {
        if !hold() {
            anyhow::bail!(
                "a migration, reset, snapshot, or safe close operation is already in progress"
            );
        }
        Ok(Self(()))
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        release();
    }
}

/// Tests that hold the lock, or that a held lock would change (the local
/// API's answers), take turns through this.
#[cfg(test)]
pub fn serial() -> std::sync::MutexGuard<'static, ()> {
    static M: std::sync::Mutex<()> = std::sync::Mutex::new(());
    M.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the progress bar reads.
#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    /// "scan" | "copy" | "verify" | "cleanup" | "done"
    pub phase: &'static str,
    pub done: u64,
    pub total: u64,
    pub percent: u8,
    /// File currently being moved, relative to the root.
    pub current: String,
}

#[derive(Debug, Serialize)]
pub struct MigrationResult {
    pub files: u64,
    pub cleanup_errors: Vec<String>,
}

/// Directories that move; everything else in the config dir stays where the
/// launcher can always find it. A team copy kept for a new invite moves too,
/// or no sweep would find it again.
const MOVED: &[&str] = &[
    "profiles",
    "user-data",
    "extensions",
    "trash",
    "team-open",
    "team-recovery",
    "protected",
];

fn emit(app: &tauri::AppHandle, p: Progress) {
    let _ = app.emit("data-migration", p);
}

/// Move the data root to `dst`. Cleanup errors leave the new root active.
pub fn run(app: &tauri::AppHandle, dst: &Path) -> Result<MigrationResult> {
    run_with(dst, &|p| emit(app, p))
}

/// The move, telling its progress to `emit`.
pub(crate) fn run_with(dst: &Path, emit: &dyn Fn(Progress)) -> Result<MigrationResult> {
    let guard = Guard::acquire()?;
    if reset_pending() {
        anyhow::bail!("a reset didn’t finish: restart ShardBrowser to undo or finish it first");
    }
    let out = refuse_while_busy()
        .and_then(|()| require_idle_profiles())
        .and_then(|()| do_run(dst, emit));
    drop(guard);
    if out.is_err() {
        emit(Progress {
            phase: "done",
            done: 0,
            total: 0,
            percent: 100,
            current: String::new(),
        });
    }
    out
}

/// A profile starting, or a team profile open here (its copy is under the data folder).
pub(crate) fn refuse_while_busy() -> Result<()> {
    if crate::launch::in_flight() > 0 {
        anyhow::bail!("a profile is starting: try again once it has started");
    }
    // Its data is open under the data folder until the browser closes and it is sealed.
    if crate::space::profile::any_unsealed() {
        anyhow::bail!("a protected profile is running: close it, then try again");
    }
    crate::space::open::refuse_while_open().map_err(anyhow::Error::msg)
}

/// Check under the data lock so a concurrent launch is either counted or blocked.
pub(crate) fn require_idle_profiles() -> Result<()> {
    refuse_while_busy()?;
    anyhow::ensure!(
        crate::process::Tracker::shared().is_idle(),
        "close every running profile and wait for it to finish saving"
    );
    Ok(())
}

fn resolve_planned_path(path: &Path) -> Result<PathBuf> {
    let mut existing = path.to_path_buf();
    let mut tail = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name() else {
            break;
        };
        tail.push(name.to_os_string());
        if !existing.pop() {
            break;
        }
    }
    let mut resolved = if existing.exists() {
        existing.canonicalize()?
    } else {
        existing
    };
    for part in tail.into_iter().rev() {
        resolved.push(part);
    }
    Ok(resolved)
}

fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .eq_ignore_ascii_case(b.to_string_lossy().trim_end_matches(['\\', '/']))
    } else {
        a == b
    }
}

fn path_starts_with(candidate: &Path, root: &Path) -> bool {
    if cfg!(windows) {
        let c = candidate.to_string_lossy().to_ascii_lowercase();
        let r = root.to_string_lossy().to_ascii_lowercase();
        let c_t = c.trim_end_matches(['\\', '/']);
        let r_t = r.trim_end_matches(['\\', '/']);
        c_t == r_t
            || c_t
                .strip_prefix(r_t)
                .is_some_and(|rest| rest.starts_with('\\') || rest.starts_with('/'))
    } else {
        candidate.starts_with(root)
    }
}

fn do_run(dst: &Path, emit: &dyn Fn(Progress)) -> Result<MigrationResult> {
    let src = store::data_root()?;
    let source = src.canonicalize()?;
    if let Ok(planned) = resolve_planned_path(dst) {
        if same_path(&planned, &source) {
            anyhow::bail!("that is already where the data lives");
        }
        if path_starts_with(&planned, &source) {
            anyhow::bail!("the new folder cannot be inside the current one");
        }
    }
    if same_path(dst, src.as_path()) {
        anyhow::bail!("that is already where the data lives");
    }
    if path_starts_with(dst, &src) {
        anyhow::bail!("the new folder cannot be inside the current one");
    }
    std::fs::create_dir_all(dst).with_context(|| format!("create {}", dst.display()))?;
    let target = dst.canonicalize()?;
    anyhow::ensure!(
        !same_path(&target, &source),
        "that is already where the data lives"
    );
    anyhow::ensure!(
        !path_starts_with(&target, &source),
        "the new folder cannot be inside the current one"
    );
    ensure_destination_is_empty(&target, None)?;

    let staging = target.join(format!(".ShyShardMigration-{}.tmp", uuid::Uuid::new_v4()));
    std::fs::create_dir(&staging).with_context(|| format!("{} is not writable", dst.display()))?;
    let copy = (|| -> Result<u64> {
        let total = copy_and_verify(&src, &staging, emit)?;
        if total > 0 {
            emit(Progress {
                phase: "cleanup",
                done: total,
                total,
                percent: 100,
                current: String::new(),
            });
        }
        publish_copy(dst, &target, &staging)?;
        Ok(total)
    })();
    let staging_cleanup = if staging.canonicalize().ok().as_ref() == Some(&staging) {
        std::fs::remove_dir_all(&staging)
            .err()
            .map(|error| format!("{}: {error}", staging.display()))
    } else {
        None
    };
    let total = copy.map_err(|error| match &staging_cleanup {
        Some(cleanup) => {
            let message = format!("{error}. Could not clear the temporary copy {cleanup}");
            error.context(message)
        }
        None => error,
    })?;
    let mut cleanup_errors = if total > 0 {
        cleanup_old_roots(&src)
    } else {
        Vec::new()
    };
    cleanup_errors.extend(staging_cleanup);
    emit(Progress {
        phase: "done",
        done: total,
        total,
        percent: 100,
        current: String::new(),
    });
    Ok(MigrationResult {
        files: total,
        cleanup_errors,
    })
}

fn copy_and_verify(src: &Path, staging: &Path, emit: &dyn Fn(Progress)) -> Result<u64> {
    emit(Progress {
        phase: "scan",
        done: 0,
        total: 0,
        percent: 0,
        current: String::new(),
    });
    let mut files: Vec<(PathBuf, PathBuf)> = Vec::new();
    for name in MOVED {
        let from = src.join(name);
        if from.exists() {
            collect(&from, &staging.join(name), &mut files)?;
        }
    }
    let total = files.len() as u64;
    if total == 0 {
        return Ok(0);
    }

    let mut done = 0u64;
    for (from, to) in &files {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(from, to)
            .with_context(|| format!("copy {} → {}", from.display(), to.display()))?;
        done += 1;
        // One event per file is noise on a profile with ten thousand cache
        // entries; the bar only needs to move.
        if done % 25 == 0 || done == total {
            emit(Progress {
                phase: "copy",
                done,
                total,
                percent: ((done * 100) / total) as u8,
                current: from.strip_prefix(src).unwrap_or(from).display().to_string(),
            });
        }
    }

    emit(Progress {
        phase: "verify",
        done,
        total,
        percent: 100,
        current: String::new(),
    });
    for (from, to) in &files {
        if !files_match(from, to)
            .with_context(|| format!("verify {} against {}", from.display(), to.display()))?
        {
            anyhow::bail!(
                "{} did not copy cleanly — nothing was deleted",
                from.display()
            );
        }
    }

    Ok(total)
}

/// Publish the verified directories individually so the selected folder and
/// its filesystem metadata stay in place.
fn publish_copy(dst: &Path, target: &Path, staging: &Path) -> Result<()> {
    ensure_destination_is_empty(target, Some(staging))?;
    let mut published = Vec::new();
    let result = (|| -> Result<()> {
        for name in MOVED {
            let from = staging.join(name);
            if !from.try_exists()? {
                continue;
            }
            let to = target.join(name);
            std::fs::rename(&from, &to).with_context(|| format!("publish {}", to.display()))?;
            published.push((from, to));
        }
        finish(dst)
    })();
    let Err(mut error) = result else {
        return Ok(());
    };
    for (from, to) in published.into_iter().rev() {
        if let Err(rollback) = std::fs::rename(&to, &from) {
            let message = format!(
                "{error}. Could not undo publishing {}: {rollback}",
                to.display()
            );
            error = error.context(message);
        }
    }
    Err(error)
}

fn cleanup_old_roots(src: &Path) -> Vec<String> {
    let mut failures = Vec::new();
    for name in MOVED {
        let old = src.join(name);
        match std::fs::remove_dir_all(&old) {
            Ok(()) => (),
            Err(error) if error.kind() == ErrorKind::NotFound => (),
            Err(error) => failures.push(format!("{}: {error}", old.display())),
        }
    }
    failures
}

fn file_sha256(path: &Path) -> Result<(u64, [u8; 32])> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut bytes = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        bytes += read as u64;
        hasher.update(&buffer[..read]);
    }
    Ok((bytes, hasher.finalize().into()))
}

fn files_match(source: &Path, copied: &Path) -> Result<bool> {
    Ok(file_sha256(source)? == file_sha256(copied)?)
}

/// Persist the new root and point the process at it.
fn finish(dst: &Path) -> Result<()> {
    let mut s = settings::load()?;
    s.data_root = Some(dst.display().to_string());
    settings::save(&s)?;
    store::set_data_root(Some(dst.to_path_buf()));
    Ok(())
}

/// A migration is a copy-and-switch operation. Reusing a directory that
/// already contains application data would merge two roots and can overwrite
/// files with the same name. Allow only an empty directory or filesystem
/// metadata that is ignored everywhere else by the store.
fn ensure_destination_is_empty(dir: &Path, staging: Option<&Path>) -> Result<()> {
    let entries = std::fs::read_dir(dir)
        .with_context(|| format!("read migration destination {}", dir.display()))?;
    for entry in entries {
        let entry =
            entry.with_context(|| format!("read migration destination {}", dir.display()))?;
        let path = entry.path();
        if staging == Some(path.as_path()) || crate::store::is_os_litter(&entry.file_name()) {
            continue;
        }
        anyhow::bail!("the migration destination is not empty: {}", path.display());
    }
    Ok(())
}

fn collect(src: &Path, dst: &Path, out: &mut Vec<(PathBuf, PathBuf)>) -> Result<()> {
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        // The drive's own litter is not ours to carry back and forth.
        if crate::store::is_os_litter(&entry.file_name()) {
            continue;
        }
        let from = entry.path();
        let to = dst.join(entry.file_name());
        match entry.file_type() {
            Ok(t) if t.is_dir() => collect(&from, &to, out)?,
            // Symlinks are followed by copy(); a profile dir has none anyway.
            Ok(_) => out.push((from, to)),
            Err(_) => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::file_sha256;

    /// I-4: an unfinished reset closes every door the lock closes.
    #[test]
    fn an_unfinished_reset_counts_as_the_lock() {
        let _serial = super::serial();
        super::set_reset_pending(true);
        let locked = super::in_progress();
        let moving = super::moving();
        super::set_reset_pending(false);
        assert!(locked);
        assert!(!moving);
        assert!(!super::in_progress());
    }

    #[test]
    fn migration_lock_is_exclusive_and_releases_after_snapshot_guard() {
        let _serial = super::serial();
        super::release();
        assert!(super::hold());
        assert!(super::in_progress());
        assert!(!super::hold());
        super::release();
        assert!(!super::in_progress());
        assert!(super::hold());
        super::release();
    }

    #[test]
    fn migration_hash_distinguishes_same_size_files() {
        let _serial = super::serial();
        let root =
            std::env::temp_dir().join(format!("shyshard-migrate-hash-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let first = root.join("first");
        let second = root.join("second");
        fs::write(&first, b"AAAA").unwrap();
        fs::write(&second, b"BBBB").unwrap();

        let first_hash = file_sha256(&first).unwrap();
        let second_hash = file_sha256(&second).unwrap();
        let matches = super::files_match(&first, &second).unwrap();

        let _ = fs::remove_dir_all(&root);
        assert_eq!(first_hash.0, second_hash.0);
        assert_ne!(first_hash.1, second_hash.1);
        assert!(!matches);
    }

    #[test]
    fn migration_destination_rejects_existing_application_data() {
        let _serial = super::serial();
        let root = std::env::temp_dir().join(format!(
            "shyshard-migrate-destination-{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&root).unwrap();
        let metadata_only = root.join("metadata-only");
        fs::create_dir_all(&metadata_only).unwrap();
        fs::write(metadata_only.join("desktop.ini"), b"metadata").unwrap();
        assert!(super::ensure_destination_is_empty(&metadata_only, None).is_ok());

        let populated = root.join("populated");
        fs::create_dir_all(&populated).unwrap();
        fs::write(populated.join("desktop.ini"), b"metadata").unwrap();
        let existing = populated.join("profiles");
        fs::create_dir_all(&existing).unwrap();
        fs::write(existing.join("profile.json"), b"{}").unwrap();
        let error = super::ensure_destination_is_empty(&populated, None).unwrap_err();
        assert!(error.to_string().contains("not empty"));
        assert!(error.to_string().contains("profiles"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migration_can_retry_the_same_destination_after_verification_fails() {
        let _serial = super::serial();
        let work = crate::store::test_root("migrate-retry");
        let source = work.path.join("source");
        let destination = work.path.join("destination");
        crate::store::set_data_root(Some(source.clone()));
        let profiles = source.join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        let profile = profiles.join("one.json");
        fs::write(&profile, b"{\"name\":\"before\"}").unwrap();
        fs::create_dir_all(&destination).unwrap();
        let metadata = destination.join("desktop.ini");
        fs::write(&metadata, b"metadata").unwrap();

        let updated = b"{\"name\":\"after\"}";
        let error = super::run_with(&destination, &|progress| {
            if progress.phase == "verify" {
                fs::write(&profile, updated).unwrap();
            }
        })
        .unwrap_err();
        assert!(error.to_string().contains("did not copy cleanly"));
        assert_eq!(crate::store::data_root().unwrap(), source);
        assert_eq!(fs::read(&profile).unwrap(), updated);
        super::ensure_destination_is_empty(&destination, None).unwrap();
        assert_eq!(fs::read(&metadata).unwrap(), b"metadata");
        assert!(!super::in_progress());

        let result = super::run_with(&destination, &|_| {}).unwrap();
        assert_eq!(result.files, 1);
        assert!(result.cleanup_errors.is_empty());
        assert_eq!(crate::store::data_root().unwrap(), destination);
        assert_eq!(
            fs::read(destination.join("profiles/one.json")).unwrap(),
            updated
        );
        assert_eq!(fs::read(metadata).unwrap(), b"metadata");
        assert!(!profiles.exists());
    }

    #[cfg(windows)]
    #[test]
    fn move_reports_old_copy_in_use_after_switching_to_new_root() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

        let _serial = super::serial();
        let work = crate::store::test_root("migrate-cleanup");
        let source = work.path.join("source");
        let destination = work.path.join("destination");
        crate::store::set_data_root(Some(source.clone()));
        let profiles = source.join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        let profile = profiles.join("one.json");
        fs::write(&profile, b"{}").unwrap();
        let open_profile = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&profile)
            .unwrap();

        let result = super::run_with(&destination, &|_| {}).unwrap();

        assert_eq!(result.files, 1);
        assert_eq!(result.cleanup_errors.len(), 1);
        assert!(result.cleanup_errors[0].starts_with(&profiles.display().to_string()));
        assert!(profile.is_file());
        assert_eq!(
            fs::read(destination.join("profiles/one.json")).unwrap(),
            b"{}"
        );
        assert_eq!(crate::store::data_root().unwrap(), destination);
        assert_eq!(
            crate::settings::load().unwrap().data_root.as_deref(),
            destination.to_str()
        );
        assert!(!super::in_progress());
        drop(open_profile);
    }
}
