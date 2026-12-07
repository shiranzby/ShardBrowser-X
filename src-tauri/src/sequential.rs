//! One batch, one live profile, using the launcher's existing lifecycle and a restricted page check.
use anyhow::{bail, Context, Result};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::watch;

const START_TIMEOUT: Duration = Duration::from_secs(90);
const NAV_TIMEOUT: Duration = Duration::from_secs(60);
const STOP_TIMEOUT: Duration = Duration::from_secs(20);
const GRACEFUL_CLOSE_TIMEOUT: Duration = Duration::from_secs(8);
const POLL: Duration = Duration::from_millis(100);
const MAX_BATCH: u32 = 1000;
const MAX_STEP_TIMEOUT: u64 = 600;
fn default_wait() -> u64 {
    15
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailurePolicy {
    #[default]
    Continue,
    Pause,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Config {
    pub start: Option<u32>,
    pub end: Option<u32>,
    pub profile_ids: Option<Vec<String>>,
    pub url: String,
    #[serde(default = "default_wait")]
    pub wait_seconds: u64,
    pub start_timeout_seconds: Option<u64>,
    pub navigation_timeout_seconds: Option<u64>,
    #[serde(default)]
    pub on_failure: FailurePolicy,
}
impl Config {
    fn validate(&self) -> Result<()> {
        match (self.start, self.end, &self.profile_ids) {
            (Some(start), Some(end), None) if start <= end && end - start < MAX_BATCH => {}
            (_, _, None) => bail!("select an ascending range of at most {MAX_BATCH} profiles"),
            (None, None, Some(ids)) if !ids.is_empty() && ids.len() <= MAX_BATCH as usize => {}
            (None, None, Some(_)) => bail!("select between 1 and {MAX_BATCH} profiles"),
            _ => bail!("submit either a numeric range or an ordered list of profile IDs"),
        }
        if !(1..=86400).contains(&self.wait_seconds) {
            bail!("wait must be between 1 and 86400 seconds");
        }
        for (step, timeout) in [
            ("startup", self.start_timeout_seconds),
            ("navigation", self.navigation_timeout_seconds),
        ] {
            if timeout.is_some_and(|seconds| !(1..=MAX_STEP_TIMEOUT).contains(&seconds)) {
                bail!("{step} timeout must be between 1 and {MAX_STEP_TIMEOUT} seconds");
            }
        }
        let u = url::Url::parse(&self.url).context("invalid website URL")?;
        if !matches!(u.scheme(), "http" | "https")
            || u.host_str().is_none()
            || !u.username().is_empty()
            || u.password().is_some()
        {
            bail!("use an absolute HTTP or HTTPS URL without embedded credentials");
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Item {
    pub name: String,
    pub id: Option<String>,
    pub error: Option<String>,
    #[serde(skip)]
    retry_index: Option<usize>,
}
fn resolve(cfg: &Config, profiles: &[(String, String)]) -> Result<Vec<Item>> {
    cfg.validate()?;
    if let Some(ids) = &cfg.profile_ids {
        let names: HashMap<_, _> = profiles
            .iter()
            .map(|(id, name)| (id.as_str(), name.as_str()))
            .collect();
        let mut seen = HashSet::new();
        return ids
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let name = names.get(id.as_str()).with_context(|| {
                    format!("profile at position {} is not in this space", index + 1)
                })?;
                if !seen.insert(id) {
                    bail!("profile at position {} is already in the queue", index + 1);
                }
                Ok(Item {
                    name: (*name).to_owned(),
                    id: Some(id.clone()),
                    error: None,
                    retry_index: None,
                })
            })
            .collect();
    }
    let start = cfg.start.expect("validated range");
    let end = cfg.end.expect("validated range");
    Ok((start..=end).map(|n| resolve_number(n, profiles)).collect())
}

fn resolve_number(n: u32, profiles: &[(String, String)]) -> Item {
    let mut matches = profiles.iter().filter(|(_, name)| {
        name.bytes().all(|c| c.is_ascii_digit()) && name.parse::<u32>().ok() == Some(n)
    });
    let error = match (matches.next(), matches.next()) {
        (Some((id, name)), None) => {
            return Item {
                name: name.clone(),
                id: Some(id.clone()),
                error: None,
                retry_index: None,
            };
        }
        (None, _) => "profile not found",
        _ => "ambiguous numeric name: rename duplicate profiles",
    };
    Item {
        name: format!("{n:03}"),
        id: None,
        error: Some(error.into()),
        retry_index: None,
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Record {
    pub name: String,
    pub status: String,
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_bytes: Option<NonZeroUsize>,
    #[serde(skip)]
    profile_id: Option<String>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct State {
    pub running: bool,
    pub phase: String,
    pub current: Option<String>,
    pub current_id: Option<String>,
    pub total: usize,
    pub completed: usize,
    pub failed: usize,
    pub retryable_failed: usize,
    pub results: Vec<Record>,
    pub error: Option<String>,
    pub archived: bool,
    pub history_save_failed: bool,
}

fn history_path() -> Result<PathBuf> {
    Ok(crate::store::config_root()?
        .join("automation-runs")
        .join("sequential-latest.json"))
}

fn active_path() -> Result<PathBuf> {
    Ok(crate::store::config_root()?
        .join("automation-runs")
        .join("sequential-active.json"))
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct PersistedRecord {
    name: String,
    status: String,
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content_bytes: Option<NonZeroUsize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile_id: Option<String>,
}

impl From<&Record> for PersistedRecord {
    fn from(record: &Record) -> Self {
        Self {
            name: record.name.clone(),
            status: record.status.clone(),
            error: record.error.clone(),
            content_bytes: record.content_bytes,
            profile_id: record.profile_id.clone(),
        }
    }
}

impl From<PersistedRecord> for Record {
    fn from(record: PersistedRecord) -> Self {
        Self {
            name: record.name,
            status: record.status,
            error: record.error,
            content_bytes: record.content_bytes,
            profile_id: record.profile_id,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
struct PersistedState {
    running: bool,
    phase: String,
    current: Option<String>,
    current_id: Option<String>,
    total: usize,
    completed: usize,
    failed: usize,
    retryable_failed: usize,
    results: Vec<PersistedRecord>,
    error: Option<String>,
    archived: bool,
    history_save_failed: bool,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            running: false,
            phase: String::new(),
            current: None,
            current_id: None,
            total: 0,
            completed: 0,
            failed: 0,
            retryable_failed: 0,
            results: Vec::new(),
            error: None,
            archived: false,
            history_save_failed: false,
        }
    }
}

impl From<&State> for PersistedState {
    fn from(state: &State) -> Self {
        Self {
            running: state.running,
            phase: state.phase.clone(),
            current: state.current.clone(),
            current_id: state.current_id.clone(),
            total: state.total,
            completed: state.completed,
            failed: state.failed,
            retryable_failed: state.retryable_failed,
            results: state.results.iter().map(PersistedRecord::from).collect(),
            error: state.error.clone(),
            archived: state.archived,
            history_save_failed: state.history_save_failed,
        }
    }
}

impl From<PersistedState> for State {
    fn from(state: PersistedState) -> Self {
        Self {
            running: state.running,
            phase: state.phase,
            current: state.current,
            current_id: state.current_id,
            total: state.total,
            completed: state.completed,
            failed: state.failed,
            retryable_failed: state.retryable_failed,
            results: state.results.into_iter().map(Record::from).collect(),
            error: state.error,
            archived: state.archived,
            history_save_failed: state.history_save_failed,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct PersistedRun {
    state: PersistedState,
    config: Config,
    plan: Vec<Item>,
}

#[derive(Clone, Debug)]
struct LoadedRun {
    state: State,
    config: Config,
    plan: Vec<Item>,
}

fn write_active(path: &Path, state: &State, config: &Config, plan: &[Item]) -> Result<()> {
    let parent = path
        .parent()
        .context("sequence state directory is missing")?;
    std::fs::create_dir_all(parent)?;
    let temp = path.with_extension("json.tmp");
    let file = std::fs::File::create(&temp)?;
    serde_json::to_writer(
        &file,
        &PersistedRun {
            state: state.into(),
            config: config.clone(),
            plan: plan.to_vec(),
        },
    )?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(temp, path)?;
    Ok(())
}

fn write_history(path: &Path, state: &State) -> Result<()> {
    let mut archived = state.clone();
    if archived.running {
        archived.phase = "interrupted".into();
    }
    archived.archived = true;
    archived.running = false;
    archived.current = None;
    archived.current_id = None;
    archived.retryable_failed = 0;
    std::fs::create_dir_all(
        path.parent()
            .context("sequence history directory is missing")?,
    )?;
    let temp = path.with_extension("json.tmp");
    let file = std::fs::File::create(&temp)?;
    serde_json::to_writer(&file, &archived)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(temp, path)?;
    Ok(())
}

fn read_active() -> Result<LoadedRun> {
    let path = active_path()?;
    let persisted: PersistedRun =
        serde_json::from_slice(&std::fs::read(path).context("no sequential batch to resume")?)?;
    let mut state: State = persisted.state.into();
    if state.running {
        state.running = false;
        state.phase = "interrupted".into();
        state.current = None;
        state.current_id = None;
    }
    Ok(LoadedRun {
        state,
        config: persisted.config,
        plan: persisted.plan,
    })
}

struct Run {
    state: Mutex<State>,
    stop: watch::Sender<bool>,
    native: Native,
    history: Option<PathBuf>,
    active: Option<PathBuf>,
    config: Option<Config>,
    plan: Option<Arc<[Item]>>,
}
impl Run {
    fn new(mut state: State) -> Self {
        state.running = true;
        state.phase = "starting".into();
        state.current = None;
        state.current_id = None;
        state.error = None;
        Self {
            state: Mutex::new(state),
            stop: watch::channel(false).0,
            native: Native::default(),
            history: None,
            active: None,
            config: None,
            plan: None,
        }
    }
    fn record(
        &self,
        item: Item,
        status: &str,
        error: Option<String>,
        content_bytes: Option<NonZeroUsize>,
    ) {
        // Cancelling a retry leaves its earlier failure available for a later attempt.
        if item.retry_index.is_some() && status == "cancelled" {
            return;
        }
        let record = Record {
            name: item.name,
            status: status.into(),
            error: error.or(item.error),
            content_bytes,
            profile_id: item.id,
        };
        self.change(|s| {
            if let Some(index) = item.retry_index {
                s.results[index] = record;
            } else {
                s.results.push(record);
            }
            s.completed = 0;
            s.failed = 0;
            for record in &s.results {
                match record.status.as_str() {
                    "completed" => s.completed += 1,
                    "failed" => s.failed += 1,
                    _ => {}
                }
            }
            s.retryable_failed = s.failed;
            self.save_active(s);
        });
    }
    fn save_active(&self, state: &mut State) {
        if let (Some(path), Some(config), Some(plan)) = (&self.active, &self.config, &self.plan) {
            state.history_save_failed = false;
            if let Err(error) = write_active(path, state, config, plan) {
                state.history_save_failed = true;
                eprintln!("[Automation] could not save sequence state: {error:#}");
            }
        }
    }
    fn finish_history(&self, state: &mut State) {
        // Keep the complete snapshot whenever the batch can still be resumed or
        // a failed row can be retried after the launcher restarts. The active
        // file is the only place that retains Config and the resolved plan.
        self.save_active(state);
        if let Some(path) = &self.history {
            if let Err(error) = write_history(path, state) {
                state.history_save_failed = true;
                eprintln!("[Automation] could not save sequence history: {error:#}");
                return;
            }
        }
        let completed_successfully = state.phase == "complete"
            && state.completed == state.total
            && state.failed == 0
            && state.retryable_failed == 0;
        if completed_successfully {
            if let Some(path) = &self.active {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    fn change(&self, f: impl FnOnce(&mut State)) {
        let snapshot = {
            let mut s = self.state.lock().unwrap();
            f(&mut s);
            s.clone()
        };
        if let Some(app) = crate::app_handle() {
            use tauri::Emitter;
            let _ = app.emit("sequential-progress", snapshot);
        }
    }
    fn phase(&self, name: &str, phase: &str) {
        eprintln!("[Automation] {name}: {phase}");
        self.change(|s| {
            s.current = Some(name.into());
            s.phase = phase.into();
        });
    }
}
#[derive(Clone)]
struct Batch {
    run: Arc<Run>,
    config: Config,
    space: crate::space::Ticket,
    plan: Arc<[Item]>,
}
fn slot() -> &'static Mutex<Option<Batch>> {
    static S: OnceLock<Mutex<Option<Batch>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}
fn state_in_space(space: &crate::space::Ticket) -> Option<State> {
    slot()
        .lock()
        .unwrap()
        .as_ref()
        .filter(|batch| &batch.space == space)
        .map(|batch| batch.run.state.lock().unwrap().clone())
}
#[cfg(all(test, feature = "automation"))]
pub fn status() -> State {
    state_in_space(&crate::space::Ticket::now()).unwrap_or_default()
}
pub fn active() -> bool {
    slot().lock().unwrap().as_ref().is_some_and(|batch| {
        let state = batch.run.state.lock().unwrap();
        state.running || state.current_id.is_some()
    })
}
tokio::task_local! { static OWNER: crate::space::Ticket; }
pub fn launch_allowed() -> bool {
    !active() || OWNER.try_with(|_| ()).is_ok()
}
// Shared with every launch: the batch admission check cannot race a manual/API launch.
pub fn launch_gate() -> &'static tokio::sync::Mutex<()> {
    static G: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    G.get_or_init(|| tokio::sync::Mutex::new(()))
}

trait Lifecycle: Send + Sync {
    fn start<'a>(&'a self, id: &'a str, url: &'a str) -> BoxFuture<'a, Result<()>>;
    fn navigate<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<NonZeroUsize>>;
    fn stop<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<()>>;
    fn running(&self, id: &str) -> bool;
}
#[derive(Default)]
struct Native {
    #[cfg(feature = "automation")]
    page: tokio::sync::Mutex<Option<PageReport>>,
}

#[cfg(feature = "automation")]
struct PageReport {
    receiver: tokio::sync::oneshot::Receiver<Result<NonZeroUsize>>,
    server: tokio::task::JoinHandle<()>,
}

#[cfg(feature = "automation")]
impl Drop for PageReport {
    fn drop(&mut self) {
        self.server.abort();
    }
}

#[cfg(feature = "automation")]
impl PageReport {
    async fn listen(url: &str) -> Result<(Self, crate::startup_page::Probe)> {
        use axum::{
            extract::Query,
            http::{header, HeaderMap, StatusCode},
            routing::post,
            Router,
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let probe = crate::startup_page::Probe {
            addr: listener.local_addr()?,
            nonce: uuid::Uuid::new_v4(),
            target: url::Url::parse(url)?,
        };
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let sender = Arc::new(Mutex::new(Some(sender)));
        let origin = format!("chrome-extension://{}", crate::startup_page::ID);
        let app = Router::new().route(
            &format!("/{}", probe.nonce),
            post(move |headers: HeaderMap, Query(query): Query<std::collections::HashMap<String, String>>| async move {
                if !headers
                    .get(header::ORIGIN)
                    .is_some_and(|value| value == origin.as_str())
                {
                    return StatusCode::FORBIDDEN;
                }
                let outcome = match query.get("outcome").map(String::as_str) {
                    Some("ok") => match query.get("bytes").and_then(|value| value.parse().ok()) {
                        Some(bytes) => Ok(bytes),
                        None => return StatusCode::BAD_REQUEST,
                    },
                    Some("unexpected_page_origin") => Err(anyhow::anyhow!("browser opened a different page origin")),
                    Some("unreadable_page") => Err(anyhow::anyhow!("browser page did not provide readable content")),
                    Some("page_check_failed") => Err(anyhow::anyhow!("browser could not check the page")),
                    _ => return StatusCode::BAD_REQUEST,
                };
                match sender.lock().unwrap().take() {
                    Some(sender) if !sender.is_closed() => {
                        let _ = sender.send(outcome);
                        StatusCode::NO_CONTENT
                    }
                    _ => StatusCode::GONE,
                }
            }),
        );
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok((Self { receiver, server }, probe))
    }
}

impl Lifecycle for Native {
    fn start<'a>(&'a self, id: &'a str, url: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            #[cfg(feature = "automation")]
            {
                // Use the launcher's space gate from the final ticket check
                // through the ordinary launch path.
                let _launching = crate::launch::Launching::start();
                OWNER.with(|space| space.read_current())?;
                let (report, probe) = PageReport::listen(url).await?;
                *self.page.lock().await = Some(report);
                if let Err(err) = crate::launch::launch_sequential(id, &probe).await {
                    self.page.lock().await.take();
                    return Err(err);
                }
                Ok(())
            }
            #[cfg(not(feature = "automation"))]
            {
                let _ = (id, url);
                bail!("automation is not enabled in this build")
            }
        })
    }
    fn navigate<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<NonZeroUsize>> {
        Box::pin(async move {
            #[cfg(feature = "automation")]
            {
                let mut page = self.page.lock().await;
                let report = page.as_mut().context("page check was not started")?;
                loop {
                    if !self.running(id) {
                        bail!("browser closed during navigation");
                    }
                    tokio::select! {
                        result = &mut report.receiver => return result.context("page check ended without readable content")?,
                        _ = tokio::time::sleep(POLL) => {}
                    }
                }
            }
            #[cfg(not(feature = "automation"))]
            {
                let _ = id;
                bail!("automation is not enabled in this build")
            }
        })
    }
    fn stop<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            #[cfg(feature = "automation")]
            self.page.lock().await.take();
            close_profile(id).await
        })
    }
    fn running(&self, id: &str) -> bool {
        crate::process::Tracker::shared().is_running(id)
    }
}

async fn close_profile(id: &str) -> Result<()> {
    let tracker = crate::process::Tracker::shared();
    tracker.request_graceful_close(id).await;
    // Give the browser a grace window to exit cleanly and flush cookies/storage,
    // then escalate to kill so a wedged process does not exhaust STOP_TIMEOUT.
    let escalate_at = tokio::time::Instant::now() + GRACEFUL_CLOSE_TIMEOUT;
    let mut escalated = false;
    while !tracker.is_idle() {
        if !escalated && tokio::time::Instant::now() >= escalate_at && tracker.is_running(id) {
            escalated = true;
            let _ = tracker.kill(id).await;
        }
        tokio::time::sleep(POLL).await;
    }
    Ok(())
}
async fn cancel(rx: &mut watch::Receiver<bool>) {
    loop {
        if *rx.borrow_and_update() {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}
async fn step<T>(
    rx: &mut watch::Receiver<bool>,
    limit: Duration,
    op: &str,
    f: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! { biased;
        _ = cancel(rx) => bail!("cancelled"),
        result = tokio::time::timeout(limit, f) => result.with_context(|| format!("{op} timed out"))?,
    }
}
async fn drive<L: Lifecycle>(run: Arc<Run>, cfg: Config, items: Vec<Item>, life: &L) {
    let mut rx = run.stop.subscribe();
    let start_timeout = cfg
        .start_timeout_seconds
        .map_or(START_TIMEOUT, Duration::from_secs);
    let navigation_timeout = cfg
        .navigation_timeout_seconds
        .map_or(NAV_TIMEOUT, Duration::from_secs);
    let mut fatal = None;
    let mut previous_failed = false;
    for item in items {
        if *rx.borrow() {
            break;
        }
        if previous_failed && cfg.on_failure == FailurePolicy::Pause {
            break;
        }
        let Some(id) = item.id.as_deref() else {
            run.record(item, "failed", None, None);
            previous_failed = true;
            continue;
        };
        run.change(|s| s.current_id = Some(id.into()));
        let mut content_bytes = None;
        let result: Result<()> = async {
            run.phase(&item.name, "starting");
            step(
                &mut rx,
                start_timeout,
                "startup/readiness",
                life.start(id, &cfg.url),
            )
            .await?;
            run.phase(&item.name, "navigating");
            content_bytes =
                Some(step(&mut rx, navigation_timeout, "navigation", life.navigate(id)).await?);
            run.phase(&item.name, &format!("waiting {} seconds", cfg.wait_seconds));
            step(
                &mut rx,
                Duration::from_secs(cfg.wait_seconds + 2),
                "wait",
                async {
                    let until = tokio::time::Instant::now() + Duration::from_secs(cfg.wait_seconds);
                    while tokio::time::Instant::now() < until {
                        if !life.running(id) {
                            bail!("browser closed before wait finished");
                        }
                        tokio::time::sleep(
                            POLL.min(until.saturating_duration_since(tokio::time::Instant::now())),
                        )
                        .await;
                    }
                    Ok(())
                },
            )
            .await
        }
        .await;
        run.phase(&item.name, "stopping");
        // Cleanup is not cancelled: Stop must wait for the owned child to exit.
        let cleanup = tokio::time::timeout(STOP_TIMEOUT, life.stop(id)).await;
        let error = match cleanup {
            Ok(Ok(())) if !life.running(id) => result.err().map(|e| format!("{e:#}")),
            other => {
                let e = format!("shutdown could not be confirmed ({other:?}); batch halted, close this profile before retrying");
                fatal = Some(e.clone());
                Some(e)
            }
        };
        if fatal.is_none() || !life.running(id) {
            run.change(|s| s.current_id = None);
        }
        let stopped = *rx.borrow();
        if let Some(e) = &error {
            eprintln!("[Automation] {}: {e}", item.name);
        }
        let status = if fatal.is_some() {
            "failed"
        } else if stopped {
            "cancelled"
        } else if error.is_some() {
            "failed"
        } else {
            "completed"
        };
        run.record(item, status, error, content_bytes);
        if fatal.is_some() || stopped {
            break;
        }
        previous_failed = status == "failed";
    }
    run.change(|s| {
        s.running = false;
        if fatal.is_none() {
            s.current = None;
        }
        s.phase = if fatal.is_some() {
            "cleanup failed"
        } else if *rx.borrow() {
            "stopped"
        } else if s.completed + s.failed < s.total {
            "paused"
        } else {
            "complete"
        }
        .into();
        s.error = fatal;
        run.finish_history(s);
    });
}
#[tauri::command]
pub async fn sequential_status(include_history: Option<bool>) -> State {
    let space = crate::space::Ticket::now();
    if let Some(state) = state_in_space(&space) {
        return state;
    }
    if include_history != Some(true) || space.team().is_some() {
        return State::default();
    }
    let Ok(active) = active_path() else {
        return State::default();
    };
    let active_state = tokio::fs::read(&active)
        .await
        .ok()
        .and_then(|bytes| serde_json::from_slice::<PersistedRun>(&bytes).ok())
        .map(|persisted| {
            let mut state: State = persisted.state.into();
            if state.running {
                state.running = false;
                state.phase = "interrupted".into();
                state.current = None;
                state.current_id = None;
            }
            state
        });
    let history = match history_path() {
        Ok(path) => tokio::fs::read(path).await.ok(),
        Err(_) => None,
    };
    if space.read_current().is_err() {
        return State::default();
    }
    state_in_space(&space).unwrap_or_else(|| {
        active_state
            .or_else(|| history.and_then(|bytes| serde_json::from_slice(&bytes).ok()))
            .unwrap_or_default()
    })
}
#[tauri::command]
pub async fn sequential_start(config: Config) -> Result<(), String> {
    start(config).await.map_err(|e| format!("{e:#}"))
}
// Call while holding the shared launch gate so no other launcher can slip through.
fn admit() -> Result<()> {
    if !cfg!(feature = "automation") {
        bail!("automation is not enabled in this build");
    }
    if crate::safe_close::active() {
        bail!("ShyShard is closing.");
    }
    if active() {
        bail!("a sequential batch is already running");
    }
    if crate::migrate::in_progress() {
        bail!("wait for data migration to finish");
    }
    if crate::launch::in_flight() != 0 || !crate::process::Tracker::shared().is_idle() {
        bail!("close all profiles before starting a sequential batch");
    }
    #[cfg(feature = "automation")]
    if crate::runner::all().iter().any(|r| r.running) {
        bail!("stop other automation projects first");
    }
    // User switches must not bypass the startup helper or replace its profile.
    for a in crate::settings::parse_extra_args(&crate::settings::load()?.extra_args) {
        let raw = a.trim().split('=').next().unwrap_or_default();
        if raw.starts_with(['-', '/']) {
            let flag = raw.trim_start_matches(['-', '/']).to_ascii_lowercase();
            if matches!(
                flag.as_str(),
                "user-data-dir"
                    | "profile-directory"
                    | "incognito"
                    | "guest"
                    | "remote-debugging-port"
                    | "remote-debugging-pipe"
                    | "disable-extensions"
                    | "disable-extensions-except"
                    | "load-extension"
                    | "headless"
                    | "no-startup-window"
            ) {
                bail!("remove conflicting extra launch argument: {a}");
            }
        }
    }
    Ok(())
}
async fn start(config: Config) -> Result<()> {
    let _gate = launch_gate().lock().await;
    admit()?;
    let space = crate::space::Ticket::now();
    let profiles = profile_names()?;
    let plan: Arc<[Item]> = resolve(&config, &profiles)?.into();
    space.read_current()?;
    let state = State {
        total: plan.len(),
        ..State::default()
    };
    let items = plan.to_vec();
    spawn(config, space, plan, state, items);
    Ok(())
}

fn profile_names() -> Result<Vec<(String, String)>> {
    Ok(crate::space::profile::list_all()?
        .into_iter()
        .map(|p| (p.id, p.name))
        .collect())
}

fn spawn(
    config: Config,
    space: crate::space::Ticket,
    plan: Arc<[Item]>,
    state: State,
    items: Vec<Item>,
) {
    let mut run = Run::new(state);
    if space.team().is_none() {
        run.history = history_path().ok();
        run.active = active_path().ok();
        run.config = Some(config.clone());
        run.plan = Some(plan.clone());
        run.save_active(&mut run.state.lock().unwrap());
    }
    let run = Arc::new(run);
    *slot().lock().unwrap() = Some(Batch {
        run: run.clone(),
        config: config.clone(),
        space: space.clone(),
        plan,
    });
    tokio::spawn(OWNER.scope(space, async move {
        drive(run.clone(), config, items, &run.native).await;
    }));
}

fn retry_items(
    state: &State,
    plan: &[Item],
    range_start: Option<u32>,
    profiles: &[(String, String)],
) -> Vec<Item> {
    if state.archived {
        return Vec::new();
    }
    // A rename cannot move an already assigned profile into another slot.
    let assigned: HashSet<_> = plan
        .iter()
        .filter_map(|item| item.id.as_deref())
        .chain(state.results.iter().filter_map(|r| r.profile_id.as_deref()))
        .collect();
    state
        .results
        .iter()
        .enumerate()
        .filter_map(|(index, result)| {
            if result.status != "failed" {
                return None;
            }
            let mut item = if let Some(id) = &result.profile_id {
                Item {
                    name: result.name.clone(),
                    id: Some(id.clone()),
                    error: None,
                    retry_index: None,
                }
            } else if range_start.is_none() {
                let Some(planned) = plan.get(index) else {
                    return None;
                };
                // `Record::profile_id` is intentionally omitted from the
                // public state JSON. The persisted plan still carries the
                // stable ID for explicit queues, so use the same slot when a
                // batch is retried after a restart.
                Item {
                    name: result.name.clone(),
                    id: planned.id.clone(),
                    error: planned.error.clone(),
                    retry_index: None,
                }
            } else {
                let mut item = resolve_number(range_start? + index as u32, profiles);
                if item.id.as_deref().is_some_and(|id| assigned.contains(id)) {
                    item.id = None;
                    item.error = Some("profile is already in the queue".into());
                }
                item
            };
            item.retry_index = Some(index);
            Some(item)
        })
        .collect()
}

#[tauri::command]
pub async fn sequential_retry_failed() -> Result<(), String> {
    retry_failed().await.map_err(|e| format!("{e:#}"))
}

async fn retry_failed() -> Result<()> {
    let _gate = launch_gate().lock().await;
    admit()?;
    let batch = slot().lock().unwrap().clone();
    let (config, space, plan, state) = if let Some(batch) = batch {
        batch.space.read_current()?;
        (
            batch.config,
            batch.space,
            batch.plan,
            batch.run.state.lock().unwrap().clone(),
        )
    } else {
        let space = crate::space::Ticket::now();
        if space.team().is_some() {
            bail!("no sequential batch to retry");
        }
        space.read_current()?;
        let persisted = read_active()?;
        (
            persisted.config,
            space,
            Arc::from(persisted.plan),
            persisted.state,
        )
    };
    let profiles = if config.start.is_some()
        && state
            .results
            .iter()
            .any(|r| r.status == "failed" && r.profile_id.is_none())
    {
        profile_names()?
    } else {
        Vec::new()
    };
    let items = retry_items(&state, &plan, config.start, &profiles);
    if items.is_empty() {
        bail!("no failed profiles to retry");
    }
    spawn(config, space, plan, state, items);
    Ok(())
}

fn unfinished_items(plan: &[Item], state: &mut State) -> Vec<Item> {
    // Only the last row can be cancelled. Keep all completed and failed rows
    // and start again at the cancelled profile, followed by the unstarted ones.
    let processed = (state.completed + state.failed).min(plan.len());
    state.results.truncate(processed);
    plan[processed..].to_vec()
}

#[tauri::command]
pub async fn sequential_resume() -> Result<(), String> {
    resume().await.map_err(|e| format!("{e:#}"))
}

async fn resume() -> Result<()> {
    let _gate = launch_gate().lock().await;
    admit()?;
    let existing = slot().lock().unwrap().clone();
    let (config, space, plan, mut state) = if let Some(batch) = existing {
        batch.space.read_current()?;
        (
            batch.config,
            batch.space,
            batch.plan,
            batch.run.state.lock().unwrap().clone(),
        )
    } else {
        let space = crate::space::Ticket::now();
        if space.team().is_some() {
            bail!("no sequential batch to resume");
        }
        space.read_current()?;
        let persisted = read_active()?;
        (
            persisted.config,
            space,
            Arc::from(persisted.plan),
            persisted.state,
        )
    };
    let items = unfinished_items(&plan, &mut state);
    if items.is_empty() {
        bail!("no unfinished profiles to resume");
    }
    spawn(config, space, plan, state, items);
    Ok(())
}
pub async fn stop_and_wait() -> Result<()> {
    let run = slot()
        .lock()
        .unwrap()
        .as_ref()
        .map(|batch| batch.run.clone());
    let Some(run) = run else {
        return Ok(());
    };
    run.stop.send_replace(true);
    tokio::time::timeout(STOP_TIMEOUT + Duration::from_secs(5), async {
        while run.state.lock().unwrap().running {
            tokio::time::sleep(POLL).await;
        }
    })
    .await
    .context("still stopping the batch")?;
    let _gate = launch_gate().lock().await;
    let current_id = run.state.lock().unwrap().current_id.clone();
    if let Some(id) = current_id {
        tokio::time::timeout(STOP_TIMEOUT, run.native.stop(&id))
            .await
            .context("shutdown retry timed out")??;
        if crate::process::Tracker::shared().is_running(&id) {
            bail!("profile {id} is still running");
        }
        run.change(|s| {
            s.error = None;
            s.current = None;
            s.current_id = None;
            s.phase = "stopped".into();
            run.finish_history(s);
        });
    }
    Ok(())
}
#[tauri::command]
pub async fn sequential_stop() -> Result<(), String> {
    stop_and_wait().await.map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> Config {
        Config {
            start: Some(1),
            end: Some(50),
            profile_ids: None,
            url: "https://example.com".into(),
            wait_seconds: 15,
            start_timeout_seconds: None,
            navigation_timeout_seconds: None,
            on_failure: FailurePolicy::Continue,
        }
    }
    fn run(total: usize) -> Arc<Run> {
        Arc::new(Run::new(State {
            total,
            ..State::default()
        }))
    }

    #[test]
    fn active_snapshot_round_trips_the_resume_inputs() -> Result<()> {
        let _root = crate::store::test_root("sequential-active-round-trip");
        let path = active_path()?;
        let cfg = Config {
            start: None,
            end: None,
            profile_ids: Some(vec!["uuid-1".into(), "uuid-2".into()]),
            ..config()
        };
        let plan = resolve(&cfg, &profiles())?;
        let state = State {
            phase: "paused".into(),
            total: plan.len(),
            completed: 1,
            failed: 1,
            retryable_failed: 1,
            results: vec![Record {
                name: "001".into(),
                status: "failed".into(),
                error: Some("navigation failed".into()),
                content_bytes: None,
                profile_id: Some("uuid-1".into()),
            }],
            ..State::default()
        };

        write_active(&path, &state, &cfg, &plan)?;
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        assert_eq!(
            saved["state"]["results"][0]["profile_id"],
            serde_json::json!("uuid-1")
        );
        let persisted = read_active()?;
        assert_eq!(persisted.config.url, cfg.url);
        assert_eq!(persisted.config.start, cfg.start);
        assert_eq!(persisted.plan.len(), plan.len());
        assert_eq!(persisted.plan[0].id, plan[0].id);
        assert_eq!(persisted.state.phase, "paused");
        assert_eq!(persisted.state.results[0].status, "failed");
        assert_eq!(
            retry_items(
                &persisted.state,
                &persisted.plan,
                persisted.config.start,
                &[]
            )[0]
            .id
            .as_deref(),
            Some("uuid-1")
        );
        Ok(())
    }

    #[test]
    fn old_active_snapshot_without_profile_ids_uses_the_persisted_plan() -> Result<()> {
        let _root = crate::store::test_root("sequential-active-legacy");
        let path = active_path()?;
        let cfg = Config {
            start: None,
            end: None,
            profile_ids: Some(vec!["uuid-1".into(), "uuid-2".into()]),
            ..config()
        };
        let plan = resolve(&cfg, &profiles())?;
        let state = State {
            phase: "paused".into(),
            total: plan.len(),
            completed: 1,
            failed: 1,
            retryable_failed: 1,
            results: vec![Record {
                name: "001".into(),
                status: "failed".into(),
                error: Some("navigation failed".into()),
                content_bytes: None,
                profile_id: Some("uuid-1".into()),
            }],
            ..State::default()
        };

        let mut saved = serde_json::to_value(PersistedRun {
            state: (&state).into(),
            config: cfg,
            plan: plan.clone(),
        })?;
        saved["state"]["results"][0]
            .as_object_mut()
            .expect("record must serialize as an object")
            .remove("profile_id");
        std::fs::create_dir_all(path.parent().expect("active path has a parent"))?;
        std::fs::write(&path, serde_json::to_vec(&saved)?)?;

        let persisted = read_active()?;
        assert!(persisted.state.results[0].profile_id.is_none());
        assert_eq!(
            retry_items(
                &persisted.state,
                &persisted.plan,
                persisted.config.start,
                &[]
            )[0]
            .id
            .as_deref(),
            Some("uuid-1")
        );
        Ok(())
    }

    #[test]
    fn finish_history_keeps_recoverable_batches_and_clears_successful_batches() -> Result<()> {
        let _root = crate::store::test_root("sequential-active-retention");
        let cfg = config();
        let plan = resolve(&cfg, &profiles())?;
        let active = active_path()?;
        let history = history_path()?;

        let mut run = Run::new(State {
            phase: "stopped".into(),
            running: false,
            total: plan.len(),
            failed: 1,
            retryable_failed: 1,
            results: vec![Record {
                name: "001".into(),
                status: "failed".into(),
                error: Some("startup failed".into()),
                content_bytes: None,
                profile_id: Some("uuid-1".into()),
            }],
            ..State::default()
        });
        run.active = Some(active.clone());
        run.history = Some(history.clone());
        run.config = Some(cfg.clone());
        run.plan = Some(Arc::from(plan.clone()));
        let mut state = run.state.lock().unwrap().clone();
        state.running = false;
        state.phase = "stopped".into();
        run.finish_history(&mut state);
        assert!(active.exists());
        let persisted = read_active()?;
        assert_eq!(persisted.state.failed, 1);

        let mut complete = Run::new(State {
            phase: "complete".into(),
            running: false,
            total: plan.len(),
            completed: plan.len(),
            results: plan
                .iter()
                .map(|item| Record {
                    name: item.name.clone(),
                    status: "completed".into(),
                    error: None,
                    content_bytes: NonZeroUsize::new(42),
                    profile_id: item.id.clone(),
                })
                .collect(),
            ..State::default()
        });
        complete.active = Some(active.clone());
        complete.history = Some(history);
        complete.config = Some(cfg);
        complete.plan = Some(Arc::from(plan));
        let mut state = complete.state.lock().unwrap().clone();
        state.running = false;
        state.phase = "complete".into();
        state.completed = state.total;
        state.failed = 0;
        state.retryable_failed = 0;
        complete.finish_history(&mut state);
        assert!(!active.exists());
        Ok(())
    }

    #[test]
    fn latest_history_keeps_page_results_without_resuming_an_interrupted_run() -> Result<()> {
        let _root = crate::store::test_root("sequential-history");
        let path = history_path()?;
        let mut state = State {
            running: true,
            phase: "navigating".into(),
            current: Some("002".into()),
            current_id: Some("id-2".into()),
            total: 2,
            completed: 1,
            results: vec![Record {
                name: "001".into(),
                status: "completed".into(),
                error: None,
                content_bytes: NonZeroUsize::new(317),
                profile_id: Some("id-1".into()),
            }],
            ..State::default()
        };

        write_history(&path, &state)?;
        let saved: State = serde_json::from_slice(&std::fs::read(&path)?)?;
        assert!(saved.archived);
        assert!(!saved.running);
        assert!(saved.current_id.is_none());
        assert_eq!(saved.phase, "interrupted");
        assert_eq!(saved.results[0].content_bytes, NonZeroUsize::new(317));

        state.running = false;
        state.phase = "paused".into();
        state.completed = 0;
        state.failed = 1;
        state.retryable_failed = 1;
        state.results[0].status = "failed".into();
        state.results[0].error = Some("profile stopped unexpectedly".into());
        write_history(&path, &state)?;
        let saved: State = serde_json::from_slice(&std::fs::read(&path)?)?;
        assert_eq!(saved.phase, "paused");
        assert_eq!(saved.retryable_failed, 0);
        assert_eq!(saved.results[0].error, state.results[0].error);
        assert!(retry_items(&saved, &[], None, &[]).is_empty());
        Ok(())
    }

    fn profiles() -> Vec<(String, String)> {
        (1..=50)
            .rev()
            .map(|i| (format!("uuid-{i}"), format!("{i:03}")))
            .collect()
    }
    #[test]
    fn numeric_range_resolves_ids_not_names() {
        let plan = resolve(&config(), &profiles()).unwrap();
        assert_eq!(plan.len(), 50);
        for (i, p) in plan.iter().enumerate() {
            assert_eq!(p.id.as_deref(), Some(format!("uuid-{}", i + 1).as_str()));
        }
        for i in [1, 2, 9, 10, 50] {
            assert_eq!(plan[i - 1].name, format!("{i:03}"));
        }
    }
    #[test]
    fn explicit_queue_keeps_selected_ids_in_order() -> Result<()> {
        let known = [
            ("id-a".to_owned(), "Same name".to_owned()),
            ("id-b".to_owned(), "Same name".to_owned()),
        ];
        let mut cfg: Config = serde_json::from_str(
            r#"{"profile_ids":["id-b","id-a"],"url":"https://example.com","start_timeout_seconds":20,"navigation_timeout_seconds":30}"#,
        )?;
        let plan = resolve(&cfg, &known)?;
        assert_eq!(
            plan.iter().map(|p| p.id.as_deref()).collect::<Vec<_>>(),
            [Some("id-b"), Some("id-a")]
        );
        assert!(plan.iter().all(|p| p.name == "Same name"));
        assert_eq!(cfg.start_timeout_seconds, Some(20));
        assert_eq!(cfg.navigation_timeout_seconds, Some(30));
        cfg.start = Some(1);
        assert!(resolve(&cfg, &known).is_err());
        cfg.start = None;
        cfg.profile_ids = Some(vec!["id-b".into(), "id-b".into()]);
        assert!(resolve(&cfg, &known).is_err());
        cfg.profile_ids = Some(vec!["unknown".into()]);
        assert!(resolve(&cfg, &known).is_err());
        Ok(())
    }
    #[test]
    fn missing_and_ambiguous_names_are_explicit() {
        let p = resolve(
            &config(),
            &[
                ("a".into(), "001".into()),
                ("b".into(), "1".into()),
                ("c".into(), "010".into()),
            ],
        )
        .unwrap();
        assert!(p[0].error.as_ref().unwrap().contains("ambiguous"));
        assert!(p[1].error.as_ref().unwrap().contains("not found"));
        assert_eq!(p[9].id.as_deref(), Some("c"));
    }
    #[test]
    fn rejects_bad_ranges_urls_and_waits() {
        let mut c = config();
        for url in [
            "example.com",
            "file:///tmp/a",
            "javascript:alert(1)",
            "https://user:secret@example.com",
        ] {
            c.url = url.into();
            assert!(c.validate().is_err());
        }
        c = config();
        c.start = Some(51);
        assert!(c.validate().is_err());
        c = config();
        c.end = Some(1001);
        assert!(c.validate().is_err());
        c = config();
        for wait in [0, 86401, u64::MAX] {
            c.wait_seconds = wait;
            assert!(c.validate().is_err());
        }
        let mut c: Config =
            serde_json::from_str(r#"{"start":1,"end":50,"url":"https://example.com"}"#).unwrap();
        assert_eq!(c.wait_seconds, 15);
        assert!(c.validate().is_ok());
        assert!(c.start_timeout_seconds.is_none());
        assert!(c.navigation_timeout_seconds.is_none());
        c.start_timeout_seconds = Some(0);
        assert!(c.validate().is_err());
        c.start_timeout_seconds = None;
        c.navigation_timeout_seconds = Some(MAX_STEP_TIMEOUT + 1);
        assert!(c.validate().is_err());
    }

    struct Fake {
        run: Arc<Run>,
        events: Mutex<Vec<String>>,
        live: Mutex<Option<String>>,
        fail: Option<&'static str>,
        cancel_at: Option<(&'static str, &'static str)>,
    }

    impl Fake {
        fn new(run: &Arc<Run>) -> Self {
            Self {
                run: run.clone(),
                events: Mutex::new(Vec::new()),
                live: Mutex::new(None),
                fail: None,
                cancel_at: None,
            }
        }

        async fn event(&self, phase: &'static str, id: &str) -> Result<()> {
            self.events.lock().unwrap().push(format!("{phase}:{id}"));
            if self.cancel_at == Some((phase, id)) {
                self.run.stop.send_replace(true);
                std::future::pending::<()>().await;
            }
            if self.fail == Some(phase) && (id == "uuid-2" || phase == "stop") {
                bail!("{phase} failed");
            }
            Ok(())
        }
    }

    impl Lifecycle for Fake {
        fn start<'a>(&'a self, id: &'a str, _url: &'a str) -> BoxFuture<'a, Result<()>> {
            Box::pin(async move {
                assert!(self.live.lock().unwrap().replace(id.into()).is_none());
                self.event("start", id).await
            })
        }

        fn navigate<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<NonZeroUsize>> {
            Box::pin(async move {
                self.event("navigate", id).await?;
                Ok(NonZeroUsize::new(42).unwrap())
            })
        }

        fn stop<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<()>> {
            Box::pin(async move {
                self.event("stop", id).await?;
                self.live.lock().unwrap().take();
                Ok(())
            })
        }

        fn running(&self, id: &str) -> bool {
            self.live.lock().unwrap().as_deref() == Some(id)
        }
    }

    #[tokio::test]
    async fn all_fifty_are_strictly_sequential() {
        let run = run(50);
        let fake = Fake::new(&run);
        let mut c = config();
        let plan = resolve(&c, &profiles()).unwrap();
        c.wait_seconds = 0; // No wall-clock delay in the lifecycle test.
        drive(run.clone(), c, plan, &fake).await;
        assert_eq!(run.state.lock().unwrap().completed, 50);
        let events = fake.events.lock().unwrap();
        for i in 1..=50 {
            assert_eq!(
                &events[(i - 1) * 3..i * 3],
                &[
                    format!("start:uuid-{i}"),
                    format!("navigate:uuid-{i}"),
                    format!("stop:uuid-{i}")
                ]
            );
        }
        assert!(fake.live.lock().unwrap().is_none());
    }
    #[tokio::test]
    async fn failures_clean_up_and_continue() {
        for phase in ["start", "navigate"] {
            let run = run(3);
            let mut fake = Fake::new(&run);
            fake.fail = Some(phase);
            let mut c = config();
            c.end = Some(3);
            let plan = resolve(&c, &profiles()).unwrap();
            c.wait_seconds = 0;
            drive(run.clone(), c, plan, &fake).await;
            let s = run.state.lock().unwrap();
            assert_eq!((s.completed, s.failed), (2, 1));
            let events = fake.events.lock().unwrap();
            let stop = events.iter().position(|e| e == "stop:uuid-2").unwrap();
            let next = events.iter().position(|e| e == "start:uuid-3").unwrap();
            assert!(stop < next);
            assert!(fake.live.lock().unwrap().is_none());
        }
    }
    #[tokio::test]
    async fn pause_on_failure_closes_the_profile_before_resuming_the_queue() -> Result<()> {
        let initial = run(3);
        let mut failing = Fake::new(&initial);
        failing.fail = Some("navigate");
        let mut cfg = config();
        cfg.end = Some(3);
        cfg.on_failure = FailurePolicy::Pause;
        let plan = resolve(&cfg, &profiles())?;
        cfg.wait_seconds = 0;
        drive(initial.clone(), cfg.clone(), plan.clone(), &failing).await;

        let state = initial.state.lock().unwrap().clone();
        assert_eq!(state.phase, "paused");
        assert_eq!(
            (state.completed, state.failed, state.retryable_failed),
            (1, 1, 1)
        );
        assert!(state.current_id.is_none());
        assert!(failing.live.lock().unwrap().is_none());
        assert_eq!(
            failing.events.lock().unwrap().last().unwrap(),
            "stop:uuid-2"
        );

        let failed = retry_items(&state, &plan, cfg.start, &[]);
        let retried = Arc::new(Run::new(state));
        let retry = Fake::new(&retried);
        drive(retried.clone(), cfg.clone(), failed, &retry).await;
        assert_eq!(
            *retry.events.lock().unwrap(),
            ["start:uuid-2", "navigate:uuid-2", "stop:uuid-2"]
        );
        let mut state = retried.state.lock().unwrap().clone();
        assert_eq!(state.phase, "paused");
        assert_eq!((state.completed, state.failed), (2, 0));

        let pending = unfinished_items(&plan, &mut state);
        let resumed = Arc::new(Run::new(state));
        let finishing = Fake::new(&resumed);
        drive(resumed.clone(), cfg, pending, &finishing).await;
        assert_eq!(
            *finishing.events.lock().unwrap(),
            ["start:uuid-3", "navigate:uuid-3", "stop:uuid-3"]
        );
        let state = resumed.state.lock().unwrap();
        assert_eq!(state.phase, "complete");
        assert_eq!(
            (state.completed, state.failed, state.retryable_failed),
            (3, 0, 0)
        );
        Ok(())
    }

    #[tokio::test]
    async fn retry_updates_only_the_failed_profile_in_place() -> Result<()> {
        let initial = run(3);
        let mut fake = Fake::new(&initial);
        fake.fail = Some("navigate");
        let mut cfg = config();
        cfg.end = Some(3);
        let plan = resolve(&cfg, &profiles())?;
        cfg.wait_seconds = 0;
        drive(initial.clone(), cfg.clone(), plan.clone(), &fake).await;
        let state = initial.state.lock().unwrap().clone();
        assert_eq!(
            (state.completed, state.failed, state.retryable_failed),
            (2, 1, 1)
        );
        let items = retry_items(&state, &plan, cfg.start, &[]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id.as_deref(), Some("uuid-2"));
        let cancelled = Arc::new(Run::new(state.clone()));
        let mut fake = Fake::new(&cancelled);
        fake.cancel_at = Some(("navigate", "uuid-2"));
        drive(cancelled.clone(), cfg.clone(), items.clone(), &fake).await;
        let cancelled_state = cancelled.state.lock().unwrap().clone();
        assert_eq!(cancelled_state.phase, "stopped");
        assert_eq!(cancelled_state.results[1].error, state.results[1].error);
        assert_eq!(cancelled_state.retryable_failed, 1);
        let retry = Arc::new(Run::new(cancelled_state));
        let fake = Fake::new(&retry);
        drive(retry.clone(), cfg, items, &fake).await;
        assert_eq!(
            *fake.events.lock().unwrap(),
            ["start:uuid-2", "navigate:uuid-2", "stop:uuid-2"]
        );
        let final_state = retry.state.lock().unwrap();
        assert_eq!(
            (
                final_state.total,
                final_state.completed,
                final_state.failed,
                final_state.retryable_failed
            ),
            (3, 3, 0, 0)
        );
        assert_eq!(
            serde_json::to_value(&final_state.results)?,
            serde_json::json!([
                {"name": "001", "status": "completed", "error": null, "content_bytes": 42},
                {"name": "002", "status": "completed", "error": null, "content_bytes": 42},
                {"name": "003", "status": "completed", "error": null, "content_bytes": 42}
            ])
        );
        Ok(())
    }

    #[tokio::test]
    async fn retry_resolves_a_fixed_number_without_reassigning_the_queue() -> Result<()> {
        let mut cfg = config();
        cfg.end = Some(3);
        cfg.on_failure = FailurePolicy::Pause;
        let mut known = profiles();
        known.retain(|(id, _)| id != "uuid-2");
        let plan = resolve(&cfg, &known)?;
        cfg.wait_seconds = 0;

        let initial = run(3);
        let fake = Fake::new(&initial);
        drive(initial.clone(), cfg.clone(), plan.clone(), &fake).await;
        let state = initial.state.lock().unwrap().clone();
        assert_eq!(state.phase, "paused");
        assert_eq!(state.results[1].error.as_deref(), Some("profile not found"));
        assert_eq!(state.retryable_failed, 1);

        let first_name = &mut known.iter_mut().find(|p| p.0 == "uuid-1").unwrap().1;
        *first_name = "002".into();
        let reassigned = retry_items(&state, &plan, cfg.start, &known);
        assert!(reassigned[0].id.is_none());
        assert_eq!(
            reassigned[0].error.as_deref(),
            Some("profile is already in the queue")
        );

        known.iter_mut().find(|p| p.0 == "uuid-1").unwrap().1 = "001".into();
        known.push(("uuid-recovered".into(), "0002".into()));
        let retry = retry_items(&state, &plan, cfg.start, &known);
        let retried = Arc::new(Run::new(state));
        let fake = Fake::new(&retried);
        drive(retried.clone(), cfg, retry, &fake).await;
        assert_eq!(
            *fake.events.lock().unwrap(),
            [
                "start:uuid-recovered",
                "navigate:uuid-recovered",
                "stop:uuid-recovered"
            ]
        );
        let mut state = retried.state.lock().unwrap().clone();
        assert_eq!(state.phase, "paused");
        assert_eq!((state.completed, state.failed), (2, 0));
        assert_eq!(state.results[0].profile_id.as_deref(), Some("uuid-1"));
        assert_eq!(state.results[1].name, "0002");
        assert_eq!(
            unfinished_items(&plan, &mut state)[0].id.as_deref(),
            Some("uuid-3")
        );
        Ok(())
    }

    #[tokio::test]
    async fn resume_keeps_results_and_restarts_at_the_cancelled_profile() -> Result<()> {
        let first = run(4);
        let mut fake = Fake::new(&first);
        fake.fail = Some("navigate");
        fake.cancel_at = Some(("navigate", "uuid-3"));
        let mut cfg = config();
        cfg.end = Some(4);
        let plan = resolve(&cfg, &profiles())?;
        cfg.wait_seconds = 0;
        drive(first.clone(), cfg.clone(), plan.clone(), &fake).await;

        let mut state = first.state.lock().unwrap().clone();
        assert_eq!(state.phase, "stopped");
        assert_eq!(state.results[2].status, "cancelled");
        assert!(fake.live.lock().unwrap().is_none());
        let kept = serde_json::to_value(&state.results[..2])?;
        let pending = unfinished_items(&plan, &mut state);
        let resumed = Arc::new(Run::new(state));
        let fake = Fake::new(&resumed);
        drive(resumed.clone(), cfg, pending, &fake).await;

        assert_eq!(
            *fake.events.lock().unwrap(),
            [
                "start:uuid-3",
                "navigate:uuid-3",
                "stop:uuid-3",
                "start:uuid-4",
                "navigate:uuid-4",
                "stop:uuid-4",
            ]
        );
        let state = resumed.state.lock().unwrap();
        assert_eq!(state.phase, "complete");
        assert_eq!(
            (state.completed, state.failed, state.retryable_failed),
            (3, 1, 1)
        );
        assert_eq!(serde_json::to_value(&state.results[..2])?, kept);
        assert_eq!(
            retry_items(&state, &plan, Some(1), &[])[0].id.as_deref(),
            Some("uuid-2")
        );
        Ok(())
    }
    #[tokio::test]
    async fn cancellation_during_start_and_navigation_closes_owned_child() {
        for phase in ["start", "navigate"] {
            let run = run(50);
            let mut fake = Fake::new(&run);
            fake.cancel_at = Some((phase, "uuid-1"));
            let c = config();
            let plan = resolve(&c, &profiles()).unwrap();
            drive(run.clone(), c, plan, &fake).await;
            assert!(fake.live.lock().unwrap().is_none());
            assert!(!fake
                .events
                .lock()
                .unwrap()
                .iter()
                .any(|e| e == "start:uuid-2"));
            assert_eq!(run.state.lock().unwrap().phase, "stopped");
        }
    }
    #[tokio::test]
    async fn cancellation_during_wait_and_before_start() {
        let first_run = run(50);
        let fake = Fake::new(&first_run);
        let c = config();
        let plan = resolve(&c, &profiles()).unwrap();
        let stop = async {
            loop {
                if first_run.state.lock().unwrap().phase.starts_with("waiting") {
                    first_run.stop.send_replace(true);
                    break;
                }
                tokio::task::yield_now().await;
            }
        };
        tokio::join!(
            drive(first_run.clone(), c.clone(), plan.clone(), &fake),
            stop
        );
        assert!(fake.live.lock().unwrap().is_none());
        assert_eq!(first_run.state.lock().unwrap().results.len(), 1);
        let run = run(50);
        run.stop.send_replace(true);
        let fake = Fake::new(&run);
        drive(run, c, plan, &fake).await;
        assert!(fake.events.lock().unwrap().is_empty());
    }
    #[tokio::test]
    async fn failed_cleanup_halts_instead_of_overlapping() {
        let run = run(50);
        let mut fake = Fake::new(&run);
        fake.fail = Some("stop");
        let mut c = config();
        let plan = resolve(&c, &profiles()).unwrap();
        c.wait_seconds = 0;
        drive(run.clone(), c, plan, &fake).await;
        let s = run.state.lock().unwrap();
        assert_eq!(s.phase, "cleanup failed");
        assert!(s.error.is_some());
        assert_eq!(s.results.len(), 1);
        assert_eq!(s.current_id.as_deref(), Some("uuid-1"));
        assert_eq!(s.retryable_failed, 1);
    }
    #[tokio::test]
    async fn timeout_is_bounded() {
        let (_tx, mut rx) = watch::channel(false);
        let r: Result<()> = step(
            &mut rx,
            Duration::from_millis(1),
            "startup",
            std::future::pending(),
        )
        .await;
        assert!(r.unwrap_err().to_string().contains("startup timed out"));
    }

    #[cfg(feature = "automation")]
    #[tokio::test]
    async fn page_report_accepts_only_the_current_helper_once() -> Result<()> {
        let (mut report, probe) = PageReport::listen("https://example.com/").await?;
        let endpoint = format!("http://{}/{}?outcome=ok&bytes=42", probe.addr, probe.nonce);
        let helper = format!("chrome-extension://{}", crate::startup_page::ID);
        let client = reqwest::Client::builder().no_proxy().build()?;
        assert_eq!(
            client
                .post(&endpoint)
                .header("Origin", "https://example.com")
                .send()
                .await?
                .status(),
            403
        );
        assert_eq!(
            client
                .post(format!(
                    "http://{}/{}?outcome=ok&bytes=0",
                    probe.addr, probe.nonce
                ))
                .header("Origin", &helper)
                .send()
                .await?
                .status(),
            400
        );
        assert_eq!(
            client
                .post(format!("http://{}/stale", probe.addr))
                .header("Origin", &helper)
                .send()
                .await?
                .status(),
            404
        );
        assert!(matches!(
            report.receiver.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        ));
        assert_eq!(
            client
                .post(&endpoint)
                .header("Origin", &helper)
                .send()
                .await?
                .status(),
            204
        );
        assert_eq!(
            client
                .post(&endpoint)
                .header("Origin", &helper)
                .send()
                .await?
                .status(),
            410
        );
        assert_eq!((&mut report.receiver).await??.get(), 42);
        Ok(())
    }
    #[tokio::test]
    async fn custom_wait_happens_after_navigation_before_stop() {
        let run = run(1);
        let fake = Fake::new(&run);
        let mut c = config();
        c.end = Some(1);
        c.wait_seconds = 1;
        let plan = resolve(&c, &profiles()).unwrap();
        let t = std::time::Instant::now();
        drive(run, c, plan, &fake).await;
        assert!(t.elapsed() >= Duration::from_secs(1));
        assert!(fake.live.lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn finished_batch_clears_current_profile() {
        let run = run(1);
        let fake = Fake::new(&run);
        let mut c = config();
        c.end = Some(1);
        let plan = resolve(&c, &profiles()).unwrap();
        c.wait_seconds = 0;

        drive(run.clone(), c, plan, &fake).await;

        let state = run.state.lock().unwrap();
        assert_eq!(state.phase, "complete");
        assert_eq!(state.current, None);
        assert_eq!(state.current_id, None);
        assert_eq!(
            state.results[0].content_bytes.map(NonZeroUsize::get),
            Some(42)
        );
    }

    #[test]
    fn unfinished_items_clamps_corrupted_counters() {
        let plan = resolve(&config(), &profiles()).unwrap();
        let mut state = State {
            completed: plan.len() + 3,
            failed: 2,
            results: vec![Record {
                name: "001".into(),
                status: "completed".into(),
                error: None,
                content_bytes: None,
                profile_id: None,
            }],
            ..State::default()
        };
        let remaining = unfinished_items(&plan, &mut state);
        assert!(remaining.is_empty());
        assert_eq!(state.results.len(), 1);
    }
}

#[cfg(all(test, feature = "automation"))]
mod browser_smoke {
    use super::*;
    /// Opt-in: run this test ALONE with SHARDX_TEST_BROWSER pointing to ShardX.
    /// Uses a disposable test store; the Windows Portable is verified separately.
    #[tokio::test]
    #[ignore = "requires SHARDX_TEST_BROWSER and an isolated test process"]
    async fn real_engine_launch_navigate_stop() -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let browser = std::env::var("SHARDX_TEST_BROWSER").context("set SHARDX_TEST_BROWSER")?;
        let store = crate::store::test_root("sequential-engine");
        let root = &store.path;
        let result = async {
            assert_eq!(crate::store::data_root()?, *root);
            let mut settings = crate::settings::load()?;
            settings.browser_path = Some(browser);
            settings.extra_args = "--start-minimized --disable-gpu".into();
            crate::settings::save(&settings)?;
            let mut ids = vec![];
            for n in 1..=2 {
                let mut p = crate::space::profile::StoredProfile::default();
                p.meta.id = uuid::Uuid::new_v4().to_string();
                p.config.insert("name".into(), serde_json::json!(format!("{n:03}")));
                crate::space::profile::save_raw(&mut p)?;
                ids.push(p.meta.id);
            }
            let server = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
            let addr = server.local_addr()?;
            let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let counter = hits.clone();
            let serving = tokio::spawn(async move {
                while let Ok((mut stream,_)) = server.accept().await {
                    let counter = counter.clone();
                    tokio::spawn(async move {
                        let mut buf = [0;4096]; let n=stream.read(&mut buf).await.unwrap_or(0);
                        if String::from_utf8_lossy(&buf[..n]).starts_with("GET /test ") { counter.fetch_add(1,std::sync::atomic::Ordering::SeqCst); }
                        let body="<!doctype html><title>Sequential test</title><p>Ready</p>";
                        let response=format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len());
                        let _=stream.write_all(response.as_bytes()).await;
                    });
                }
            });
            let config = |wait_seconds| Config {
                start: Some(1),
                end: Some(2),
                profile_ids: None,
                url: format!("http://{addr}/test"),
                wait_seconds,
                start_timeout_seconds: None,
                navigation_timeout_seconds: None,
                on_failure: FailurePolicy::Continue,
            };
            let batch = async {
                start(config(1)).await?;
                tokio::time::timeout(Duration::from_secs(240), async { while active() { tokio::time::sleep(POLL).await; } }).await?;
                let s=status();
                anyhow::ensure!(s.completed==2 && s.failed==0,"batch did not complete: {s:?}");
                anyhow::ensure!(s.results.iter().all(|row| row.content_bytes.map(NonZeroUsize::get) == Some(5)), "expected the visible page text: {s:?}");
                anyhow::ensure!(crate::process::Tracker::shared().running().is_empty(),"profile left running");
                anyhow::ensure!(hits.load(std::sync::atomic::Ordering::SeqCst)>=2,"target page was not requested by both profiles");
                for id in &ids { anyhow::ensure!(root.join("user-data").join(id).join("Default/Preferences").exists(),"profile not saved in the test store"); }
                start(config(60)).await?;
                tokio::time::timeout(Duration::from_secs(120), async {
                    while active() && !status().phase.starts_with("waiting") { tokio::time::sleep(POLL).await; }
                }).await?;
                anyhow::ensure!(active(), "batch exited before cancellation: {:?}", status());
                anyhow::ensure!(status().current_id.as_deref() == Some(ids[0].as_str()), "cancellation sample did not stay on the first profile");
                stop_and_wait().await?;
                anyhow::ensure!(status().phase=="stopped" && status().results.len()==1,"Stop advanced to another profile: {:?}",status());
                anyhow::ensure!(crate::process::Tracker::shared().running().is_empty(),"Stop left a child running");
                Ok::<(),anyhow::Error>(())
            }.await;
            serving.abort();
            batch
        }.await;
        stop_and_wait().await?;
        result
    }
}
