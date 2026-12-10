//! Deleted profiles, kept seven days. Only the files carrying the account are
//! archived — the rest of a Chromium profile is cache, rebuilt on next launch.

use super::profile;
use crate::store;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub const RETENTION_DAYS: u64 = 7;
const RETENTION_SECS: u64 = RETENTION_DAYS * 24 * 60 * 60;

/// Files and directories under the profile's user-data dir worth keeping: the
/// session, the logins and the site storage. Everything else is cache.
/// Where a protected profile's sealed data sits in the archive.
const SEALED_DATA: &str = "sealed.data";

const KEEP: &[&str] = &[
    "Local State",
    "Default/Cookies",
    "Default/Login Data",
    "Default/Login Data For Account",
    "Default/Web Data",
    "Default/Preferences",
    "Default/Secure Preferences",
    "Default/History",
    "Default/Bookmarks",
    "Default/Favicons",
    "Default/Local Storage",
    "Default/IndexedDB",
    "Default/Local Extension Settings",
    "Default/Extension State",
    // The rest of an extension's state, as pack.rs keeps it: a restored profile
    // does not reinstall its extensions, so nothing would rebuild these.
    "Default/Sync Extension Settings",
    "Default/Extension Rules",
    "Default/Extension Scripts",
    "Default/DNR Extension Rules",
    // Files of the profile's own Web Store extensions: their records come back in Secure Preferences.
    "Default/Extensions",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashEntry {
    pub id: String,
    pub name: String,
    pub folder: String,
    /// Unix seconds.
    pub deleted_at: u64,
    /// Unix seconds; `purge_expired` removes anything past it.
    pub expires_at: u64,
    pub size_bytes: u64,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn paths_for(id: &str) -> Result<(PathBuf, PathBuf)> {
    if id.is_empty() || id.contains(['/', '\\']) {
        anyhow::bail!("invalid profile id");
    }
    let dir = store::trash_dir()?;
    Ok((
        dir.join(format!("{id}.zip")),
        dir.join(format!("{id}.json")),
    ))
}

/// Archive the profile, then delete the original. The archive holds the
/// profile JSON verbatim plus the kept user-data files under `user-data/`.
pub(in crate::space) fn move_to_trash(id: &str) -> Result<TrashEntry> {
    let stored = profile::load_raw(id)?;
    let (zip_path, meta_path) = paths_for(id)?;
    let zip_tmp = temporary_path(&zip_path);
    let meta_tmp = temporary_path(&meta_path);
    let mut zip_published = false;
    let mut meta_published = false;

    let result = (|| -> Result<TrashEntry> {
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&zip_tmp)
            .with_context(|| format!("create {}", zip_tmp.display()))?;
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        zip.start_file("profile.json", opts)?;
        zip.write_all(serde_json::to_string_pretty(&stored)?.as_bytes())?;

        // A protected profile's data is its sealed archive; it goes in as it is, still sealed.
        let sealed = super::protect::data_path(id)?;
        if sealed.is_file() {
            add_file(&mut zip, &sealed, SEALED_DATA, opts)?;
        }
        let udd = store::user_data_root()?.join(id);
        if udd.exists() {
            for rel in KEEP {
                let src = udd.join(rel);
                if src.is_dir() {
                    add_dir(&mut zip, &src, &format!("user-data/{rel}"), opts)?;
                } else if src.is_file() {
                    add_file(&mut zip, &src, &format!("user-data/{rel}"), opts)?;
                }
            }
        }
        zip.finish()?;
        ensure_publish_target_absent(&zip_path)?;
        fs::rename(&zip_tmp, &zip_path)
            .with_context(|| format!("publish {}", zip_path.display()))?;
        zip_published = true;

        let name = stored
            .config
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("(unnamed)")
            .to_string();
        let deleted_at = now();
        let entry = TrashEntry {
            id: id.to_string(),
            name,
            folder: stored.meta.folder.clone(),
            deleted_at,
            expires_at: deleted_at + RETENTION_SECS,
            size_bytes: fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0),
        };
        let meta_file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&meta_tmp)
            .with_context(|| format!("create {}", meta_tmp.display()))?;
        serde_json::to_writer_pretty(meta_file, &entry)?;
        ensure_publish_target_absent(&meta_path)?;
        fs::rename(&meta_tmp, &meta_path)
            .with_context(|| format!("publish {}", meta_path.display()))?;
        meta_published = true;

        profile::delete(id)?;
        Ok(entry)
    })();

    let result = match result {
        Ok(entry) => Ok(entry),
        Err(mut error) => {
            if meta_published {
                if let Err(rollback) = fs::remove_file(&meta_path) {
                    error = error.context(format!(
                        "could not roll back published trash metadata {}: {rollback}",
                        meta_path.display()
                    ));
                }
            }
            if zip_published {
                if let Err(rollback) = fs::remove_file(&zip_path) {
                    error = error.context(format!(
                        "could not roll back published trash archive {}: {rollback}",
                        zip_path.display()
                    ));
                }
            }
            Err(error)
        }
    };
    let _ = fs::remove_file(&zip_tmp);
    let _ = fs::remove_file(&meta_tmp);
    result
}

fn ensure_publish_target_absent(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => anyhow::bail!("trash entry already exists: {}", path.display()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("check {}", path.display())),
    }
}

fn temporary_path(final_path: &Path) -> PathBuf {
    let name = final_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("trash");
    final_path.with_file_name(format!(".{name}.tmp-{}", Uuid::new_v4()))
}

fn add_file<W: Write + std::io::Seek>(
    zip: &mut zip::ZipWriter<W>,
    src: &Path,
    name: &str,
    opts: zip::write::SimpleFileOptions,
) -> Result<()> {
    // The caller deletes the original only after the archive completes. A
    // missing or unreadable kept file must therefore abort the archive so the
    // source profile remains recoverable.
    let bytes = fs::read(src).with_context(|| format!("read {}", src.display()))?;
    zip.start_file(name, opts)?;
    zip.write_all(&bytes)?;
    Ok(())
}

fn add_dir<W: Write + std::io::Seek>(
    zip: &mut zip::ZipWriter<W>,
    src: &Path,
    prefix: &str,
    opts: zip::write::SimpleFileOptions,
) -> Result<()> {
    let rd = fs::read_dir(src).with_context(|| format!("read directory {}", src.display()))?;
    for entry in rd {
        let entry = entry.with_context(|| format!("read directory entry {}", src.display()))?;
        if store::is_os_litter(&entry.file_name()) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let child = format!("{prefix}/{name}");
        match entry.file_type() {
            Ok(t) if t.is_dir() => add_dir(zip, &entry.path(), &child, opts)?,
            Ok(_) => add_file(zip, &entry.path(), &child, opts)?,
            Err(e) => {
                return Err(e).with_context(|| format!("read file type {}", entry.path().display()))
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{add_dir, add_file, move_to_trash};
    use crate::space::local::profile;
    use crate::store;
    use std::fs;
    use std::io::Cursor;

    #[test]
    fn unreadable_archive_file_is_an_error() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        let missing = std::env::temp_dir().join(format!(
            "shyshard-missing-trash-file-{}",
            uuid::Uuid::new_v4()
        ));

        let result = add_file(&mut zip, &missing, "user-data/Preferences", opts);

        assert!(result.is_err());
    }

    #[test]
    fn unreadable_archive_directory_is_an_error() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        let missing = std::env::temp_dir().join(format!(
            "shyshard-missing-trash-directory-{}",
            uuid::Uuid::new_v4()
        ));

        let result = add_dir(&mut zip, &missing, "user-data/Local Storage", opts);

        assert!(result.is_err());
    }

    #[test]
    fn metadata_publish_failure_rolls_back_archive_and_temps() {
        let _serial = crate::migrate::serial();
        let _root = store::test_root("trash-publish-rollback");
        let mut stored = profile::StoredProfile::default();
        stored.meta.id = "p1".into();
        stored
            .config
            .insert("name".into(), serde_json::json!("Rollback"));
        profile::write_raw(&stored).unwrap();

        let trash = store::trash_dir().unwrap();
        let meta_path = trash.join("p1.json");
        fs::create_dir(&meta_path).unwrap();
        let error = move_to_trash("p1").unwrap_err().to_string();

        assert!(error.contains("trash entry already exists"));
        assert!(store::profiles_dir().unwrap().join("p1.json").is_file());
        assert!(!trash.join("p1.zip").exists());
        let names: Vec<_> = fs::read_dir(&trash)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("p1.json")]);
    }
}

pub(in crate::space) fn list() -> Result<Vec<TrashEntry>> {
    let dir = store::trash_dir()?;
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let path = entry.path();
        if store::is_os_litter(&entry.file_name())
            || path.extension().and_then(|s| s.to_str()) != Some("json")
        {
            continue;
        }
        let Ok(body) = fs::read_to_string(&path) else {
            continue;
        };
        if let Ok(e) = serde_json::from_str::<TrashEntry>(&body) {
            out.push(e);
        }
    }
    out.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at));
    Ok(out)
}

/// Unpack back into place. The profile keeps its old id, so anything that
/// referenced it — a script, a bookmark folder — still points at it.
pub(in crate::space) fn restore(id: &str) -> Result<profile::ProfileMeta> {
    let (zip_path, meta_path) = paths_for(id)?;
    let file = fs::File::open(&zip_path).with_context(|| format!("open {}", zip_path.display()))?;
    let mut zip = zip::ZipArchive::new(file)?;

    let udd = store::user_data_root()?.join(id);
    let mut stored: Option<profile::StoredProfile> = None;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i)?;
        let Some(rel) = f.enclosed_name() else {
            continue;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if f.is_dir() {
            continue;
        }
        let mut buf = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut buf)?;
        if rel_str == "profile.json" {
            stored = Some(serde_json::from_slice(&buf)?);
            continue;
        }
        if rel_str == SEALED_DATA {
            fs::write(super::protect::data_path(id)?, buf)?;
            continue;
        }
        let Some(sub) = rel_str.strip_prefix("user-data/") else {
            continue;
        };
        let out = udd.join(sub);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(out, buf)?;
    }
    let mut stored = stored.context("archive has no profile.json")?;
    // save_raw would mint a new id for an empty one; the archive always has it.
    profile::save_raw(&mut stored)?;

    let _ = fs::remove_file(&zip_path);
    let _ = fs::remove_file(&meta_path);

    let folders = stored.meta.effective_folders();
    let folder = folders.first().cloned().unwrap_or_default();

    Ok(profile::ProfileMeta {
        proxy_route: stored.meta.proxy_route.clone(),
        proxy_chain_policy: stored.meta.proxy_chain_policy,
        gpu_preset_id: stored.meta.library_reference(),
        id: stored.meta.id.clone(),
        name: stored
            .config
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("(unnamed)")
            .to_string(),
        notes: stored
            .config
            .get("notes")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        proxy_id: stored.meta.proxy_id.clone(),
        last_launched_at: stored.meta.last_launched_at.clone(),
        created_at: stored.meta.created_at.clone(),
        pinned: stored.meta.pinned,
        folder,
        folders,
        total_runtime_ms: stored.meta.total_runtime_ms,
        color: stored.meta.color.clone(),
        extensions: stored.meta.extensions.clone(),
        mobile: profile::claims_mobile(&stored.config),
        android_media: stored.meta.android_media,
        origin: profile::Origin::Personal,
        rights: None,
        open_on: None,
        tags: None,
        sync: None,
        conflict_of: stored.meta.conflict_of,
        protected: stored.meta.lock.is_some(),
    })
}

/// Delete one archive for good.
pub(in crate::space) fn purge(id: &str) -> Result<()> {
    let (zip_path, meta_path) = paths_for(id)?;
    let _ = fs::remove_file(zip_path);
    let _ = fs::remove_file(meta_path);
    Ok(())
}

/// Drop everything past its seven days; returns how many went. Run at startup.
pub(in crate::space) fn purge_expired() -> Result<usize> {
    let now = now();
    let mut n = 0;
    for e in list()? {
        if e.expires_at <= now {
            purge(&e.id)?;
            n += 1;
        }
    }
    Ok(n)
}
