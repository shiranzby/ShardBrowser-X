//! Every read and write of profiles, proxies, bookmarks, extensions, projects,
//! tags, profile templates, folders, the trash and cookies goes through here, in the space the
//! launcher works in. The personal space is this machine's files in `local`;
//! a team is read from `cache` and written through `write` and `items`, door by door.
//! A write carries a [`Ticket`]: it goes to the space it was asked in, or nowhere.

pub mod admin;
pub mod cache;
pub mod client;
pub mod doors;
pub mod error;
mod items;
pub mod live;
mod local;
pub mod open;
mod pack;
pub mod perm;
pub mod reap;
mod remote;
pub mod secrets;
pub mod sync;
mod write;

use anyhow::{bail, Result};
use std::sync::atomic::{AtomicBool, Ordering};

pub use doors::Door;
pub use error::CmdError;

pub use cache::ready;

/// A write only this machine's own profiles take: a run's profile steps, the launcher's own fixes.
pub const PERSONAL_ONLY: &str =
    "not offered in a team space yet: this writes only your own profiles";
/// A door the team space does not have.
pub const NOT_IN_TEAM: &str = "not offered in a team space";
/// A door a team's profiles do not have yet: cookies kept apart from a start, temporary ones.
pub const TEAM_NOT_YET: &str = "not offered for a team's profiles yet";
/// Why a switch is refused.
pub const SWITCH_WHILE_STARTING: &str = "a profile is starting: switch spaces once it has started";
pub const SWITCH_WHILE_MOVING: &str =
    "ShardBrowser is moving or resetting its data: switch spaces when that finishes";
/// Why a launch is refused while the space changes.
pub const LAUNCH_WHILE_SWITCHING: &str =
    "the launcher is switching spaces: start the profile again in a moment";

/// The team the doors work in now; None in the personal space.
fn team_now() -> Option<String> {
    crate::team::active_team()
}

/// Writes go to this machine's files only in the personal space.
fn personal_only() -> Result<()> {
    if team_now().is_some() {
        return Err(CmdError::NotOffered(PERSONAL_ONLY).into());
    }
    Ok(())
}

/// The space a write was asked in, by its edition. The write goes to that
/// space or nowhere: once the launcher has moved on, it is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    epoch: u64,
    team: Option<String>,
}

impl Ticket {
    /// The space in use now.
    pub fn now() -> Ticket {
        Ticket {
            epoch: crate::team::space_epoch(),
            team: team_now(),
        }
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The team the write goes to; None for this machine's own files.
    pub fn team(&self) -> Option<&str> {
        self.team.as_deref()
    }

    /// Still the space in use: asked again right before anything is written.
    pub fn still(&self) -> Result<(), CmdError> {
        self.read_current()?;
        // A write to the person's own files is on its way: sync goes once it settles.
        if self.team.is_none() {
            sync::touched();
        }
        Ok(())
    }

    /// Read-only operations keep their captured space without marking sync dirty.
    pub fn read_current(&self) -> Result<(), CmdError> {
        if switching() || crate::team::space_epoch() != self.epoch || team_now() != self.team {
            return Err(CmdError::SpaceChanged);
        }
        Ok(())
    }

    /// The last look before a team write goes out.
    pub async fn commit(&self) -> Result<(), CmdError> {
        #[cfg(test)]
        hold::reached().await;
        self.still()
    }

    /// A write to this machine's own files, while the personal space is in use.
    fn here(&self, team_refusal: &'static str) -> Result<()> {
        if self.team.is_some() {
            return Err(CmdError::NotOffered(team_refusal).into());
        }
        Ok(self.still()?)
    }
}

/// A ticket for a write asked under edition `asked`, when the caller says.
pub fn ticket(asked: Option<u64>) -> Result<Ticket, CmdError> {
    let t = Ticket::now();
    if asked.is_some_and(|e| e != t.epoch) {
        return Err(CmdError::SpaceChanged);
    }
    Ok(t)
}

/// A write from the window without its space's edition, refused in a team.
pub const NO_EPOCH: &str =
    "a write in a team space has to name the space it was asked in (epoch): nothing was written";

/// The window's ticket: in a team it must say which edition the write was asked under.
pub fn window_ticket(asked: Option<u64>) -> Result<Ticket, CmdError> {
    let t = ticket(asked)?;
    if asked.is_none() && t.team.is_some() {
        return Err(CmdError::Refused {
            status: 400,
            code: "space_unknown".into(),
            message: NO_EPOCH.into(),
        });
    }
    Ok(t)
}

/// A test holds a team write right before it goes out.
#[cfg(test)]
pub(crate) mod hold {
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::sync::Notify;

    static ARMED: AtomicBool = AtomicBool::new(false);
    static REACHED: Notify = Notify::const_new();
    static GO: Notify = Notify::const_new();

    /// The next write waits at its last look until [`release`].
    pub fn arm() {
        ARMED.store(true, Ordering::SeqCst);
    }

    pub async fn wait_reached() {
        REACHED.notified().await;
    }

    pub fn release() {
        GO.notify_one();
    }

    pub(super) async fn reached() {
        if ARMED.swap(false, Ordering::SeqCst) {
            REACHED.notify_one();
            GO.notified().await;
        }
    }
}

static SWITCHING: AtomicBool = AtomicBool::new(false);

/// Set while the space changes. A launch counts itself before it looks, and a
/// switch sets this before it counts launches, so one of them always sees the other.
pub fn switching() -> bool {
    SWITCHING.load(Ordering::SeqCst)
}

/// Held across a switch; refused while a launch or a data move is under way.
struct Gate;

impl Gate {
    fn take() -> Result<Gate> {
        if SWITCHING.swap(true, Ordering::SeqCst) {
            bail!("the space is already being switched");
        }
        let gate = Gate;
        if crate::migrate::in_progress() || crate::reset::active() {
            bail!("{SWITCH_WHILE_MOVING}");
        }
        if crate::launch::in_flight() > 0 {
            bail!("{SWITCH_WHILE_STARTING}");
        }
        Ok(gate)
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        SWITCHING.store(false, Ordering::SeqCst);
    }
}

/// Move the launcher to a space and read it; every page is told to read again.
pub async fn switch(space: crate::team::Space) -> Result<crate::team::SpaceState> {
    {
        let _gate = Gate::take()?;
        crate::team::set_space(space)?;
    }
    settle().await;
    crate::team::state()
}

/// Join a team and move into it, as a switch; its live channel starts over.
pub async fn join(server: &str, token: &str) -> Result<crate::team::SpaceState> {
    let st = {
        let _gate = Gate::take()?;
        crate::team::join(server, token).await?
    };
    if let crate::team::Space::Team { team_id } = &st.space {
        live::rejoined(team_id);
        // Copies kept when the old token was replaced go back with the new one.
        open::sweep_team(team_id);
        sync::heard_from(team_id);
    }
    settle().await;
    crate::team::state()
}

/// After the space moved: only the team in use is held, and it is read now.
pub async fn settle() {
    let team = team_now();
    cache::keep_only(team.as_deref());
    let tell = live::default_tell();
    if let Some(team) = &team {
        cache::reload(team, tell.clone()).await;
    }
    for topic in cache::all_topics() {
        tell("store-changed", serde_json::json!(topic));
    }
}

/// Delete all data: every team forgotten here, its channel and permission, what
/// is left in `team-open` or `team-recovery`, and the secret values kept for its projects. None of
/// it goes into the backup.
pub fn forget_teams() -> Result<()> {
    let teams = crate::team::forget_all()?;
    live::follow_joined();
    for t in &teams {
        perm::forget(t);
        cache::forget(t);
    }
    open::wipe_left();
    sync::forget_local()?;
    secrets::forget_all()
}

/// The running browsers of the space in use; a team profile's CDP address only
/// with Cookies on it now, since CDP reads every cookie.
pub fn running() -> Vec<crate::process::RunningProfile> {
    let mut all = crate::process::Tracker::shared().running();
    all.retain(|r| profile::in_active_space(&r.profile_id));
    for r in &mut all {
        if r.cdp.is_some() && !may_debug(&r.profile_id) {
            r.cdp = None;
        }
    }
    all
}

/// The CDP pass of a running profile, judged again at each use: in the space
/// in use, and with Cookies on it in a team.
#[cfg_attr(not(feature = "automation"), allow(dead_code))]
pub fn cdp_pass(id: &str) -> Result<crate::process::CdpInfo, String> {
    if !profile::in_active_space(id) {
        return Err(format!("no profile {id} in the space in use"));
    }
    if !may_debug(id) {
        return Err(CmdError::Forbidden(error::Need {
            right: "cookies",
            on: "profile",
        })
        .to_string());
    }
    crate::process::Tracker::shared()
        .cdp(id)
        .ok_or_else(|| "that profile is not running with automation on".to_string())
}

fn may_debug(id: &str) -> bool {
    let Some(team) = team_now() else { return true };
    cache::row(&team, id).is_some_and(|r| {
        perm::allows(
            &team,
            team_model::Action::Cookies,
            &team_model::Target::profile(id, &r.folder),
        )
    })
}

pub mod profile {
    use super::local::profile as local;
    use super::{cache, personal_only, team_now, write, CmdError, Door, Ticket, NOT_IN_TEAM};
    use anyhow::Result;
    use std::path::PathBuf;

    pub use super::write::{Made, SaveOpts};
    pub use local::{
        claimed_screen, claims_mobile, names_a_window, OpenOn, Origin, ProfileMeta, StoredProfile,
    };

    fn missing_here(id: &str) -> anyhow::Error {
        CmdError::Missing(format!("no profile {id} in your own space")).into()
    }

    fn missing_in_team(id: &str) -> anyhow::Error {
        CmdError::Missing(format!("no profile {id} in this team")).into()
    }

    /// A protected profile's browser data, open for one start: sealed again when this goes.
    pub struct Unsealed {
        id: String,
        key: Option<super::local::seal::DataKey>,
    }

    /// How many protected profiles have their data open now: quitting waits for them to seal.
    static UNSEALED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// Protected profiles whose data a crash left open: sealed again at their next start.
    pub fn left_open() -> Vec<String> {
        super::local::protect::left_open()
    }

    pub fn any_unsealed() -> bool {
        UNSEALED.load(std::sync::atomic::Ordering::SeqCst) > 0
    }

    /// Quitting: close the protected profiles running here, then wait for their data to seal.
    pub async fn close_unsealed(limit: std::time::Duration) {
        let tracker = crate::process::Tracker::shared();
        for r in tracker.running() {
            if is_protected(&r.profile_id) {
                let _ = tracker.kill(&r.profile_id).await;
            }
        }
        let until = std::time::Instant::now() + limit;
        while any_unsealed() && std::time::Instant::now() < until {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        if any_unsealed() {
            eprintln!(
                "[launcher] a protected profile did not close in time: sealed at its next start"
            );
        }
    }

    impl Unsealed {
        /// An edit made for this start (an engine migration), sealed with the rest.
        pub fn save(&self, full: &StoredProfile) -> Result<()> {
            super::local::protect::save_full(full, self.key.as_ref().expect("open"))
        }

        /// Seal now, and say whether it worked; dropping does the same and only logs.
        pub fn seal(mut self) -> Result<()> {
            let key = self.key.take().expect("sealed once");
            let out = super::local::protect::seal_data(&self.id, &key);
            UNSEALED.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            out
        }
    }

    impl Drop for Unsealed {
        fn drop(&mut self) {
            if let Some(key) = self.key.take() {
                if let Err(e) = super::local::protect::seal_data(&self.id, &key) {
                    eprintln!("[launcher] {}: browser data left unsealed: {e:#}", self.id);
                }
                UNSEALED.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
    }

    pub fn list_all() -> Result<Vec<ProfileMeta>> {
        match team_now() {
            Some(team) => Ok(cache::profiles(&team)),
            None => {
                let mut rows = local::list_all()?;
                super::sync::decorate(&mut rows);
                Ok(rows)
            }
        }
    }

    /// Whether the profile is one of the space in use: a door acts on no other.
    pub fn in_active_space(id: &str) -> bool {
        match team_now() {
            Some(team) => cache::has_profile(&team, id),
            None => local::exists(id),
        }
    }

    /// A team profile's settings as far as they were read; [`fetch`] reads them.
    pub fn load_raw(id: &str) -> Result<StoredProfile> {
        match team_now() {
            Some(team) => cache::profile(&team, id).ok_or_else(|| missing_in_team(id)),
            None if !local::exists(id) => Err(missing_here(id)),
            None => local::load_raw(id),
        }
    }

    /// The profile's settings, a team's read from its server the first time.
    pub async fn fetch(id: &str) -> Result<StoredProfile> {
        match team_now() {
            Some(team) => cache::profile_detail(&team, id).await,
            None if !local::exists(id) => Err(missing_here(id)),
            None => local::load_raw(id),
        }
    }

    /// The settings to change and save whole: a team's as its server has them now.
    pub async fn fetch_for_edit(t: &Ticket, id: &str) -> Result<StoredProfile> {
        match t.team() {
            Some(team) => Ok(write::read_for_edit(team, id).await?),
            None if !local::exists(id) => Err(missing_here(id)),
            None => local::load_raw(id),
        }
    }

    /// A new profile's door, asked before anything made for it (a proxy) is stored.
    pub fn check_create(door: Door, t: &Ticket, folder: &str, made: &Made<'_>) -> Result<()> {
        match t.team() {
            Some(team) => Ok(write::check_create(door, team, folder, made)?),
            None => Ok(()),
        }
    }

    /// The same for an edit of a profile.
    pub fn check_edit(door: Door, t: &Ticket, id: &str, inline_proxy: bool) -> Result<()> {
        match t.team() {
            Some(team) => Ok(write::check_edit(door, team, id, inline_proxy)?),
            None => Ok(()),
        }
    }

    /// Saves a profile built whole (the editor, the API); new when its id is empty.
    pub async fn save(
        door: Door,
        t: &Ticket,
        stored: StoredProfile,
        opts: SaveOpts,
    ) -> Result<ProfileMeta> {
        local::validate_proxy_route(&stored.meta)?;
        if let Some(id) = stored
            .meta
            .proxy_route
            .as_ref()
            .and_then(|route| route.first_proxy_id())
        {
            super::proxy::for_route(t.team(), id).await?;
        }
        stored.meta.proxy_chain_policy.validate()?;
        if let Some(proxy) = &stored.meta.inline_proxy {
            proxy.proxy_chain_policy.validate()?;
        }
        match t.team() {
            Some(team) => Ok(write::save_profile(door, t, team, stored, opts).await?),
            None => {
                t.still()?;
                save_here(stored, opts)
            }
        }
    }

    /// Merge just the fingerprint values confirmed in the preview into the latest file.
    pub fn apply_fingerprint(
        t: &Ticket,
        id: &str,
        fingerprint_id: &str,
        expected_rev: u64,
        patch_json: &str,
    ) -> Result<ProfileMeta> {
        use serde_json::{Map, Value};

        let patch: Map<String, Value> = serde_json::from_str(patch_json)
            .map_err(|_| anyhow::anyhow!("fingerprint_apply_invalid_patch"))?;
        anyhow::ensure!(!patch.is_empty(), "fingerprint_apply_invalid_patch");
        let stored = {
            let _guard = local::file_lock();
            t.here(NOT_IN_TEAM)?;
            anyhow::ensure!(local::exists(id), "fingerprint_apply_profile_changed");
            let mut stored = local::load_raw(id)?;
            anyhow::ensure!(
                stored.meta.rev == expected_rev
                    && !stored.meta.temporary
                    && stored.meta.lock.is_none()
                    && stored.meta.gpu_preset_id.as_deref() == Some(fingerprint_id),
                "fingerprint_apply_profile_changed"
            );
            for (key, value) in &patch {
                let allowed = match key.as_str() {
                    "navigator" | "client_hints" | "canvas" | "fonts" => value.is_object(),
                    "timezone" | "webrtc" => value.is_string(),
                    "icu_locale" => value.is_null() || value.is_string(),
                    "screen" => value.as_object().is_some_and(|fields| {
                        !stored.meta.screen_custom
                            || fields.keys().all(|field| {
                                matches!(field.as_str(), "color_depth" | "pixel_depth")
                            })
                    }),
                    "webgl" | "webgpu" => {
                        value.is_object()
                            && ["webgl", "webgpu"].into_iter().any(|field| {
                                stored
                                    .config
                                    .get(field)
                                    .is_some_and(|value| !value.is_null())
                            })
                    }
                    "noise" => value.as_object().is_some_and(|fields| {
                        fields.len() == 1
                            && fields.get("canvas").and_then(Value::as_object).is_some_and(
                                |canvas| {
                                    canvas.len() == 1
                                        && canvas.get("enabled").is_some_and(Value::is_boolean)
                                },
                            )
                    }),
                    _ => false,
                };
                anyhow::ensure!(allowed, "fingerprint_apply_invalid_patch");
            }
            overlay_fingerprint_fields(&mut stored.config, patch);
            local::save_raw_locked(&mut stored)?;
            stored
        };
        super::sync::touched();
        let mut row = [meta_of(&stored)];
        super::sync::decorate(&mut row);
        let [row] = row;
        Ok(row)
    }

    fn overlay_fingerprint_fields(
        current: &mut serde_json::Map<String, serde_json::Value>,
        patch: serde_json::Map<String, serde_json::Value>,
    ) {
        for (key, value) in patch {
            let slot = current.entry(key).or_insert(serde_json::Value::Null);
            match (slot, value) {
                (serde_json::Value::Object(existing), serde_json::Value::Object(fields)) => {
                    overlay_fingerprint_fields(existing, fields);
                }
                (existing, value) => *existing = value,
            }
        }
    }

    /// This machine's own save. An editor's rev is checked against the file:
    /// a save on top of a change made elsewhere would revert it.
    pub fn save_here(mut stored: StoredProfile, opts: SaveOpts) -> Result<ProfileMeta> {
        local::validate_proxy_route(&stored.meta)?;
        personal_only()?;
        // A lock is bound to its profile's id and data: a copy or an import of one opens nothing.
        if stored.meta.id.is_empty() && stored.meta.lock.is_some() {
            anyhow::bail!(NOT_FOR_PROTECTED);
        }
        if !stored.meta.id.is_empty() {
            if let Some(sent) = opts.sent_rev {
                let on_disk = local::current_rev(&stored.meta.id);
                if sent != on_disk {
                    let stale = CmdError::Stale {
                        what: "profile",
                        now: Some(on_disk),
                        had: Some(sent),
                    };
                    return Err(anyhow::Error::new(stale).context(format!(
                        "This profile changed after you opened it (rev {on_disk}, you have {sent}) \
                         — probably through the API or another window. Reopen it and apply your \
                         changes to the current version."
                    )));
                }
            }
        }
        match opts.password.as_deref() {
            // An edit of a protected profile: sealed again under its key, nothing written readable.
            Some(pw) if local::load_raw(&stored.meta.id).is_ok_and(|p| p.meta.lock.is_some()) => {
                let (_, key) = super::local::protect::unlock(&stored.meta.id, pw)?;
                super::local::protect::save_full(&stored, &key)?;
                stored = local::load_raw(&stored.meta.id)?;
            }
            _ => local::save_raw(&mut stored)?,
        }
        // save_raw keeps the folder when it is blank; a move to no folder is set apart.
        if let Some(f) = opts.move_to {
            local::set_folder(&stored.meta.id, &f)?;
            let trimmed = f.trim();
            if trimmed.is_empty() {
                stored.meta.apply_folders(&[]);
            } else {
                stored.meta.apply_folders(&[trimmed.to_string()]);
            }
        }
        super::sync::touched();
        let mut row = [meta_of(&stored)];
        super::sync::decorate(&mut row);
        let [row] = row;
        Ok(row)
    }

    /// The row a personal profile's settings make.
    fn meta_of(stored: &StoredProfile) -> ProfileMeta {
        let text = |k: &str, or: &str| {
            stored
                .config
                .get(k)
                .and_then(|v| v.as_str())
                .unwrap_or(or)
                .to_string()
        };
        let folders = stored.meta.effective_folders();
        let folder = folders.first().cloned().unwrap_or_default();
        ProfileMeta {
            proxy_route: stored.meta.proxy_route.clone(),
            proxy_chain_policy: stored.meta.proxy_chain_policy,
            gpu_preset_id: stored.meta.library_reference(),
            id: stored.meta.id.clone(),
            name: text("name", "(unnamed)"),
            notes: text("notes", ""),
            proxy_id: stored.meta.proxy_id.clone(),
            last_launched_at: stored.meta.last_launched_at.clone(),
            created_at: stored.meta.created_at.clone(),
            pinned: stored.meta.pinned,
            folder,
            folders,
            total_runtime_ms: stored.meta.total_runtime_ms,
            color: stored.meta.color.clone(),
            extensions: stored.meta.extensions.clone(),
            mobile: claims_mobile(&stored.config),
            android_media: stored.meta.android_media,
            origin: Origin::Personal,
            rights: None,
            open_on: None,
            tags: None,
            sync: None,
            conflict_of: stored.meta.conflict_of.clone(),
            protected: stored.meta.lock.is_some(),
        }
    }

    /// This machine's own write, for the launcher's own fixes and a run's steps.
    pub use super::local::protect::{NOT_FOR_PROTECTED, PASSWORD_REQUIRED};
    /// Sync sends a profile readable: it is turned off before the profile is locked.
    pub const SYNCED_FIRST: &str = "turn off sync for this profile first";

    pub fn is_protected(id: &str) -> bool {
        team_now().is_none() && local::load_raw(id).is_ok_and(|p| p.meta.lock.is_some())
    }

    /// Lock profile `id` under `password` (#127).
    pub fn protect(id: &str, password: &str) -> Result<ProfileMeta> {
        personal_only()?;
        if super::sync::picked(id) {
            anyhow::bail!(SYNCED_FIRST);
        }
        super::local::protect::protect(id, password)?;
        super::sync::touched();
        Ok(meta_of(&local::load_raw(id)?))
    }

    pub fn unprotect(id: &str, password: &str) -> Result<ProfileMeta> {
        personal_only()?;
        super::local::protect::unprotect(id, password)?;
        super::sync::touched();
        Ok(meta_of(&local::load_raw(id)?))
    }

    pub fn change_password(id: &str, old: &str, new: &str) -> Result<()> {
        personal_only()?;
        super::local::protect::change_password(id, old, new)
    }

    /// The whole of protected profile `id`, for the editor; nothing of it is written.
    pub fn unlock(id: &str, password: &str) -> Result<StoredProfile> {
        personal_only()?;
        Ok(super::local::protect::unlock(id, password)?.0)
    }

    /// Protected profile `id` opened for one start: the whole profile, its browser data
    /// folder, and the guard that seals that folder again.
    pub fn open_protected(id: &str, password: &str) -> Result<(StoredProfile, PathBuf, Unsealed)> {
        personal_only()?;
        let (full, key) = super::local::protect::unlock(id, password)?;
        let udd = super::local::protect::open_data(id, &key)?;
        UNSEALED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok((
            full,
            udd,
            Unsealed {
                id: id.to_string(),
                key: Some(key),
            },
        ))
    }

    pub fn save_raw(stored: &mut StoredProfile) -> Result<()> {
        personal_only()?;
        local::save_raw(stored)
    }

    pub async fn clone_profile(door: Door, t: &Ticket, id: &str) -> Result<ProfileMeta> {
        match t.team() {
            Some(team) => Ok(write::clone_profile(door, t, team, id).await?),
            None => {
                t.still()?;
                if !local::exists(id) {
                    return Err(missing_here(id));
                }
                local::clone_profile(id)
            }
        }
    }

    /// Into the trash: this machine's for a week, or the team's on its server.
    pub async fn remove(door: Door, t: &Ticket, id: &str) -> Result<()> {
        match t.team() {
            Some(team) => Ok(write::remove_profile(door, t, team, id).await?),
            None => {
                t.still()?;
                if !local::exists(id) {
                    return Err(missing_here(id));
                }
                super::local::trash::move_to_trash(id).map(|_| ())
            }
        }
    }

    /// Removes the profile and its browser data at once, past the trash.
    // Only a run's step does this.
    #[cfg_attr(not(feature = "automation"), allow(dead_code))]
    pub fn delete(id: &str) -> Result<()> {
        personal_only()?;
        local::delete(id)
    }

    /// A temporary profile's browser closed: it goes, whichever space is in use.
    pub fn forget_temporary(id: &str) -> Result<()> {
        local::delete(id)
    }

    /// A pin is this member's own mark, and none is kept for a team's profile yet.
    pub fn set_pin(t: &Ticket, id: &str, pinned: bool) -> Result<()> {
        t.here(NOT_IN_TEAM)?;
        local::set_pin(id, pinned)
    }

    pub async fn set_folder(door: Door, t: &Ticket, id: &str, folder: &str) -> Result<()> {
        match t.team() {
            Some(team) => Ok(write::set_folder(door, t, team, id, folder).await?),
            None => {
                t.still()?;
                if !local::exists(id) {
                    return Err(missing_here(id));
                }
                local::set_folder(id, folder)
            }
        }
    }

    pub async fn set_folders(door: Door, t: &Ticket, id: &str, folders: &[String]) -> Result<()> {
        match t.team() {
            Some(team) => {
                let primary = folders
                    .iter()
                    .map(|f| f.trim())
                    .find(|f| !f.is_empty())
                    .unwrap_or("");
                Ok(write::set_folder(door, t, team, id, primary).await?)
            }
            None => {
                t.still()?;
                if !local::exists(id) {
                    return Err(missing_here(id));
                }
                local::set_folders(id, folders)
            }
        }
    }

    pub async fn bind_proxy(
        door: Door,
        t: &Ticket,
        id: &str,
        proxy_id: Option<String>,
    ) -> Result<()> {
        match t.team() {
            Some(team) => Ok(write::bind_proxy(door, t, team, id, proxy_id).await?),
            None => {
                t.still()?;
                let mut p = load_raw(id)?;
                p.meta.proxy_id = proxy_id;
                local::save_raw(&mut p)
            }
        }
    }

    /// Refuse unreadable hierarchy or a name collision before any profiles
    /// move. A later I/O error updating the index is logged after the move.
    pub async fn rename_folder(door: Door, t: &Ticket, old: &str, new: &str) -> Result<usize> {
        if let Some(team) = t.team() {
            return Ok(write::rename_folder(door, t, team, old, new).await?);
        }
        t.still()?;
        super::local::folders::check_rename(old, new)?;
        let n = local::rename_folder(old, new)?;
        if let Err(e) = super::local::folders::rename(old, new) {
            eprintln!("[launcher] folder {old} renamed, its kept entry and look not: {e:#}");
        }
        Ok(n)
    }

    /// The folder's kept entry and its look go with it, as with a rename.
    pub async fn delete_folder(
        door: Door,
        t: &Ticket,
        name: &str,
        delete_profiles: bool,
    ) -> Result<usize> {
        if let Some(team) = t.team() {
            return Ok(write::delete_folder(door, t, team, name, delete_profiles).await?);
        }
        t.still()?;
        // A damaged hierarchy must not turn a delete into partial profile
        // mutation. Check it before unfiling or sending anything to Trash.
        super::local::folders::list()?;
        let n = local::delete_folder(name, delete_profiles)?;
        if let Err(e) = super::local::folders::forget(name) {
            eprintln!("[launcher] folder {name} deleted, its kept entry and look not: {e:#}");
        }
        Ok(n)
    }

    // This machine's own profiles, which only it starts: never a team's.

    pub fn fill_missing_window(id: &str, window: serde_json::Value) -> Result<bool> {
        local::fill_missing_window(id, window)
    }

    pub fn touch_launched(id: &str, proxy_id: Option<String>) -> Result<()> {
        local::touch_launched(id, proxy_id)
    }

    pub fn add_runtime(id: &str, ms: u64) -> Result<()> {
        local::add_runtime(id, ms)
    }

    pub fn user_data_dir(id: &str) -> Result<PathBuf> {
        local::user_data_dir(id)
    }

    pub fn purge_temporary() -> Result<usize> {
        local::purge_temporary()
    }

    /// Held by a reset while it moves the profiles aside.
    pub fn file_lock() -> std::sync::MutexGuard<'static, ()> {
        local::file_lock()
    }
}

pub mod proxy {
    use super::local::proxy as local;
    use super::{cache, team_now, write, CmdError, Door, Ticket};
    use anyhow::Result;

    pub use local::{
        can_send_udp_directly, country_to_locale, country_to_timezone, parse_bulk, parse_single,
        rotation_get, rotation_ids, rotation_set, ChangeIp, GeoInfo, ProxyCapabilities, ProxyEntry,
        ProxyKind, TestRouteOverride, TestSnapshot,
    };
    pub(crate) use local::{
        geo_check_prepared, geo_check_via as geo_check_on_route, probe as probe_on_route,
        GeoLookupError, GeoProviderFailure, HttpProbeError, ProxyHandshakeClosedError,
        Socks5ProbeError,
    };

    pub async fn probe(entry: &ProxyEntry) -> Result<u128> {
        let settings = crate::proxy_chain::saved_settings()?;
        let config = crate::proxy_chain::policy::effective(
            &settings.proxy_chain,
            Default::default(),
            entry.proxy_chain_policy,
        )?;
        let prepared = crate::proxy_chain::prepare(Some(entry), &config).await?;
        if let Some(ms) = prepared.as_ref().and_then(|p| p.verified_tcp_ms) {
            prepared
                .expect("verified route exists")
                .tunnel
                .shutdown()
                .await;
            return Ok(ms);
        }
        let effective = prepared.as_ref().map_or(entry, |p| &p.effective);
        match local::probe(effective).await {
            Err(e) if prepared.is_some() => Err(crate::proxy_chain::profile_failure(
                &prepared.as_ref().unwrap().tunnel,
                &e,
            )
            .into()),
            result => result,
        }
    }

    pub async fn probe_udp(entry: &ProxyEntry) -> Result<u128> {
        let settings = crate::proxy_chain::saved_settings()?;
        if crate::proxy_chain::policy::effective(
            &settings.proxy_chain,
            Default::default(),
            entry.proxy_chain_policy,
        )?
        .enabled
        {
            anyhow::bail!("Proxy-chain V1 does not support UDP. This is a transport limitation, not the profile proxy's capability.");
        }
        local::probe_udp(entry).await
    }

    pub async fn geo_check(entry: &ProxyEntry, provider: Option<String>) -> Result<GeoInfo> {
        geo_check_via(Some(entry), provider).await
    }

    pub async fn geo_check_via(
        entry: Option<&ProxyEntry>,
        provider: Option<String>,
    ) -> Result<GeoInfo> {
        let Some(entry) = entry else {
            return local::geo_check_via(None, provider).await;
        };
        let settings = crate::proxy_chain::saved_settings()?;
        let config = crate::proxy_chain::policy::effective(
            &settings.proxy_chain,
            Default::default(),
            entry.proxy_chain_policy,
        )?;
        let prepared = crate::proxy_chain::prepare(Some(entry), &config).await?;
        if provider.is_none() {
            if let Some(geo) = prepared.as_ref().and_then(|p| p.verified_geo.clone()) {
                prepared
                    .expect("verified route exists")
                    .tunnel
                    .shutdown()
                    .await;
                return Ok(geo);
            }
        }
        let effective = prepared.as_ref().map_or(entry, |p| &p.effective);
        local::geo_check_via(Some(effective), provider)
            .await
            .map_err(|e| {
                if prepared.is_some() {
                    anyhow::anyhow!("The exit IP request through the profile proxy chain failed.")
                } else {
                    e
                }
            })
    }

    /// Opens `id`'s change-IP link and reads the new exit (#162); the proxy's
    /// test is then run again so the list shows it. A team's proxy needs Edit:
    /// its exit changes for everyone who uses it.
    pub async fn change_ip(door: Door, t: &Ticket, id: &str) -> Result<ChangeIp> {
        if let Some(team) = t.team() {
            super::doors::clear(door, team, &super::doors::Ask { proxy: Some(id), ..Default::default() })?;
        }
        let entry = get(id)?.ok_or_else(|| anyhow::anyhow!("no proxy with id {id}"))?;
        let url = local::rotation_get(id).ok_or_else(|| anyhow::anyhow!("this proxy has no change-IP link"))?;
        let before = latest_test(id).map(|s| s.ip).filter(|ip| !ip.is_empty());
        let out = local::change_ip(&entry, &url, before).await?;
        let _ = full_test(&entry).await;
        Ok(out)
    }

    /// A team's proxies carry an address only where this member may use them.
    pub fn list() -> Result<Vec<ProxyEntry>> {
        match team_now() {
            Some(team) => Ok(cache::proxies(&team)),
            None => local::list(),
        }
    }

    pub fn get(id: &str) -> Result<Option<ProxyEntry>> {
        match team_now() {
            Some(team) => Ok(cache::proxy(&team, id)),
            None => local::get(id),
        }
    }

    /// Resolve a route's named proxy in its captured space. A missing or unreadable
    /// proxy is a refusal, never a reason to use a different space or a direct route.
    pub async fn for_route(team: Option<&str>, id: &str) -> Result<ProxyEntry> {
        let entry = match team {
            Some(team) => {
                let client = super::client::TeamClient::for_team(team)?;
                let data = super::remote::read_proxy(&client, id).await?;
                super::remote::proxy(&data.row, Some(&data.data))
            }
            None => local::get(id)?
                .ok_or_else(|| anyhow::anyhow!("The selected proxy no longer exists."))?,
        };
        if entry.host.trim().is_empty() || entry.port == 0 {
            anyhow::bail!("The selected proxy is unavailable or cannot be read in this space.");
        }
        Ok(entry)
    }

    /// Adds the proxy, or changes the one with its id.
    pub async fn upsert(door: Door, t: &Ticket, entry: ProxyEntry) -> Result<ProxyEntry> {
        entry.proxy_chain_policy.validate()?;
        match t.team() {
            Some(team) => Ok(write::save_proxy(door, t, team, entry).await?),
            None => {
                t.still()?;
                local::upsert(entry)
            }
        }
    }

    /// Adds the proxy unless an identical one is kept: that one is answered.
    pub async fn upsert_dedup(door: Door, t: &Ticket, entry: ProxyEntry) -> Result<ProxyEntry> {
        entry.proxy_chain_policy.validate()?;
        match t.team() {
            Some(team) => Ok(write::save_proxy_dedup(door, t, team, entry).await?),
            None => {
                t.still()?;
                local::upsert_dedup(entry)
            }
        }
    }

    /// As [`upsert_dedup`], but a new password for the profile's own proxy changes it.
    pub async fn upsert_for_binding(
        door: Door,
        t: &Ticket,
        entry: ProxyEntry,
        bound_id: Option<&str>,
    ) -> Result<ProxyEntry> {
        entry.proxy_chain_policy.validate()?;
        match t.team() {
            Some(team) => Ok(write::save_proxy_for_binding(door, t, team, entry, bound_id).await?),
            None => {
                t.still()?;
                local::upsert_for_binding(entry, bound_id)
            }
        }
    }

    /// Adds each proxy not kept yet; answers how many went in.
    pub async fn bulk_save(door: Door, t: &Ticket, entries: Vec<ProxyEntry>) -> Result<usize> {
        for entry in &entries {
            entry.proxy_chain_policy.validate()?;
        }
        match t.team() {
            Some(team) => Ok(write::save_proxies(door, t, team, entries).await?),
            None => {
                t.still()?;
                local::bulk_save(entries)
            }
        }
    }

    pub async fn delete(door: Door, t: &Ticket, id: &str) -> Result<()> {
        match t.team() {
            Some(team) => Ok(write::delete_proxy(door, t, team, id).await?),
            None => {
                t.still()?;
                if local::get(id)?.is_none() {
                    return Err(
                        CmdError::Missing(format!("no proxy {id} in your own space")).into(),
                    );
                }
                local::delete(id)?;
                // Its change-IP link goes with it (#162).
                let _ = local::rotation_set(id, None);
                Ok(())
            }
        }
    }

    /// Tests the proxy and keeps the result in its history; a team's only in memory.
    pub async fn full_test(entry: &ProxyEntry) -> Result<TestSnapshot> {
        full_test_with_route(entry, None).await
    }

    /// Tests the proxy using an explicit route override when present.
    pub async fn full_test_with_route(
        entry: &ProxyEntry,
        route_override: Option<TestRouteOverride>,
    ) -> Result<TestSnapshot> {
        match team_now() {
            Some(team) => Ok(cache::keep_test(
                &team,
                &entry.id,
                local::measure_with_route(entry, route_override.as_ref()).await,
            )),
            None => local::full_test_with_route(entry, route_override.as_ref()).await,
        }
    }

    pub fn history(id: &str) -> Result<Vec<TestSnapshot>> {
        match team_now() {
            Some(team) => Ok(cache::tests(&team, id)),
            None => local::history(id),
        }
    }

    pub fn latest_test(id: &str) -> Option<TestSnapshot> {
        let entry = get(id).ok()??;
        if entry.proxy_chain_policy == crate::proxy_chain::policy::ChainPolicy::PreferFirstHop {
            return history(id).ok()?.into_iter().rev().find(|s| {
                s.transport.as_deref() == Some("proxy_chain")
                    && matches!(
                        s.route.as_deref(),
                        Some("first_hop" | "assigned_proxy_fallback" | "same_proxy_endpoint")
                    )
            });
        }
        latest_test_for(&entry)
    }

    /// Launch passes its in-memory proxy with the resolved profile policy.
    /// The proxy list instead uses the saved proxy's policy via latest_test.
    pub fn latest_test_for(entry: &ProxyEntry) -> Option<TestSnapshot> {
        let settings = crate::proxy_chain::saved_settings().ok()?;
        let config = crate::proxy_chain::policy::effective(
            &settings.proxy_chain,
            Default::default(),
            entry.proxy_chain_policy,
        )
        .ok()?;
        // Adaptive policy requires a fresh route decision. A previous route,
        // even one with the same exit IP, is never its capability fallback.
        if config.allow_assigned_fallback {
            return None;
        }
        let enabled = config.enabled;
        history(&entry.id).ok()?.into_iter().rev().find(|s| {
            if enabled {
                s.transport.as_deref() == Some("proxy_chain")
                    && matches!(s.route.as_deref(), None | Some("first_hop"))
            } else {
                s.transport.as_deref() != Some("proxy_chain")
            }
        })
    }
}

pub mod proxy_folders {
    use super::local::proxy_folders as local;
    use super::{Ticket, NOT_IN_TEAM};
    use anyhow::Result;

    pub use local::ProxyFolderState;

    pub fn list() -> Result<ProxyFolderState> {
        local::list()
    }

    pub fn add(t: &Ticket, name: &str, parent: &str) -> Result<ProxyFolderState> {
        t.here(NOT_IN_TEAM)?;
        local::add(name, parent)
    }

    pub fn rename(t: &Ticket, old: &str, new: &str) -> Result<ProxyFolderState> {
        t.here(NOT_IN_TEAM)?;
        local::rename(old, new)
    }

    pub fn delete(t: &Ticket, name: &str) -> Result<ProxyFolderState> {
        t.here(NOT_IN_TEAM)?;
        local::delete(name)
    }

    pub fn set_parent(t: &Ticket, name: &str, parent: &str) -> Result<ProxyFolderState> {
        t.here(NOT_IN_TEAM)?;
        local::set_parent(name, parent)
    }
}

pub mod tags {
    use super::local::tags as local;
    use super::{cache, items, team_now, write, Door, Ticket, NOT_IN_TEAM};
    use anyhow::Result;
    use std::collections::BTreeMap;

    pub use local::{Tag, TagState};

    pub fn list() -> Result<TagState> {
        match team_now() {
            Some(team) => Ok(cache::tags(&team)),
            None => local::list(),
        }
    }

    /// Adds the tag or changes the one with its id; a new one goes at `at` when
    /// given. A team's are listed by name, so `at` means nothing there.
    pub async fn save(door: Door, t: &Ticket, tag: Tag, at: Option<usize>) -> Result<Tag> {
        match t.team() {
            Some(team) => items::save_tag(door, t, team, tag).await,
            None => {
                t.still()?;
                local::save(tag, at)
            }
        }
    }

    /// Deletes the tag and takes it off every profile.
    pub async fn delete(door: Door, t: &Ticket, id: &str) -> Result<()> {
        match t.team() {
            Some(team) => items::delete_tag(door, t, team, id).await,
            None => {
                t.still()?;
                local::delete(id)
            }
        }
    }

    /// Gives each listed profile exactly these tags; an empty list clears it.
    pub async fn assign(
        door: Door,
        t: &Ticket,
        by_profile: BTreeMap<String, Vec<String>>,
    ) -> Result<()> {
        match t.team() {
            Some(team) => Ok(write::assign_tags(door, t, team, by_profile).await?),
            None => {
                t.still()?;
                local::assign(by_profile)
            }
        }
    }

    /// The interface's old copy, taken once: false when tags were saved here already.
    pub fn import(t: &Ticket, state: TagState) -> Result<bool> {
        t.here(NOT_IN_TEAM)?;
        local::import(state)
    }
}

/// Profile templates (#145): a new profile's settings and where its fresh fingerprint comes from.
pub mod templates {
    use super::local::templates as local;
    use super::{cache, items, team_now, CmdError, Door, Ticket};
    use anyhow::Result;

    pub use local::{apply, os_of, settings_of, source_of, ProfileTemplate, Source};

    /// By name. A team's are those this member may read: with the team's See,
    /// or wherever they may make a profile (team_model `reads_items`).
    pub fn list() -> Result<Vec<ProfileTemplate>> {
        let mut all = match team_now() {
            Some(team) => cache::templates(&team),
            None => local::list()?,
        };
        all.sort_by_cached_key(|t| (t.name.to_lowercase(), t.id.clone()));
        Ok(all)
    }

    pub fn get(id: &str) -> Result<ProfileTemplate> {
        let found = list()?.into_iter().find(|t| t.id == id);
        found.ok_or_else(|| CmdError::Missing(format!("no profile template {id} in this space")).into())
    }

    /// Adds the template or changes the one with its id; a default one takes the mark from the rest.
    pub async fn save(door: Door, t: &Ticket, tpl: ProfileTemplate) -> Result<ProfileTemplate> {
        match t.team() {
            Some(team) => items::save_template(door, t, team, tpl).await,
            None => {
                t.still()?;
                local::save(tpl)
            }
        }
    }

    pub async fn delete(door: Door, t: &Ticket, id: &str) -> Result<()> {
        match t.team() {
            Some(team) => items::delete_template(door, t, team, id).await,
            None => {
                t.still()?;
                if !local::list()?.iter().any(|x| x.id == id) {
                    return Err(CmdError::Missing(format!("no profile template {id} in your own space")).into());
                }
                local::delete(id)
            }
        }
    }
}

pub mod folders {
    use super::local::folders as local;
    use super::{cache, team_now, write, Door, Ticket, NOT_IN_TEAM};
    use anyhow::Result;

    pub use local::{FolderMeta, FolderState};

    /// A team's folders are the ones this member may know of.
    pub fn list() -> Result<FolderState> {
        match team_now() {
            Some(team) => Ok(cache::folders(&team)),
            None => local::list(),
        }
    }

    /// Keeps the folder while no profile is in it; in a team, the admin makes it there.
    pub async fn add(door: Door, t: &Ticket, name: &str) -> Result<()> {
        match t.team() {
            Some(team) => Ok(write::add_folder(door, t, team, name).await?),
            None => {
                t.still()?;
                local::add(name)
            }
        }
    }

    /// Team servers do not carry hierarchy; never reinterpret their folder
    /// permission scopes as inherited rights.
    pub fn set_parent(
        t: &Ticket,
        name: &str,
        parent: &str,
        meta: Option<FolderMeta>,
    ) -> Result<()> {
        t.here(NOT_IN_TEAM)?;
        local::set_parent(name, parent, meta)
    }

    /// A team folder's look is its colour alone.
    pub async fn set_meta(door: Door, t: &Ticket, name: &str, meta: FolderMeta) -> Result<()> {
        match t.team() {
            Some(team) => Ok(write::set_folder_color(
                door,
                t,
                team,
                name,
                meta.color.as_deref().unwrap_or(""),
            )
            .await?),
            None => {
                t.still()?;
                local::set_meta(name, meta)
            }
        }
    }

    /// The interface's old copy, taken once: false when folders were saved here already.
    pub fn import(t: &Ticket, state: FolderState) -> Result<bool> {
        t.here(NOT_IN_TEAM)?;
        local::import(state)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn hierarchy_is_refused_in_a_team_before_reading_local_folders() {
            let ticket = Ticket {
                epoch: 0,
                team: Some("synthetic-team".into()),
            };
            let err = set_parent(&ticket, "Child", "Parent", None).unwrap_err();
            assert!(err.to_string().contains(NOT_IN_TEAM));
        }
    }
}

pub mod bookmarks {
    use super::local::bookmarks as local;
    use super::{cache, items, team_now, Door, Ticket};
    use anyhow::Result;
    use std::path::Path;

    pub use local::Bookmark;

    pub fn list() -> Result<Vec<Bookmark>> {
        match team_now() {
            Some(team) => Ok(cache::bookmarks(&team)),
            None => local::list(),
        }
    }

    pub async fn save(door: Door, t: &Ticket, b: Bookmark) -> Result<Bookmark> {
        match t.team() {
            Some(team) => items::save_bookmark(door, t, team, b).await,
            None => {
                t.still()?;
                local::save(b)
            }
        }
    }

    /// In a team, one not on its list is not there.
    pub async fn delete(door: Door, t: &Ticket, id: &str) -> Result<()> {
        match t.team() {
            Some(team) => items::delete_bookmark(door, t, team, id).await,
            None => {
                t.still()?;
                local::delete(id)
            }
        }
    }

    /// A team's server takes one at a time: each in turn, past a failure, and
    /// the first failure is the answer.
    pub async fn delete_many(door: Door, t: &Ticket, ids: &[String]) -> Result<()> {
        let Some(team) = t.team() else {
            t.still()?;
            return local::delete_many(ids);
        };
        let mut first = None;
        for id in ids {
            if let Err(e) = items::delete_bookmark(door, t, team, id).await {
                first.get_or_insert(e);
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// This machine's own, for a personal profile's launch.
    pub fn mine() -> Result<Vec<Bookmark>> {
        local::list()
    }

    /// A team's, for its profile's launch: the team's list, or, for a member
    /// it is hidden from, what the profile's start brings.
    pub async fn for_start(team: &str, profile_id: &str) -> Vec<Bookmark> {
        if super::perm::allows(team, team_model::Action::See, &team_model::Target::team()) {
            return cache::bookmarks(team);
        }
        items::bookmarks_for(team, profile_id).await
    }

    /// Writes the bookmarks of `all` the folder takes into a profile's browser data.
    pub fn apply_to_profile(udd: &Path, folder: &str, all: &[Bookmark]) -> Result<usize> {
        local::apply_to_profile(udd, folder, all)
    }
}

pub mod extensions {
    use super::local::extensions as local;
    use super::{cache, items, team_now, CmdError, Door, Ticket};
    use anyhow::Result;
    use local::updates::Env;
    use std::path::{Path, PathBuf};

    pub use local::updates::{
        Done as UpdateDone, ExtensionUpdate, Linked as LinkDone, News as UpdateNews,
    };
    pub use local::{import_each, ExtensionEntry, Imported};

    /// Updates of a team's extensions come later (design v2).
    const TEAM_UPDATES_NOT_YET: &str = "not offered for a team's extensions yet";

    /// The Widevine CDM from Google's component update server into `cache`,
    /// through `proxy` (widevine.rs). The version put there; None when `have` is current.
    pub async fn fetch_widevine(
        proxy: Option<&super::proxy::ProxyEntry>,
        chrome: &str,
        have: Option<&str>,
        cache: &Path,
        background: bool,
    ) -> Result<Option<String>> {
        local::widevine::fetch(proxy, chrome, have, cache, background).await
    }

    pub fn list() -> Result<Vec<ExtensionEntry>> {
        match team_now() {
            Some(team) => Ok(cache::extensions(&team)),
            None => local::list(),
        }
    }

    /// In a team the files go up with it and are not kept in this machine's library.
    pub async fn import(door: Door, t: &Ticket, src: &Path) -> Result<ExtensionEntry> {
        import_as(door, t, src, false).await
    }

    /// One the space holds already is refused (`already_in_library`); `separate`
    /// adds it beside, in this machine's library, when its id would differ.
    pub async fn import_as(
        door: Door,
        t: &Ticket,
        src: &Path,
        separate: bool,
    ) -> Result<ExtensionEntry> {
        match t.team() {
            Some(team) => items::import_extension(door, t, team, src).await,
            None => {
                t.still()?;
                local::import_as(src, separate)
            }
        }
    }

    pub async fn import_url(door: Door, t: &Ticket, raw: &str) -> Result<ExtensionEntry> {
        import_url_as(door, t, raw, false).await
    }

    /// A Web Store link is read as strictly as the front reads it (SEC-08).
    pub async fn import_url_as(
        door: Door,
        t: &Ticket,
        raw: &str,
        separate: bool,
    ) -> Result<ExtensionEntry> {
        match t.team() {
            Some(team) => items::import_extension_url(door, t, team, raw).await,
            None => {
                t.still()?;
                let got = local::import_url_as(raw, separate).await?;
                // The download is slow: a switch made meanwhile is told, the files kept here.
                t.still()?;
                Ok(got)
            }
        }
    }

    /// In a team, one not on its list is not there.
    pub async fn delete(door: Door, t: &Ticket, id: &str) -> Result<()> {
        match t.team() {
            Some(team) => items::delete_extension(door, t, team, id).await,
            None => {
                t.still()?;
                // It may wait out a swap of the folder: off the async threads.
                let id = id.to_string();
                tokio::task::spawn_blocking(move || local::delete(&id)).await?
            }
        }
    }

    /// Where this machine keeps an extension's files, for a personal profile's launch.
    pub fn load_path(id: &str) -> Option<PathBuf> {
        local::load_path(id)
    }

    /// At launch, before any profile can start: half-done swaps settled, where
    /// each extension came from, approved updates applied.
    pub fn at_launch() {
        local::at_launch()
    }

    /// Before a personal profile starts: a swap of its extensions is waited
    /// out, and none starts until its browser is tracked (the hold drops).
    pub async fn begin_launch(profile_id: &str) -> Result<local::usage::Hold> {
        let ids = super::local::profile::load_raw(profile_id)?.meta.extensions;
        local::usage::begin_launch(profile_id, &ids).await
    }

    /// A browser closed: updates that waited for it may go in.
    pub fn profile_closed(profile_id: &str) {
        local::usage::profile_closed(profile_id)
    }

    /// A team profile's extensions, unpacked into its open copy at `into`;
    /// `profile` is its id and name.
    pub async fn unpack_for_team(
        team: &str,
        profile: (&str, &str),
        ids: &[String],
        into: &Path,
    ) -> Vec<PathBuf> {
        items::unpack_for_profile(team, profile, ids, into).await
    }

    /// Each library extension's update; none in a team yet.
    pub fn updates(engine: Option<String>) -> Result<Vec<ExtensionUpdate>> {
        if team_now().is_some() {
            return Ok(Vec::new());
        }
        Ok(local::updates::all(&Env::real(engine)?))
    }

    /// The Web Store asked about this machine's linked extensions.
    pub async fn check_updates(engine: Option<String>) -> Result<UpdateNews, String> {
        let env = Env::real(engine).map_err(|e| e.to_string())?;
        local::updates::check(&env).await
    }

    /// Whether a proxy is chosen for the Web Store (#154); without one nothing reaches it.
    pub fn store_proxy_chosen() -> bool {
        local::store_proxy_chosen()
    }

    /// When the store was last asked, unix seconds; 0 never.
    pub fn updates_checked_at() -> u64 {
        Env::real(None).map_or(0, |env| local::updates::load(&env.book).last_check_at)
    }

    pub async fn update(
        door: Door,
        t: &Ticket,
        id: &str,
        confirmed: bool,
        engine: Option<String>,
    ) -> Result<UpdateDone> {
        match t.team() {
            Some(team) => {
                super::doors::clear(door, team, &Default::default())?;
                Err(CmdError::NotOffered(TEAM_UPDATES_NOT_YET).into())
            }
            None => {
                t.still()?;
                local::updates::update(&Env::real(engine)?, id, confirmed).await
            }
        }
    }

    /// Links a library extension to its Web Store item, by its key or its files.
    pub async fn link_source(
        door: Door,
        t: &Ticket,
        id: &str,
        link: &str,
        confirmed: bool,
        engine: Option<String>,
    ) -> Result<LinkDone> {
        match t.team() {
            Some(team) => {
                super::doors::clear(door, team, &Default::default())?;
                Err(CmdError::NotOffered(TEAM_UPDATES_NOT_YET).into())
            }
            None => {
                t.still()?;
                local::updates::link(&Env::real(engine)?, id, link, confirmed).await
            }
        }
    }

    pub fn cancel_update(id: &str) -> Result<()> {
        local::updates::cancel(&Env::real(None)?, id)
    }

    pub fn skip_update(id: &str, version: &str) -> Result<()> {
        local::updates::skip(&Env::real(None)?, id, version)
    }

    /// Approved updates nobody holds any more, put in.
    pub fn retry_waiting() {
        match Env::real(None) {
            Ok(env) => local::updates::retry_waiting(&env, "while waiting"),
            Err(e) => eprintln!("[extensions] waiting updates not tried: {e:#}"),
        }
    }
}

pub mod automation {
    use super::local::automation as local;
    use super::{cache, items, team_now, CmdError, Door, Ticket};
    use anyhow::{Context, Result};

    #[cfg(feature = "automation")]
    pub use local::{Block, Branch};
    pub use local::{Bundle, Project};
    // Only the runner's tests build settings by hand.
    #[cfg(all(test, feature = "automation"))]
    pub use local::RunSettings;

    /// A team's come with this machine's own secret values in them.
    pub fn list() -> Result<Vec<Project>> {
        match team_now() {
            Some(team) => Ok(items::projects(&team)),
            None => local::list(),
        }
    }

    pub async fn create(door: Door, t: &Ticket, name: &str) -> Result<Project> {
        match t.team() {
            Some(team) => items::create_project(door, t, team, name).await,
            None => {
                t.still()?;
                local::create(name)
            }
        }
    }

    /// In a team, a secret value is kept on this machine and sent blank.
    pub async fn save(door: Door, t: &Ticket, project: Project) -> Result<Project> {
        match t.team() {
            Some(team) => items::save_project(door, t, team, project).await,
            None => {
                t.still()?;
                local::save(project)
            }
        }
    }

    pub async fn duplicate(door: Door, t: &Ticket, id: &str) -> Result<Project> {
        match t.team() {
            Some(team) => items::duplicate_project(door, t, team, id).await,
            None => {
                t.still()?;
                local::duplicate(id)
            }
        }
    }

    pub async fn delete(door: Door, t: &Ticket, id: &str) -> Result<()> {
        match t.team() {
            Some(team) => items::delete_project(door, t, team, id).await,
            None => {
                t.still()?;
                local::delete(id)
            }
        }
    }

    /// Taking a team's project out needs the team's TakeOut.
    pub fn export(id: &str) -> Result<Bundle> {
        let Some(team) = team_now() else {
            return local::export(id);
        };
        let project = cache::projects(&team)
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| CmdError::Missing(format!("no project {id} in this team")))?;
        if !super::perm::allows(
            &team,
            team_model::Action::TakeOut,
            &team_model::Target::team(),
        ) {
            let need = super::error::Need {
                right: "take_out",
                on: "team",
            };
            return Err(CmdError::Forbidden(need)).context("not allowed in this team");
        }
        Ok(local::bundle(project))
    }

    pub async fn import(door: Door, t: &Ticket, bundle: Bundle) -> Result<Project> {
        match t.team() {
            Some(team) => items::import_project(door, t, team, bundle).await,
            None => {
                t.still()?;
                local::import(bundle)
            }
        }
    }
}

pub mod trash {
    use super::local::trash as local;
    use super::profile::ProfileMeta;
    use super::{team_now, Ticket, NOT_IN_TEAM};
    use anyhow::Result;

    pub use local::TrashEntry;

    /// This machine's trash; a team shows none here.
    pub fn list() -> Result<Vec<TrashEntry>> {
        match team_now() {
            Some(_) => Ok(Vec::new()),
            None => local::list(),
        }
    }

    pub fn restore(t: &Ticket, id: &str) -> Result<ProfileMeta> {
        t.here(NOT_IN_TEAM)?;
        local::restore(id)
    }

    pub fn purge(t: &Ticket, id: &str) -> Result<()> {
        t.here(NOT_IN_TEAM)?;
        local::purge(id)
    }

    /// This machine's housekeeping, whichever space is in use.
    pub fn purge_expired() -> Result<usize> {
        local::purge_expired()
    }
}

pub mod cookies {
    use super::local::cookies as local;
    use super::perm::{Cookies, Granted};
    use anyhow::Result;

    pub use local::Cookie;

    pub fn export(pass: &Granted<Cookies>) -> Result<Vec<Cookie>> {
        let udd = super::profile::user_data_dir(pass.profile_id())?;
        local::export(&udd)
    }

    /// The profile must be stopped: a running browser writes over the import.
    pub fn import(pass: &Granted<Cookies>, cookies: &[Cookie]) -> Result<usize> {
        let udd = super::profile::user_data_dir(pass.profile_id())?;
        local::import(&udd, cookies)
    }
}

#[cfg(test)]
mod tests {
    use super::{folders, profile, Door};
    use crate::team::Space;
    use std::fs;

    #[tokio::test]
    async fn a_switch_and_a_launch_never_overlap() {
        let _serial = crate::migrate::serial();
        let _root = crate::store::test_root("switch-gate").with_config();
        let launching = crate::launch::Launching::start();
        let starting = super::switch(Space::Personal)
            .await
            .unwrap_err()
            .to_string();
        drop(launching);
        assert_eq!(starting, super::SWITCH_WHILE_STARTING);
        assert!(crate::migrate::hold());
        let moving = super::switch(Space::Personal)
            .await
            .unwrap_err()
            .to_string();
        crate::migrate::release();
        assert_eq!(moving, super::SWITCH_WHILE_MOVING);

        // A launch that comes while the space changes stops before it reads anything.
        let gate = super::Gate::take().unwrap();
        assert!(super::switching() && super::Gate::take().is_err());
        let launch = crate::launch::launch_profile("any", false, false).await;
        drop(gate);
        assert_eq!(
            launch.err().map(|e| e.to_string()).as_deref(),
            Some(super::LAUNCH_WHILE_SWITCHING)
        );
        assert!(!super::switching());
        assert_eq!(
            super::switch(Space::Personal).await.unwrap().space,
            Space::Personal
        );
    }

    fn put_profile(id: &str, folder: &str) {
        let body = serde_json::json!({ "_meta": { "id": id, "folder": folder } });
        fs::write(
            crate::store::profiles_dir()
                .unwrap()
                .join(format!("{id}.json")),
            body.to_string(),
        )
        .unwrap();
    }
    fn folder_of(id: &str) -> String {
        profile::load_raw(id).unwrap().meta.folder
    }
    fn here() -> super::Ticket {
        super::Ticket::now()
    }
    fn red() -> folders::FolderMeta {
        folders::FolderMeta {
            color: Some("red".into()),
            icon: "cart".into(),
        }
    }

    #[tokio::test]
    async fn applying_fingerprint_keeps_latest_metadata_and_refuses_a_stale_revision() {
        use serde_json::json;

        let _root = crate::store::test_root("fingerprint-apply").with_config();
        let fingerprint_id = "library-fingerprint";
        let original = serde_json::from_value(json!({
            "_meta": { "gpu_preset_id": fingerprint_id, "folder": "Before" },
            "name": "Linked profile",
            "timezone": "UTC",
            "icu_locale": "en-US",
            "noise": {
                "canvas": { "enabled": false, "seed": 456 },
                "audio": { "enabled": true, "seed": 789 }
            }
        }))
        .unwrap();
        let saved = profile::save(Door("profile_save"), &here(), original, Default::default())
            .await
            .unwrap();
        let id = saved.id.as_str();
        let preview = profile::load_raw(id).unwrap();

        profile::set_folder(Door("profile_set_folder"), &here(), id, "After")
            .await
            .unwrap();
        profile::touch_launched(id, None).unwrap();
        profile::add_runtime(id, 2000).unwrap();
        let launched_at = profile::load_raw(id).unwrap().meta.last_launched_at;

        let row = profile::apply_fingerprint(
            &here(),
            id,
            fingerprint_id,
            preview.meta.rev,
            r#"{"icu_locale":null,"noise":{"canvas":{"enabled":true}}}"#,
        )
        .unwrap();
        let stored = profile::load_raw(id).unwrap();
        let mut expected = preview.config;
        expected.insert("icu_locale".into(), json!(null));
        expected.get_mut("noise").unwrap()["canvas"]["enabled"] = json!(true);
        assert_eq!(stored.config, expected);
        assert_eq!(row.folder, "After");
        assert_eq!(stored.meta.folder, row.folder);
        assert_eq!(row.total_runtime_ms, 2000);
        assert_eq!(stored.meta.total_runtime_ms, row.total_runtime_ms);
        assert!(launched_at.is_some());
        assert_eq!(stored.meta.last_launched_at, launched_at);
        assert_eq!(stored.meta.rev, preview.meta.rev + 1);

        let path = crate::store::profiles_dir()
            .unwrap()
            .join(format!("{id}.json"));
        let before = fs::read(&path).unwrap();
        let err = profile::apply_fingerprint(
            &here(),
            id,
            fingerprint_id,
            preview.meta.rev,
            r#"{"noise":{"canvas":{"enabled":false}}}"#,
        )
        .unwrap_err();
        assert_eq!(err.to_string(), "fingerprint_apply_profile_changed");
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[tokio::test]
    async fn a_folder_rename_or_delete_takes_its_kept_entry_and_look_along() {
        let _root = crate::store::test_root("folder-facade").with_config();
        put_profile("fa1", "Ads");
        put_profile("fa2", "Ads");
        put_profile("fa3", "Other");
        folders::add(Door("folder_add"), &here(), "Ads")
            .await
            .unwrap();
        folders::set_meta(Door("folder_meta_set"), &here(), "Ads", red())
            .await
            .unwrap();

        assert_eq!(
            profile::rename_folder(Door("folder_rename"), &here(), "Ads", "Shops")
                .await
                .unwrap(),
            2
        );
        assert_eq!(folder_of("fa1"), "Shops");
        let s = folders::list().unwrap();
        assert_eq!(s.registry, ["Shops"]);
        assert_eq!(s.meta.get("Shops"), Some(&red()));
        assert!(!s.meta.contains_key("Ads"));

        // A folder only its profiles held stays unkept.
        assert_eq!(
            profile::rename_folder(Door("folder_rename"), &here(), "Other", "Else")
                .await
                .unwrap(),
            1
        );
        assert_eq!(folders::list().unwrap().registry, ["Shops"]);

        assert_eq!(
            profile::delete_folder(Door("folder_delete"), &here(), "Shops", false)
                .await
                .unwrap(),
            2
        );
        assert_eq!(folder_of("fa2"), "");
        assert_eq!(folders::list().unwrap(), folders::FolderState::default());
    }

    #[tokio::test]
    async fn an_unreadable_folder_hierarchy_refuses_before_changing_profiles_or_index() {
        let _root = crate::store::test_root("folder-broken").with_config();
        put_profile("fb1", "Ads");
        put_profile("fb2", "Shops");
        let path = crate::store::folders_path().unwrap();
        let profile_paths = ["fb1", "fb2"].map(|id| {
            crate::store::profiles_dir()
                .unwrap()
                .join(format!("{id}.json"))
        });
        let before = profile_paths.each_ref().map(|path| fs::read(path).unwrap());
        // Version 2 is supported now. An unknown future version and a broken
        // parents field must be preserved just as exactly as malformed JSON.
        for body in [
            "{not json",
            r#"{"version": 3, "registry": ["Ads"]}"#,
            r#"{"version":2,"registry":["Ads"],"parents":{"Child":42}}"#,
        ] {
            fs::write(&path, body).unwrap();
            for next in ["Ads2", "", "Ads"] {
                assert!(
                    profile::rename_folder(Door("folder_rename"), &here(), "Ads", next)
                        .await
                        .is_err()
                );
                assert_eq!(
                    profile_paths.each_ref().map(|path| fs::read(path).unwrap()),
                    before
                );
                assert_eq!(fs::read_to_string(&path).unwrap(), body);
            }
            for delete_profiles in [false, true] {
                assert!(profile::delete_folder(
                    Door("folder_delete"),
                    &here(),
                    "Shops",
                    delete_profiles
                )
                .await
                .is_err());
                assert_eq!(
                    profile_paths.each_ref().map(|path| fs::read(path).unwrap()),
                    before
                );
                assert_eq!(folder_of("fb2"), "Shops");
            }
            assert_eq!(fs::read_to_string(&path).unwrap(), body, "left as it was");
        }
    }

    #[tokio::test]
    async fn supported_folder_versions_allow_rename_and_delete_without_losing_children() {
        let _root = crate::store::test_root("folder-supported").with_config();
        let path = crate::store::folders_path().unwrap();
        for version in [1, 2] {
            put_profile("fv1", "Ads");
            put_profile("fv2", "Child");
            let parents = if version == 2 {
                serde_json::json!({ "Child": "Ads" })
            } else {
                serde_json::json!({})
            };
            fs::write(&path, serde_json::json!({"version":version,"registry":["Ads","Child"],"meta":{},"parents":parents}).to_string()).unwrap();
            assert_eq!(
                profile::rename_folder(Door("folder_rename"), &here(), "Ads", "Renamed")
                    .await
                    .unwrap(),
                1
            );
            assert_eq!(folder_of("fv1"), "Renamed");
            if version == 2 {
                assert_eq!(folders::list().unwrap().parents["Child"], "Renamed");
            }
            assert_eq!(
                profile::delete_folder(Door("folder_delete"), &here(), "Renamed", false)
                    .await
                    .unwrap(),
                1
            );
            assert_eq!(folder_of("fv1"), "");
            assert_eq!(folder_of("fv2"), "Child");
            let state = folders::list().unwrap();
            assert_eq!(state.registry, ["Child"]);
            assert!(state.parents.is_empty());
        }
    }
}
