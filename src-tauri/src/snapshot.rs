//! Consistent, inspectable snapshots of the launcher-owned data roots.
//!
//! A snapshot is a directory containing `manifest.json`, `config/` and
//! `data/`.  The manifest stores a SHA-256 for every copied file.  Chromium
//! caches are omitted because they are recreated on the next launch.
//! Copied settings can contain plaintext proxy passwords and the Local API
//! signing key. DPAPI credentials may need to be entered again on another
//! Windows account or computer. Machine-local sync state lives outside
//! this snapshot.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const FORMAT: u32 = 1;
const MANIFEST: &str = "manifest.json";
const PORTABLE_FOLDER: &str = "ShardX Portable";
const SKIP_DIRS: &[&str] = &[
    "Cache",
    "CacheStorage",
    "Code Cache",
    "GPUCache",
    "Crashpad",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotEntry {
    pub root: String,
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

/// Structured portability information for credentials protected by Windows
/// DPAPI. The snapshot can carry encrypted files. On another Windows
/// account or computer, the credentials in them may need to be re-entered.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CredentialRecovery {
    #[serde(default = "default_credential_recovery_status")]
    pub status: String,
    #[serde(default = "default_credential_recovery_reason")]
    pub reason: String,
    #[serde(default = "default_credential_recovery_action")]
    pub action: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotManifest {
    pub format: u32,
    pub product: String,
    pub created_at: u64,
    pub config_root: String,
    pub data_root: String,
    #[serde(default = "default_credential_scope")]
    pub credential_scope: String,
    #[serde(default = "default_portable_boundary")]
    pub portable_boundary: String,
    #[serde(default)]
    pub credential_recovery: CredentialRecovery,
    pub entries: Vec<SnapshotEntry>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotResult {
    pub path: String,
    pub files: usize,
    pub bytes: u64,
    pub manifest: SnapshotManifest,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotInspection {
    pub path: String,
    pub files: usize,
    pub verified: usize,
    pub missing: usize,
    pub changed: usize,
    pub bytes: u64,
    pub warnings: Vec<String>,
    pub credential_recovery: CredentialRecovery,
}

#[derive(Debug, Serialize)]
pub struct PortableExport {
    pub path: String,
    pub engine_included: bool,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

fn default_credential_scope() -> String {
    "same_windows_user_only".into()
}

fn default_portable_boundary() -> String {
    "directory_copy_with_reentry".into()
}

fn default_credential_recovery_status() -> String {
    "reentry_required_after_user_change".into()
}

fn default_credential_recovery_reason() -> String {
    "windows_dpapi".into()
}

fn default_credential_recovery_action() -> String {
    "reenter_credentials".into()
}

impl Default for CredentialRecovery {
    fn default() -> Self {
        Self {
            status: default_credential_recovery_status(),
            reason: default_credential_recovery_reason(),
            action: default_credential_recovery_action(),
        }
    }
}

fn digest(path: &Path) -> Result<(u64, String)> {
    let mut file = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    let mut bytes = 0u64;
    loop {
        let n = file
            .read(&mut buf)
            .with_context(|| format!("read {}", path.display()))?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        h.update(&buf[..n]);
    }
    Ok((bytes, format!("{:x}", h.finalize())))
}

fn skip_dir(name: &std::ffi::OsStr) -> bool {
    SKIP_DIRS.iter().any(|n| name == *n)
}

fn collect(root: &Path, label: &str, out: &mut Vec<SnapshotEntry>) -> Result<()> {
    if !root.exists() {
        return Ok(());
    }
    let mut stack = vec![PathBuf::from("")];
    while let Some(rel) = stack.pop() {
        let dir = root.join(&rel);
        for item in fs::read_dir(&dir).with_context(|| format!("read {}", dir.display()))? {
            let item = item?;
            let name = item.file_name();
            let kind = item.file_type()?;
            let child = if rel.as_os_str().is_empty() {
                PathBuf::from(&name)
            } else {
                rel.join(&name)
            };
            if kind.is_dir() {
                if !skip_dir(&name) {
                    stack.push(child);
                }
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let (bytes, sha256) = digest(&item.path())?;
            out.push(SnapshotEntry {
                root: label.to_string(),
                path: child.to_string_lossy().replace('\\', "/"),
                bytes,
                sha256,
            });
        }
    }
    out.sort_by(|a, b| a.root.cmp(&b.root).then_with(|| a.path.cmp(&b.path)));
    Ok(())
}

fn roots() -> Result<(PathBuf, PathBuf)> {
    Ok((crate::store::config_root()?, crate::store::data_root()?))
}

pub fn preview() -> Result<SnapshotManifest> {
    let (config, data) = roots()?;
    preview_roots(&config, &data)
}

fn preview_roots(config: &Path, data: &Path) -> Result<SnapshotManifest> {
    let mut entries = Vec::new();
    collect(config, "config", &mut entries)?;
    if fs::canonicalize(config)? != fs::canonicalize(data)? {
        collect(data, "data", &mut entries)?;
    }
    Ok(SnapshotManifest {
        format: FORMAT,
        product: "ShardX".into(),
        created_at: now(),
        config_root: config.display().to_string(),
        data_root: data.display().to_string(),
        credential_scope: default_credential_scope(),
        portable_boundary: default_portable_boundary(),
        credential_recovery: CredentialRecovery::default(),
        entries,
        warnings: vec![
            "浏览器缓存目录未纳入快照，启动后会自动重建。".into(),
            "快照可能含有以明文保存的代理密码和本地 API 签名密钥，请妥善保管。".into(),
            "供应商和代理链设置中的 DPAPI 凭据，在另一个 Windows 账户或电脑上可能需要重新录入。"
                .into(),
            "团队连接与未上传的同步队列保存在本机，未纳入快照。".into(),
        ],
    })
}

fn resolve_future_path(path: &Path) -> Result<PathBuf> {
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
        fs::canonicalize(&existing)?
    } else {
        existing
    };
    for part in tail.into_iter().rev() {
        resolved.push(part);
    }
    Ok(resolved)
}

fn path_inside(candidate: &Path, root: &Path) -> bool {
    if cfg!(windows) {
        let c = candidate.to_string_lossy().to_ascii_lowercase();
        let r = root.to_string_lossy().to_ascii_lowercase();
        let r_trimmed = r.trim_end_matches(['\\', '/']);
        let c_trimmed = c.trim_end_matches(['\\', '/']);
        if c_trimmed == r_trimmed {
            return true;
        }
        c_trimmed
            .strip_prefix(r_trimmed)
            .is_some_and(|rest| rest.starts_with('\\') || rest.starts_with('/'))
    } else {
        candidate == root || candidate.starts_with(root)
    }
}

fn forbidden_roots(roots: &(PathBuf, PathBuf)) -> Vec<PathBuf> {
    let mut forbidden = vec![roots.0.clone(), roots.1.clone()];
    if let Ok(local) = crate::store::local_root() {
        forbidden.push(local);
    }
    if let Ok(Some(portable)) = crate::portable::root() {
        forbidden.push(portable);
    }
    forbidden.extend(crate::portable::sibling_roots());
    forbidden
}

fn check_outside_roots(candidate: &Path, roots: &(PathBuf, PathBuf)) -> Result<()> {
    for root in forbidden_roots(roots) {
        if let Ok(root) = fs::canonicalize(&root) {
            if path_inside(candidate, &root) {
                bail!("snapshot destination cannot be inside a ShardX data root");
            }
        }
    }
    Ok(())
}

fn ensure_destination(destination: &Path, roots: &(PathBuf, PathBuf)) -> Result<()> {
    let planned = resolve_future_path(destination)?;
    check_outside_roots(&planned, roots)?;
    fs::create_dir_all(destination)?;
    let dest = fs::canonicalize(destination)?;
    check_outside_roots(&dest, roots)?;
    crate::portable::ensure_writable_directory(&dest)?;
    Ok(())
}

fn copy_file(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(src, dst).with_context(|| format!("copy {}", src.display()))?;
    Ok(())
}

fn copy_portable_launcher(launcher: &Path, folder: &Path) -> Result<()> {
    let copied = folder.join("ShardX.exe");
    copy_file(launcher, &copied)?;
    anyhow::ensure!(
        digest(&copied)? == digest(launcher)?,
        "the portable launcher copy failed verification"
    );
    Ok(())
}

fn safe_relative_path(path: &str) -> Result<PathBuf> {
    let candidate = Path::new(path);
    if path.is_empty()
        || path.contains('\\')
        || (cfg!(windows) && path.contains(':'))
        || candidate
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        bail!("snapshot entry path escapes its root");
    }
    Ok(candidate.to_path_buf())
}

fn copy_tree(root: &Path, label: &str, snapshot: &Path, entries: &[SnapshotEntry]) -> Result<()> {
    for entry in entries.iter().filter(|e| e.root == label) {
        let relative = safe_relative_path(&entry.path)?;
        copy_file(&root.join(&relative), &snapshot.join(label).join(&relative))?;
    }
    Ok(())
}

fn verify_tree(root: &Path, label: &str, snapshot: &Path, entries: &[SnapshotEntry]) -> Result<()> {
    for entry in entries.iter().filter(|e| e.root == label) {
        let relative = safe_relative_path(&entry.path)?;
        let source = root.join(&relative);
        let copied = snapshot.join(label).join(&relative);
        let source_digest =
            digest(&source).with_context(|| format!("verify source {}", source.display()))?;
        let copied_digest =
            digest(&copied).with_context(|| format!("verify snapshot {}", copied.display()))?;
        if source_digest != (entry.bytes, entry.sha256.clone()) {
            bail!("source changed while snapshot was being created");
        }
        if copied_digest != (entry.bytes, entry.sha256.clone()) {
            bail!("snapshot copy did not match its manifest");
        }
    }
    Ok(())
}

pub fn create(destination: &Path) -> Result<SnapshotResult> {
    let roots = roots()?;
    ensure_destination(destination, &roots)?;
    let manifest = preview_roots(&roots.0, &roots.1)?;
    let name = format!("ShardXSnapshot-{}", manifest.created_at);
    let final_dir = destination.join(&name);
    let temp_dir = destination.join(format!(".{name}.tmp"));
    if final_dir.exists() || temp_dir.exists() {
        bail!("snapshot destination already exists");
    }
    fs::create_dir_all(&temp_dir)?;
    let result = (|| -> Result<()> {
        copy_tree(&roots.0, "config", &temp_dir, &manifest.entries)?;
        copy_tree(&roots.1, "data", &temp_dir, &manifest.entries)?;
        verify_tree(&roots.0, "config", &temp_dir, &manifest.entries)?;
        verify_tree(&roots.1, "data", &temp_dir, &manifest.entries)?;
        let text = serde_json::to_vec_pretty(&manifest)?;
        let mut file = fs::File::create(temp_dir.join(MANIFEST))?;
        file.write_all(&text)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_dir, &final_dir)
            .with_context(|| format!("finish snapshot {}", final_dir.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&temp_dir);
    }
    result?;
    Ok(SnapshotResult {
        path: final_dir.display().to_string(),
        files: manifest.entries.len(),
        bytes: manifest.entries.iter().map(|e| e.bytes).sum(),
        manifest,
    })
}

fn read_manifest(path: &Path) -> Result<(PathBuf, SnapshotManifest)> {
    let manifest_path = if path.is_dir() {
        path.join(MANIFEST)
    } else {
        path.to_path_buf()
    };
    let root = manifest_path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("snapshot has no parent"))?;
    let manifest: SnapshotManifest =
        serde_json::from_slice(&fs::read(&manifest_path).context("read snapshot manifest")?)?;
    if manifest.format > FORMAT {
        bail!("snapshot was created by a newer ShardX");
    }
    anyhow::ensure!(
        manifest.product == "ShardX" || manifest.product == "ShyShard",
        "snapshot belongs to another product"
    );
    let mut seen = HashSet::with_capacity(manifest.entries.len());
    for entry in &manifest.entries {
        anyhow::ensure!(
            seen.insert((entry.root.as_str(), entry.path.as_str())),
            "snapshot manifest contains a duplicate entry: {}/{}",
            entry.root,
            entry.path
        );
    }
    Ok((root.to_path_buf(), manifest))
}

fn resolve_snapshot_entry(
    canonical_root: &Path,
    sub_root: &str,
    relative: &Path,
) -> Result<Option<PathBuf>> {
    let mut cursor = canonical_root.join(sub_root);
    match fs::symlink_metadata(&cursor) {
        Ok(meta) if meta.file_type().is_symlink() => {
            bail!("snapshot entry path escapes its root");
        }
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    }
    for component in relative.components() {
        cursor.push(component);
        match fs::symlink_metadata(&cursor) {
            Ok(meta) if meta.file_type().is_symlink() => {
                bail!("snapshot entry path escapes its root");
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        }
    }
    let canon = fs::canonicalize(&cursor)?;
    anyhow::ensure!(
        canon.starts_with(canonical_root),
        "snapshot entry path escapes its root"
    );
    if !canon.is_file() {
        return Ok(None);
    }
    Ok(Some(canon))
}

pub fn inspect(path: &Path) -> Result<SnapshotInspection> {
    let (root, manifest) = read_manifest(path)?;
    let canonical_root = fs::canonicalize(&root).context("canonicalize snapshot root")?;
    let mut verified = 0;
    let mut missing = 0;
    let mut changed = 0;
    for entry in &manifest.entries {
        if entry.root != "config" && entry.root != "data" {
            bail!("snapshot entry has an unknown root");
        }
        let relative = safe_relative_path(&entry.path)?;
        let Some(file) = resolve_snapshot_entry(&canonical_root, &entry.root, &relative)? else {
            missing += 1;
            continue;
        };
        match digest(&file) {
            Ok((bytes, sha)) if bytes == entry.bytes && sha == entry.sha256 => verified += 1,
            Ok(_) => changed += 1,
            Err(_) => changed += 1,
        }
    }
    Ok(SnapshotInspection {
        path: root.display().to_string(),
        files: manifest.entries.len(),
        verified,
        missing,
        changed,
        bytes: manifest.entries.iter().map(|e| e.bytes).sum(),
        warnings: manifest.warnings,
        credential_recovery: manifest.credential_recovery,
    })
}

/// Restore both snapshot roots for Portable Mode. With a launcher, stage a
/// complete runnable folder. Otherwise restore only the data root.
pub fn restore_portable(
    path: &Path,
    destination: &Path,
    launcher: Option<&Path>,
) -> Result<PathBuf> {
    let (source, manifest) = read_manifest(path)?;
    let source = source.canonicalize()?;
    let parent = destination.canonicalize()?;
    anyhow::ensure!(parent.is_dir(), "choose a destination folder");
    crate::portable::ensure_writable_directory(&parent)?;
    let (config, data) = roots()?;
    let mut forbidden = forbidden_roots(&(config, data));
    forbidden.push(source.clone());
    for root in forbidden {
        if let Ok(canon) = root.canonicalize() {
            anyhow::ensure!(
                !path_inside(&parent, &canon),
                "choose a folder outside the snapshot and current ShardX data"
            );
        }
    }

    let folder = if launcher.is_some() {
        PORTABLE_FOLDER
    } else {
        crate::portable::ROOT_NAME
    };
    let restored = parent.join(folder);
    match restored.symlink_metadata() {
        Ok(_) => bail!("{folder} already exists in the selected folder"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let staging = parent.join(format!(".ShardXRestore-{}.tmp", uuid::Uuid::new_v4()));
    fs::create_dir(&staging)?;
    let result = (|| -> Result<()> {
        let portable_root = if launcher.is_some() {
            staging.join(crate::portable::ROOT_NAME)
        } else {
            staging.clone()
        };
        copy_portable_store(
            &source.join("config"),
            &source.join("data"),
            &manifest.entries,
            &portable_root.join(crate::portable::STORE_DIR),
        )?;
        if let Some(launcher) = launcher {
            copy_portable_launcher(launcher, &staging)?;
        }
        fs::rename(&staging, &restored).context("finish restoring the portable folder")?;
        Ok(())
    })();
    if result.is_err() && staging.canonicalize().ok().as_ref() == Some(&staging) {
        let _ = fs::remove_dir_all(&staging);
    }
    result?;
    Ok(destination.join(folder))
}

/// Export the running launcher and local data as one movable Windows folder.
/// On Windows the installed engine is already under the config root's runtime
/// directory, which is also where Portable Mode looks within the copied store.
pub fn export_portable(destination: &Path, launcher: &Path) -> Result<PortableExport> {
    let parent = destination.canonicalize()?;
    anyhow::ensure!(parent.is_dir(), "choose a destination folder");
    crate::portable::ensure_writable_directory(&parent)?;
    let (config, data) = roots()?;
    let config = config.canonicalize()?;
    let data = data.canonicalize()?;
    for root in forbidden_roots(&(config.clone(), data.clone())) {
        if let Ok(canon) = root.canonicalize() {
            anyhow::ensure!(
                !path_inside(&parent, &canon),
                "choose a folder outside the current ShardX data"
            );
        }
    }

    let exported = parent.join(PORTABLE_FOLDER);
    match exported.symlink_metadata() {
        Ok(_) => bail!("ShardX Portable already exists in the selected folder"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let manifest = preview_roots(&config, &data)?;
    // Use the same engine layout as launch.rs rather than a user-configured
    // absolute path that may point outside the exported folder.
    let engine = crate::runtime::binary_path()?;
    let runtime = crate::runtime::runtime_dir()?;
    let engine_relative = engine.strip_prefix(&runtime)?;
    let staging = parent.join(format!(".ShardXPortable-{}.tmp", uuid::Uuid::new_v4()));
    fs::create_dir(&staging)?;
    let result = (|| -> Result<PortableExport> {
        let output = staging
            .join(crate::portable::ROOT_NAME)
            .join(crate::portable::STORE_DIR);
        copy_portable_store(&config, &data, &manifest.entries, &output)?;
        let engine_included = output.join("runtime").join(engine_relative).is_file();
        copy_portable_launcher(launcher, &staging)?;
        fs::rename(&staging, &exported).context("finish exporting ShardX Portable")?;
        Ok(PortableExport {
            path: destination.join(PORTABLE_FOLDER).display().to_string(),
            engine_included,
        })
    })();
    if result.is_err() && staging.canonicalize().ok().as_ref() == Some(&staging) {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn copy_portable_store(
    config: &Path,
    data: &Path,
    entries: &[SnapshotEntry],
    output: &Path,
) -> Result<()> {
    fs::create_dir_all(output)?;
    for entry in entries {
        let source_root = match entry.root.as_str() {
            "config" => config,
            "data" => data,
            _ => bail!("snapshot entry has an unknown root"),
        };
        let relative = safe_relative_path(&entry.path)?;
        let file = source_root.join(&relative).canonicalize()?;
        anyhow::ensure!(
            file.starts_with(source_root) && file.is_file(),
            "snapshot entry path escapes its root"
        );
        let target = output.join(relative);
        let parent = target.parent().context("snapshot entry has no parent")?;
        fs::create_dir_all(parent)?;
        let expected = (entry.bytes, entry.sha256.clone());
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(mut copy) => {
                std::io::copy(&mut fs::File::open(&file)?, &mut copy)?;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                // Old split roots can both contain a copy of a file.
                anyhow::ensure!(
                    digest(&target)? == expected && digest(&file)? == expected,
                    "snapshot roots contain conflicting files: {}",
                    entry.path
                );
                continue;
            }
            Err(err) => return Err(err).with_context(|| format!("restore {}", entry.path)),
        }
        anyhow::ensure!(
            digest(&target)? == expected,
            "snapshot entry did not match its manifest: {}",
            entry.path
        );
    }
    Ok(())
}

/// Read profile payloads for explicit import. The caller decides whether to
/// continue, while `profile_import` creates fresh IDs and never overwrites an
/// existing profile.
pub fn profile_payloads(path: &Path) -> Result<Vec<Value>> {
    let inspection = inspect(path)?;
    if inspection.missing != 0 || inspection.changed != 0 {
        bail!("snapshot integrity check failed before profile import");
    }
    let (root, manifest) = read_manifest(path)?;
    let canonical_root = fs::canonicalize(&root).context("canonicalize snapshot root")?;
    let mut payloads = Vec::new();
    for entry in manifest
        .entries
        .iter()
        .filter(|entry| entry.root == "config" || entry.root == "data")
    {
        let relative = safe_relative_path(&entry.path)?;
        if relative.parent() != Some(Path::new("profiles"))
            || relative.extension() != Some(std::ffi::OsStr::new("json"))
        {
            continue;
        }
        let profile_path = resolve_snapshot_entry(&canonical_root, &entry.root, &relative)?
            .ok_or_else(|| anyhow::anyhow!("snapshot profile is missing: {}", entry.path))?;
        let payload: Value = serde_json::from_slice(
            &fs::read(&profile_path)
                .with_context(|| format!("read snapshot profile {}", profile_path.display()))?,
        )
        .with_context(|| format!("parse snapshot profile {}", profile_path.display()))?;
        if !payload.is_object() {
            bail!("snapshot profile is not a JSON object");
        }
        payloads.push(payload);
    }
    Ok(payloads)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn export_portable_copies_launcher_engine_and_profile_without_overwriting() {
        let work = crate::store::test_root("portable-export");
        let config = crate::store::config_root().unwrap();
        let data = work.path.join("data");
        crate::store::set_data_root(Some(data.clone()));
        let launcher = work.path.join("Launcher.exe");
        let engine = crate::runtime::binary_path().unwrap();
        let profile = data.join("profiles/original.json");
        let storage = data.join("user-data/original/Default/Preferences");
        for (file, contents) in [
            (&launcher, "launcher"),
            (&engine, "engine"),
            (&config.join("settings.json"), "{}"),
            (&profile, "profile"),
            (&storage, "browser storage"),
        ] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, contents).unwrap();
        }

        let destination = work.path.join("exports");
        fs::create_dir(&destination).unwrap();
        let exported = export_portable(&destination, &launcher).unwrap();
        let folder = destination.join("ShardX Portable");
        assert_eq!(Path::new(&exported.path), folder);
        assert!(exported.engine_included);
        let store = folder
            .join(crate::portable::ROOT_NAME)
            .join(crate::portable::STORE_DIR);
        for (file, contents) in [
            (folder.join("ShardX.exe"), "launcher"),
            (store.join(engine.strip_prefix(&config).unwrap()), "engine"),
            (store.join("settings.json"), "{}"),
            (store.join("profiles/original.json"), "profile"),
            (
                store.join("user-data/original/Default/Preferences"),
                "browser storage",
            ),
        ] {
            assert_eq!(fs::read_to_string(file).unwrap(), contents);
        }

        fs::write(folder.join("ShardX.exe"), "existing copy").unwrap();
        assert!(export_portable(&destination, &launcher).is_err());
        assert_eq!(
            fs::read_to_string(folder.join("ShardX.exe")).unwrap(),
            "existing copy"
        );
        assert_eq!(fs::read_to_string(&launcher).unwrap(), "launcher");
        assert_eq!(fs::read_to_string(&profile).unwrap(), "profile");
        assert_eq!(fs::read_dir(destination).unwrap().count(), 1);
    }

    #[test]
    fn restore_portable_keeps_both_roots_and_publishes_only_verified_data() {
        let work = crate::store::test_root("snapshot-restore");
        let config = crate::store::config_root().unwrap();
        let data = work.path.join("data");
        crate::store::set_data_root(Some(data.clone()));
        fs::write(config.join("settings.json"), b"{}").unwrap();
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("settings.json"), b"{}").unwrap();
        let profile = data.join("profiles/original.json");
        let storage = data.join("user-data/original/Default/Preferences");
        for file in [&profile, &storage] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, b"original").unwrap();
        }

        let snapshot = create(&work.path.join("backups")).unwrap();
        let source = Path::new(&snapshot.path);
        let destination = work.path.join("restored");
        fs::create_dir(&destination).unwrap();
        let restored = restore_portable(source, &destination, None).unwrap();
        assert_eq!(restored.file_name().unwrap(), "ShardXData");
        let root = restored.join("shardx-launcher");
        assert_eq!(fs::read(root.join("settings.json")).unwrap(), b"{}");
        assert_eq!(
            fs::read(root.join("profiles/original.json")).unwrap(),
            b"original"
        );
        assert_eq!(
            fs::read(root.join("user-data/original/Default/Preferences")).unwrap(),
            b"original"
        );
        assert!(restore_portable(source, &destination, None).is_err());

        let launcher = work.path.join("Launcher.exe");
        fs::write(&launcher, b"launcher").unwrap();
        let runnable = restore_portable(source, &destination, Some(&launcher)).unwrap();
        assert_eq!(runnable.file_name().unwrap(), PORTABLE_FOLDER);
        assert_eq!(
            fs::read(runnable.join("ShardX.exe")).unwrap(),
            b"launcher"
        );
        assert_eq!(
            fs::read(runnable.join("ShardXData/shardx-launcher/profiles/original.json")).unwrap(),
            b"original"
        );

        fs::write(source.join("data/profiles/original.json"), b"modified").unwrap();
        let invalid = work.path.join("invalid");
        fs::create_dir(&invalid).unwrap();
        assert!(restore_portable(source, &invalid, Some(&launcher)).is_err());
        assert_eq!(fs::read_dir(&invalid).unwrap().count(), 0);
        assert_eq!(fs::read(profile).unwrap(), b"original");

        fs::write(source.join("data/profiles/original.json"), b"original").unwrap();
        let conflict = source.join("data/settings.json");
        fs::write(&conflict, b"{\"language\":\"zh\"}").unwrap();
        let (_, mut manifest) = read_manifest(source).unwrap();
        let entry = manifest
            .entries
            .iter_mut()
            .find(|e| e.root == "data" && e.path == "settings.json")
            .unwrap();
        (entry.bytes, entry.sha256) = digest(&conflict).unwrap();
        fs::write(
            source.join(MANIFEST),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let err = restore_portable(source, &invalid, None).unwrap_err();
        assert!(err.to_string().contains("conflicting files"));
        assert_eq!(fs::read_dir(invalid).unwrap().count(), 0);
    }

    fn test_root(name: &str) -> PathBuf {
        let candidate = std::env::temp_dir().join(format!("shardx-{name}-{}", now()));
        if fs::create_dir_all(&candidate).is_ok() {
            return candidate;
        }
        let local = std::env::current_dir()
            .unwrap()
            .join(".test-roots")
            .join(format!("shardx-{name}-{}", now()));
        fs::create_dir_all(&local).unwrap();
        local
    }

    #[test]
    fn manifest_entries_are_stable_and_hashes_verify() {
        let base = test_root("snapshot");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(src.join("Cache")).unwrap();
        fs::write(src.join("keep.txt"), b"hello").unwrap();
        fs::write(src.join("Cache").join("drop.bin"), b"cache").unwrap();
        let mut entries = Vec::new();
        collect(&src, "config", &mut entries).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "keep.txt");
        assert_eq!(entries[0].bytes, 5);
        fs::create_dir_all(out.join("config")).unwrap();
        copy_tree(&src, "config", &out, &entries).unwrap();
        let (bytes, sha) = digest(&out.join("config/keep.txt")).unwrap();
        assert_eq!((bytes, sha), (entries[0].bytes, entries[0].sha256.clone()));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn inspect_reports_missing_and_changed_files() {
        let base = test_root("inspect");
        let snapshot = base.join("snapshot");
        fs::create_dir_all(snapshot.join("config")).unwrap();
        fs::write(snapshot.join("config/changed.txt"), b"new").unwrap();
        let (bytes, sha) = digest(&snapshot.join("config/changed.txt")).unwrap();
        let manifest = SnapshotManifest {
            format: FORMAT,
            product: "ShardX".into(),
            created_at: now(),
            config_root: "config".into(),
            data_root: "data".into(),
            credential_scope: default_credential_scope(),
            portable_boundary: default_portable_boundary(),
            credential_recovery: CredentialRecovery::default(),
            entries: vec![
                SnapshotEntry {
                    root: "config".into(),
                    path: "changed.txt".into(),
                    bytes,
                    sha256: sha,
                },
                SnapshotEntry {
                    root: "config".into(),
                    path: "missing.txt".into(),
                    bytes: 1,
                    sha256: "00".repeat(32),
                },
            ],
            warnings: Vec::new(),
        };
        fs::write(
            snapshot.join(MANIFEST),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        fs::write(snapshot.join("config/changed.txt"), b"old").unwrap();

        let inspection = inspect(&snapshot).unwrap();
        assert_eq!(inspection.verified, 0);
        assert_eq!(inspection.missing, 1);
        assert_eq!(inspection.changed, 1);
        assert_eq!(
            inspection.credential_recovery.status,
            "reentry_required_after_user_change"
        );
        assert_eq!(inspection.credential_recovery.reason, "windows_dpapi");
        assert_eq!(inspection.credential_recovery.action, "reenter_credentials");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn old_manifest_without_portable_boundary_fields_remains_readable() {
        let base = test_root("legacy-manifest");
        let snapshot = base.join("snapshot");
        fs::create_dir_all(&snapshot).unwrap();
        let legacy = serde_json::json!({
            "format": FORMAT,
            "product": "ShyShard",
            "created_at": now(),
            "config_root": "config",
            "data_root": "data",
            "entries": [],
            "warnings": []
        });
        fs::write(
            snapshot.join(MANIFEST),
            serde_json::to_vec_pretty(&legacy).unwrap(),
        )
        .unwrap();
        let (_, manifest) = read_manifest(&snapshot).unwrap();
        assert_eq!(manifest.credential_scope, "same_windows_user_only");
        assert_eq!(manifest.portable_boundary, "directory_copy_with_reentry");
        assert_eq!(manifest.credential_recovery, CredentialRecovery::default());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn cache_directories_are_excluded_from_manifest() {
        let base = test_root("cache");
        let src = base.join("src");
        fs::create_dir_all(src.join("CacheStorage")).unwrap();
        fs::create_dir_all(src.join("nested/Code Cache")).unwrap();
        fs::write(src.join("keep.txt"), b"keep").unwrap();
        fs::write(src.join("CacheStorage/drop.bin"), b"drop").unwrap();
        fs::write(src.join("nested/Code Cache/drop.bin"), b"drop").unwrap();
        let mut entries = Vec::new();
        collect(&src, "config", &mut entries).unwrap();
        assert_eq!(
            entries.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(),
            vec!["keep.txt"]
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn inspect_rejects_manifest_paths_that_escape_root() {
        let base = test_root("unsafe-path");
        let snapshot = base.join("snapshot");
        fs::create_dir_all(&snapshot).unwrap();
        let manifest = SnapshotManifest {
            format: FORMAT,
            product: "ShardX".into(),
            created_at: now(),
            config_root: "config".into(),
            data_root: "data".into(),
            credential_scope: default_credential_scope(),
            portable_boundary: default_portable_boundary(),
            credential_recovery: CredentialRecovery::default(),
            entries: vec![SnapshotEntry {
                root: "config".into(),
                path: "../outside.txt".into(),
                bytes: 1,
                sha256: "00".repeat(32),
            }],
            warnings: Vec::new(),
        };
        fs::write(
            snapshot.join(MANIFEST),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        let error = inspect(&snapshot).unwrap_err().to_string();
        assert!(error.contains("escapes its root"));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn inspect_rejects_a_manifest_for_another_product() {
        let base = test_root("foreign-product");
        let snapshot = base.join("snapshot");
        fs::create_dir_all(&snapshot).unwrap();
        let manifest = SnapshotManifest {
            format: FORMAT,
            product: "OtherProduct".into(),
            created_at: now(),
            config_root: "config".into(),
            data_root: "data".into(),
            credential_scope: default_credential_scope(),
            portable_boundary: default_portable_boundary(),
            credential_recovery: CredentialRecovery::default(),
            entries: Vec::new(),
            warnings: Vec::new(),
        };
        fs::write(
            snapshot.join(MANIFEST),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let error = inspect(&snapshot).unwrap_err().to_string();
        assert!(error.contains("another product"));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn inspect_rejects_duplicate_manifest_entries() {
        let base = test_root("duplicate-entry");
        let snapshot = base.join("snapshot");
        let file = snapshot.join("config/settings.json");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, b"{}").unwrap();
        let (bytes, sha256) = digest(&file).unwrap();
        let entry = SnapshotEntry {
            root: "config".into(),
            path: "settings.json".into(),
            bytes,
            sha256,
        };
        let manifest = SnapshotManifest {
            format: FORMAT,
            product: "ShardX".into(),
            created_at: now(),
            config_root: "config".into(),
            data_root: "data".into(),
            credential_scope: default_credential_scope(),
            portable_boundary: default_portable_boundary(),
            credential_recovery: CredentialRecovery::default(),
            entries: vec![entry.clone(), entry],
            warnings: Vec::new(),
        };
        fs::write(
            snapshot.join(MANIFEST),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let error = inspect(&snapshot).unwrap_err().to_string();
        assert!(error.contains("duplicate entry"));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn profile_payloads_reads_only_profile_json_entries() {
        let base = test_root("profile-payloads");
        let snapshot = base.join("snapshot");
        fs::create_dir_all(snapshot.join("data/profiles")).unwrap();
        fs::create_dir_all(snapshot.join("data/other")).unwrap();
        fs::write(
            snapshot.join("data/profiles/one.json"),
            br#"{"_meta":{"id":"old"},"name":"One"}"#,
        )
        .unwrap();
        fs::write(
            snapshot.join("data/other/not-profile.json"),
            br#"{"name":"Other"}"#,
        )
        .unwrap();
        let (bytes, sha) = digest(&snapshot.join("data/profiles/one.json")).unwrap();
        let (other_bytes, other_sha) =
            digest(&snapshot.join("data/other/not-profile.json")).unwrap();
        let manifest = SnapshotManifest {
            format: FORMAT,
            product: "ShardX".into(),
            created_at: now(),
            config_root: "config".into(),
            data_root: "data".into(),
            credential_scope: default_credential_scope(),
            portable_boundary: default_portable_boundary(),
            credential_recovery: CredentialRecovery::default(),
            entries: vec![
                SnapshotEntry {
                    root: "data".into(),
                    path: "profiles/one.json".into(),
                    bytes,
                    sha256: sha,
                },
                SnapshotEntry {
                    root: "data".into(),
                    path: "other/not-profile.json".into(),
                    bytes: other_bytes,
                    sha256: other_sha,
                },
            ],
            warnings: Vec::new(),
        };
        fs::write(
            snapshot.join(MANIFEST),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let payloads = profile_payloads(&snapshot).unwrap();
        assert_eq!(payloads.len(), 1);
        assert_eq!(payloads[0]["name"], "One");
        let payloads = profile_payloads(&snapshot.join(MANIFEST)).unwrap();
        assert_eq!(payloads.len(), 1);
        assert_eq!(payloads[0]["name"], "One");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn destination_inside_data_root_is_rejected() {
        let _store = crate::store::test_root("destination-boundary-store");
        let base = test_root("destination-boundary");
        let config_root = base.join("config");
        let data_root = base.join("data");
        let destination = data_root.join("snapshots");
        fs::create_dir_all(&config_root).unwrap();
        fs::create_dir_all(&data_root).unwrap();

        let error = ensure_destination(&destination, &(config_root.clone(), data_root.clone()))
            .unwrap_err()
            .to_string();

        assert!(error.contains("inside a ShardX data root"));
        assert!(!destination.exists());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn legacy_shyshard_snapshot_restores_as_shardx_portable() {
        let _store = crate::store::test_root("legacy-shyshard-restore-store");
        let base = test_root("legacy-shyshard-restore");
        let snapshot = base.join("snapshot");
        let profile = snapshot.join("data/profiles/legacy.json");
        fs::create_dir_all(profile.parent().unwrap()).unwrap();
        fs::write(&profile, br#"{"name":"Legacy"}"#).unwrap();
        let (bytes, sha256) = digest(&profile).unwrap();
        let manifest = SnapshotManifest {
            format: FORMAT,
            product: "ShyShard".into(),
            created_at: now(),
            config_root: "config".into(),
            data_root: "data".into(),
            credential_scope: default_credential_scope(),
            portable_boundary: default_portable_boundary(),
            credential_recovery: CredentialRecovery::default(),
            entries: vec![SnapshotEntry {
                root: "data".into(),
                path: "profiles/legacy.json".into(),
                bytes,
                sha256,
            }],
            warnings: Vec::new(),
        };
        fs::write(
            snapshot.join(MANIFEST),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();

        let destination = base.join("restored");
        fs::create_dir(&destination).unwrap();
        let launcher = base.join("Launcher.exe");
        fs::write(&launcher, b"launcher").unwrap();
        let runnable = restore_portable(&snapshot, &destination, Some(&launcher)).unwrap();
        assert_eq!(runnable.file_name().unwrap(), PORTABLE_FOLDER);
        assert_eq!(
            fs::read(runnable.join("ShardXData/shardx-launcher/profiles/legacy.json")).unwrap(),
            br#"{"name":"Legacy"}"#
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn profile_import_rejects_manifest_changed_after_creation() {
        let base = test_root("profile-integrity");
        let snapshot = base.join("snapshot");
        let profile = snapshot.join("data/profiles/one.json");
        fs::create_dir_all(profile.parent().unwrap()).unwrap();
        fs::write(&profile, br#"{"name":"Original"}"#).unwrap();
        let (bytes, sha256) = digest(&profile).unwrap();
        let manifest = SnapshotManifest {
            format: FORMAT,
            product: "ShardX".into(),
            created_at: now(),
            config_root: "config".into(),
            data_root: "data".into(),
            credential_scope: default_credential_scope(),
            portable_boundary: default_portable_boundary(),
            credential_recovery: CredentialRecovery::default(),
            entries: vec![SnapshotEntry {
                root: "data".into(),
                path: "profiles/one.json".into(),
                bytes,
                sha256,
            }],
            warnings: Vec::new(),
        };
        fs::write(
            snapshot.join(MANIFEST),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        let mut tampered = manifest;
        tampered.entries[0].sha256 = "00".repeat(32);
        fs::write(
            snapshot.join(MANIFEST),
            serde_json::to_vec_pretty(&tampered).unwrap(),
        )
        .unwrap();

        let error = profile_payloads(&snapshot).unwrap_err().to_string();
        assert!(error.contains("integrity check failed"));
        let _ = fs::remove_dir_all(base);
    }
}
