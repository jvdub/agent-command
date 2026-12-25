use crate::features::gateway::{self, Gateway};
use crate::features::harnesses::{validate_override, HarnessId};
use crate::infrastructure::diagnostics::{
    Diagnostics, Event, EventSink, FailureKind, LogWorker, Operation,
};
use crate::infrastructure::pty::Pty;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use portable_pty::PtySize;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

#[path = "session_profile.rs"]
mod persistence;
pub use persistence::{ProfilePreferences, ProfileTheme};
use persistence::{ProfileSnapshot, SavedSession, SessionMetadata, Store};

const OUTPUT_CAPACITY: usize = 256 * 1024;
const FRAME_SIZE: usize = 16 * 1024;

#[derive(Clone, Default)]
pub struct Session(Arc<State>);

#[derive(Default)]
struct State {
    gateway: OnceLock<Gateway>,
    records: Mutex<BTreeMap<u32, Record>>,
    shutting_down: AtomicBool,
    next_id: AtomicU32,
    profile: OnceLock<Mutex<Store>>,
    preferences: Mutex<ProfilePreferences>,
    profile_dirty: AtomicBool,
    diagnostics: OnceLock<EventSink>,
    log_worker: Mutex<Option<LogWorker>>,
}

struct Running {
    pty: Pty,
    session_id: u32,
    diagnostics: EventSink,
    id: u32,
    read_sequence: u32,
    changed: Arc<Notify>,
    stopped: bool,
    output: Arc<BufferedOutput>,
    exit_code: Option<u32>,
}

#[derive(Default)]
struct BufferedOutput {
    buffer: Mutex<OutputBuffer>,
    drained: Condvar,
}

const PROFILE_RETRY_MIN: Duration = Duration::from_millis(250);
const PROFILE_RETRY_MAX: Duration = Duration::from_secs(8);

struct ProfileRetry {
    allowed_at: Instant,
    delay: Duration,
}

impl ProfileRetry {
    fn new(now: Instant) -> Self {
        Self {
            allowed_at: now,
            delay: PROFILE_RETRY_MIN,
        }
    }

    fn flush(&mut self, now: Instant, dirty: &AtomicBool, save: impl FnOnce() -> bool) -> bool {
        if now < self.allowed_at || !dirty.swap(false, Ordering::AcqRel) {
            return true;
        }
        if save() {
            self.delay = PROFILE_RETRY_MIN;
            return true;
        }
        dirty.store(true, Ordering::Release);
        self.allowed_at = now + self.delay;
        self.delay = (self.delay * 2).min(PROFILE_RETRY_MAX);
        false
    }
}

// Numeric handles can be reused after closing the last session and relaunching.
// Only this key identifies a named session across profile lifetimes.
pub(crate) type SessionKey = [u8; 16];

fn new_session_key() -> std::io::Result<SessionKey> {
    let mut key = [0u8; 16];
    getrandom::fill(&mut key).map_err(|_| std::io::Error::other("Session identity unavailable"))?;
    Ok(key)
}

struct Record {
    key: SessionKey,
    label: String,
    owner_id: Option<u32>,
    launch: LaunchRequest,
    running: Option<Running>,
    restored_history: Vec<u8>,
    restored_exit_code: Option<u32>,
}

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(Deserialize))]
pub struct SessionSummary {
    pub(crate) id: u32,
    pub(crate) session_key: String,
    pub(crate) process_id: Option<u32>,
    pub(crate) label: String,
    pub(crate) directory: String,
    owner_id: Option<u32>,
    pub(crate) is_running: bool,
    exit_code: Option<u32>,
}

impl Record {
    fn stop(&mut self) -> Result<(), TerminalError> {
        if let Some(running) = &mut self.running {
            if running.is_running() {
                running.pty.stop().map_err(|e| error("stopFailed", e))?;
                running.stopped = true;
                running.diagnostics.emit(Event::SessionStopped {
                    session_id: running.session_id,
                });
            }
            running.changed.notify_waiters();
        }
        Ok(())
    }

    fn summary(&self, id: u32) -> SessionSummary {
        SessionSummary {
            id,
            session_key: URL_SAFE_NO_PAD.encode(self.key),
            process_id: self.running.as_ref().map(|running| running.id),
            label: self.label.clone(),
            directory: self.launch.directory.clone(),
            owner_id: self.owner_id,
            is_running: self.running.as_ref().is_some_and(Running::is_running),
            exit_code: self
                .running
                .as_ref()
                .map_or(self.restored_exit_code, |running| running.exit_code),
        }
    }
}

impl Running {
    fn is_running(&self) -> bool {
        !self.stopped && self.exit_code.is_none()
    }

    fn refresh_exit(&mut self, profile_dirty: &AtomicBool) -> Result<(), TerminalError> {
        if self.is_running() {
            self.exit_code = self.pty.try_exit().map_err(|e| error("waitFailed", e))?;
            if self.exit_code.is_some() {
                self.diagnostics.emit(Event::SessionExited {
                    session_id: self.session_id,
                    exit_code: self.exit_code,
                });
                profile_dirty.store(true, Ordering::Release);
                self.changed.notify_waiters();
            }
        }
        Ok(())
    }
}

pub struct ReadSubscription {
    pub sequence: u32,
    pub changed: Arc<Notify>,
}

fn close_owned(records: &mut BTreeMap<u32, Record>, owner: u32) -> Result<(), TerminalError> {
    let ids: Vec<_> = records
        .iter()
        .filter_map(|(&id, entry)| (entry.owner_id == Some(owner)).then_some(id))
        .collect();
    for id in ids {
        records.get_mut(&id).expect("owned terminal").stop()?;
        records.remove(&id);
    }
    Ok(())
}

fn refresh_records(
    records: &mut BTreeMap<u32, Record>,
    profile_dirty: &AtomicBool,
) -> Result<(), TerminalError> {
    let mut exited = Vec::new();
    let mut first_error = None;
    for (&id, record) in records.iter_mut() {
        let Some(running) = &mut record.running else {
            continue;
        };
        if let Err(error) = running.refresh_exit(profile_dirty) {
            first_error.get_or_insert(error);
        }
        if record.owner_id.is_none() && !running.is_running() {
            exited.push(id);
        }
    }
    for owner in exited {
        if let Err(error) = close_owned(records, owner) {
            first_error.get_or_insert(error);
        }
    }
    first_error.map_or(Ok(()), Err)
}

fn find_process(
    records: &mut BTreeMap<u32, Record>,
    id: u32,
) -> Result<&mut Running, TerminalError> {
    records
        .values_mut()
        .filter_map(|record| record.running.as_mut())
        .find(|running| running.id == id)
        .ok_or_else(|| error("notRunning", "Terminal process is unavailable"))
}

#[derive(Default)]
struct OutputBuffer {
    bytes: VecDeque<u8>,
    first: u64,
    closed: bool,
}

#[derive(Clone, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) gateway: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) harness: Option<HarnessId>,
    #[serde(default)]
    pub(crate) agent: bool,
    pub(crate) program: String,
    pub(crate) args: Vec<String>,
    pub(crate) directory: String,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalError {
    code: &'static str,
    message: String,
}

pub(crate) fn error(code: &'static str, message: impl ToString) -> TerminalError {
    TerminalError {
        code,
        message: message.to_string(),
    }
}

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub(crate) output: Vec<u8>,
    pub(crate) next_cursor: String,
    pub(crate) resync: bool,
    pub(crate) exit_code: Option<u32>,
    pub(crate) stopped: bool,
}

impl OutputBuffer {
    fn append(&mut self, output: &[u8]) {
        let excess = (self.bytes.len() + output.len()).saturating_sub(OUTPUT_CAPACITY);
        let evicted = excess.min(self.bytes.len());
        self.bytes.drain(..evicted);
        self.bytes.extend(&output[excess - evicted..]);
        self.first += excess as u64;
    }

    fn snapshot(&self, cursor: u64, exit_code: Option<u32>) -> Snapshot {
        let end = self.first + self.bytes.len() as u64;
        let resync = cursor < self.first || cursor > end;
        let start_cursor = if resync {
            let continuation_bytes = self
                .bytes
                .iter()
                .take_while(|byte| **byte & 0b1100_0000 == 0b1000_0000)
                .count() as u64;
            self.first + continuation_bytes
        } else {
            cursor
        };
        let output: Vec<u8> = self
            .bytes
            .iter()
            .skip((start_cursor - self.first) as usize)
            .take(FRAME_SIZE)
            .copied()
            .collect();
        let next_cursor = start_cursor + output.len() as u64;
        Snapshot {
            output,
            next_cursor: next_cursor.to_string(),
            resync,
            exit_code: if self.closed && next_cursor == end {
                exit_code
            } else {
                None
            },
            stopped: false,
        }
    }
}

fn terminal_size(cols: u16, rows: u16) -> Result<PtySize, TerminalError> {
    if !(1..=i16::MAX as u16).contains(&cols) || !(1..=i16::MAX as u16).contains(&rows) {
        return Err(error("invalidSize", "Terminal dimensions are out of range"));
    }
    Ok(PtySize {
        cols,
        rows,
        pixel_width: 0,
        pixel_height: 0,
    })
}

impl Session {
    pub fn record_ipc_error(&self, operation: Operation, failure: &TerminalError) {
        if let Some(sink) = self.0.diagnostics.get() {
            let reason = match failure.code {
                "unknownSession" => FailureKind::NotFound,
                "invalidWindow" => FailureKind::PermissionDenied,
                "invalidDirectory" | "invalidSize" | "inputLimit" | "invalidCursor" => {
                    FailureKind::InvalidRequest
                }
                "notRunning" | "shuttingDown" | "launchFailed" => FailureKind::Unavailable,
                "streamReplaced" => return,
                _ => FailureKind::Internal,
            };
            sink.emit(Event::IpcFailed { operation, reason });
        }
    }

    pub fn finish_diagnostics(&self, success: bool) {
        if let Some(sink) = self.0.diagnostics.get() {
            sink.emit(if success {
                Event::Shutdown
            } else {
                Event::ShutdownFailed {
                    reason: FailureKind::Internal,
                }
            });
            if let Ok(mut worker) = self.0.log_worker.lock() {
                if let Some(worker) = worker.take() {
                    worker.wait_for_shutdown();
                }
            }
        }
    }

    pub fn open_profile(
        &self,
        directory: PathBuf,
        protection_enabled: bool,
    ) -> std::io::Result<()> {
        let mut store = Store::open(directory.clone(), protection_enabled)?;
        let credential_scope = directory.canonicalize()?;
        let snapshot = store.load()?;
        let mut restored = BTreeMap::new();
        let mut keys = HashSet::new();
        for SavedSession { metadata, history } in snapshot.sessions {
            let id = metadata.id;
            let key = match metadata.key {
                Some(key) => key,
                None => new_session_key()?,
            };
            if id == 0 || id == u32::MAX || restored.contains_key(&id) || !keys.insert(key) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Invalid stored session ID",
                ));
            }
            restored.insert(
                id,
                Record {
                    key,
                    label: metadata.label,
                    owner_id: None,
                    launch: metadata.launch,
                    running: None,
                    restored_history: history,
                    restored_exit_code: metadata.exit_code,
                },
            );
        }
        let mut preferences = snapshot.preferences;
        preferences.selected_session_id = preferences
            .selected_session_id
            .filter(|id| restored.contains_key(id));
        self.0.next_id.store(
            restored.last_key_value().map_or(0, |(&id, _)| id),
            Ordering::Release,
        );
        *self
            .0
            .records
            .lock()
            .map_err(|_| std::io::Error::other("Session state unavailable"))? = restored;
        *self
            .0
            .preferences
            .lock()
            .map_err(|_| std::io::Error::other("Preferences unavailable"))? = preferences;
        if let Ok((sink, worker)) = Diagnostics::new(directory).start() {
            sink.emit(Event::Startup);
            let _ = self.0.diagnostics.set(sink);
            if let Ok(mut slot) = self.0.log_worker.lock() {
                *slot = Some(worker);
            }
        }
        self.0
            .gateway
            .set(Gateway::new(&credential_scope))
            .map_err(|_| std::io::Error::other("Profile already opened"))?;
        self.0
            .profile
            .set(Mutex::new(store))
            .map_err(|_| std::io::Error::other("Profile already opened"))
    }

    pub fn preferences(&self) -> Result<ProfilePreferences, TerminalError> {
        self.0
            .preferences
            .lock()
            .map(|preferences| preferences.clone())
            .map_err(|e| error("profileLock", e))
    }

    pub fn gateway(&self) -> Result<&Gateway, TerminalError> {
        self.0
            .gateway
            .get()
            .ok_or_else(|| error("profileUnavailable", "Profile unavailable"))
    }

    pub fn set_theme(&self, theme: ProfileTheme) -> Result<(), TerminalError> {
        self.0
            .preferences
            .lock()
            .map_err(|e| error("profileLock", e))?
            .theme = theme;
        self.0.profile_dirty.store(true, Ordering::Release);
        Ok(())
    }

    pub fn set_harness_override(
        &self,
        harness: HarnessId,
        path: Option<PathBuf>,
    ) -> Result<(), TerminalError> {
        if let Some(path) = &path {
            validate_override(path).map_err(|e| error("invalidLauncher", e))?;
        }
        let mut preferences = self
            .0
            .preferences
            .lock()
            .map_err(|e| error("profileLock", e))?;
        if let Some(path) = path {
            preferences.harness_overrides.insert(harness, path);
        } else {
            preferences.harness_overrides.remove(&harness);
        }
        self.0.profile_dirty.store(true, Ordering::Release);
        Ok(())
    }

    pub fn select_for_profile(&self, id: Option<u32>) -> Result<(), TerminalError> {
        self.access(|records| {
            let id = id
                .map(|id| {
                    records
                        .get(&id)
                        .map(|record| record.owner_id.unwrap_or(id))
                        .ok_or_else(|| error("unknownSession", "Terminal session is unavailable"))
                })
                .transpose()?;
            let mut preferences = self
                .0
                .preferences
                .lock()
                .map_err(|e| error("profileLock", e))?;
            if preferences.selected_session_id != id {
                preferences.selected_session_id = id;
                self.0.profile_dirty.store(true, Ordering::Release);
            }
            Ok(())
        })
    }

    pub fn restored_history(&self, id: u32) -> Result<Vec<u8>, TerminalError> {
        self.access(|records| {
            records
                .get(&id)
                .map(|record| record.restored_history.clone())
                .ok_or_else(|| error("unknownSession", "Terminal session is unavailable"))
        })
    }

    pub fn persist_profile(&self) -> Result<(), TerminalError> {
        let Some(store) = self.0.profile.get() else {
            return Ok(());
        };
        // Take the write lock before capturing state so an older snapshot cannot overwrite a newer one.
        let mut store = store.lock().map_err(|e| error("profileLock", e))?;
        let snapshot = self.access(|records| {
            let mut remaining = persistence::HISTORY_BUDGET;
            let mut sessions = Vec::new();
            for (&id, record) in records
                .iter()
                .rev()
                .filter(|(_, record)| record.owner_id.is_none())
            {
                let mut history = match record.running.as_ref() {
                    Some(running) => {
                        let buffer = running
                            .output
                            .buffer
                            .lock()
                            .map_err(|e| error("outputLock", e))?;
                        let count = remaining.min(buffer.bytes.len());
                        buffer
                            .bytes
                            .iter()
                            .skip(buffer.bytes.len() - count)
                            .copied()
                            .collect()
                    }
                    None => record.restored_history
                        [record.restored_history.len().saturating_sub(remaining)..]
                        .to_vec(),
                };
                let first = history
                    .iter()
                    .take_while(|byte| **byte & 0b1100_0000 == 0b1000_0000)
                    .count();
                history.drain(..first);
                remaining -= history.len();
                sessions.push(SavedSession {
                    metadata: SessionMetadata {
                        id,
                        key: Some(record.key),
                        label: record.label.clone(),
                        launch: record.launch.clone(),
                        exit_code: record.summary(id).exit_code,
                    },
                    history,
                });
            }
            Ok(ProfileSnapshot {
                preferences: self.preferences()?,
                sessions,
            })
        })?;
        store
            .save(snapshot)
            .map_err(|e| error("profileWrite", e.kind().to_string()))
    }

    pub fn watch_background_exits(&self) -> std::io::Result<()> {
        let state = Arc::downgrade(&self.0);
        std::thread::Builder::new()
            .name("terminal-reaper".into())
            .spawn(move || {
                let mut retry = ProfileRetry::new(Instant::now());
                loop {
                    let Some(state) = state.upgrade() else { break };
                    if state.shutting_down.load(Ordering::Acquire) {
                        break;
                    }
                    let session = Session(state);
                    let _ = session
                        .access(|records| refresh_records(records, &session.0.profile_dirty));
                    if !retry.flush(Instant::now(), &session.0.profile_dirty, || {
                        session.persist_profile().is_ok()
                    }) {
                        eprintln!("Could not save Agentic Command session profile");
                    }
                    std::thread::sleep(PROFILE_RETRY_MIN);
                }
            })?;
        Ok(())
    }

    fn access<T>(
        &self,
        use_records: impl FnOnce(&mut BTreeMap<u32, Record>) -> Result<T, TerminalError>,
    ) -> Result<T, TerminalError> {
        let mut records = self.0.records.lock().map_err(|e| error("sessionLock", e))?;
        use_records(&mut records)
    }

    #[cfg(any(test, feature = "native-smoke"))]
    pub fn start(&self, request: LaunchRequest) -> Result<u32, TerminalError> {
        self.create(request, None, None).map(|record| record.id)
    }

    pub fn create(
        &self,
        mut request: LaunchRequest,
        label: Option<String>,
        owner_id: Option<u32>,
    ) -> Result<SessionSummary, TerminalError> {
        self.access(|records| {
            if self.0.shutting_down.load(Ordering::Acquire) {
                return Err(error("shuttingDown", "The desktop application is closing"));
            }
            if let Some(owner) = owner_id {
                let owner = records
                    .get_mut(&owner)
                    .filter(|record| record.owner_id.is_none())
                    .ok_or_else(|| error("unknownSession", "Select a named session first"))?;
                let process = owner
                    .running
                    .as_mut()
                    .ok_or_else(|| error("notRunning", "The owning session is stopped"))?;
                process.refresh_exit(&self.0.profile_dirty)?;
                if !process.is_running() {
                    return Err(error("notRunning", "The owning session is stopped"));
                }
                request.directory.clone_from(&owner.launch.directory);
            }
            let key = new_session_key().map_err(|e| error("launchFailed", e))?;
            let running = self.launch(&request, None)?;
            let id = running.id;
            let prefix = if owner_id.is_some() {
                "Manual terminal"
            } else {
                "Session"
            };
            let label = label
                .map(|label| label.trim().to_owned())
                .filter(|label| !label.is_empty())
                .unwrap_or_else(|| format!("{prefix} {id}"));
            let record = Record {
                key,
                label,
                owner_id,
                launch: request,
                running: Some(running),
                restored_history: Vec::new(),
                restored_exit_code: None,
            };
            let summary = record.summary(id);
            records.insert(id, record);
            if owner_id.is_none() {
                self.0.profile_dirty.store(true, Ordering::Release);
            }
            Ok(summary)
        })
    }

    fn launch(
        &self,
        request: &LaunchRequest,
        logical_id: Option<u32>,
    ) -> Result<Running, TerminalError> {
        let diagnostics = self.0.diagnostics.get().cloned().unwrap_or_default();
        let size = terminal_size(request.cols, request.rows)?;
        // Launch is serialized by the records lock. Never wrap into a live handle.
        if self.0.next_id.load(Ordering::Relaxed) >= u32::MAX - 1 {
            return Err(error("launchFailed", "Terminal handles exhausted"));
        }
        let directory = Path::new(&request.directory);
        if !directory.is_absolute() || !directory.is_dir() {
            return Err(error(
                "invalidDirectory",
                "Select an existing absolute working directory",
            ));
        }
        let program = self.launch_program(request)?;
        let mut args = request.args.clone();
        let mut key = None;
        if let Some(endpoint) = &request.gateway {
            if request.harness != Some(HarnessId::Codex) || !args.is_empty() {
                return Err(error("launchFailed", "LiteLLM currently supports Codex sessions without additional launch arguments."));
            }
            let model = request
                .model
                .as_deref()
                .filter(|model| gateway::model_id(model))
                .ok_or_else(|| error("launchFailed", "Choose a LiteLLM model before starting."))?;
            key = Some(
                self.gateway()?
                    .key_for(endpoint)
                    .map_err(|e| error("invalidGateway", e))?,
            );
            args = gateway::codex_args(endpoint, model);
        } else if let Some(model) = &request.model {
            if request.harness.is_none() || !gateway::model_id(model) {
                return Err(error(
                    "launchFailed",
                    "Choose a valid model for a named harness.",
                ));
            }
            args.splice(..0, ["--model".into(), model.clone()]);
        }
        let (pty, mut reader) = Pty::start(
            &program,
            &args,
            directory,
            size,
            key.as_deref().map(String::as_str),
        )
        .map_err(|e| {
            let reason = match e.downcast_ref::<std::io::Error>().map(std::io::Error::kind) {
                Some(std::io::ErrorKind::NotFound) => FailureKind::NotFound,
                Some(std::io::ErrorKind::PermissionDenied) => FailureKind::PermissionDenied,
                _ => FailureKind::Unavailable,
            };
            diagnostics.emit(Event::SessionLaunchFailed { reason });
            error("launchFailed", e)
        })?;
        let output = Arc::new(BufferedOutput::default());
        let worker_output = output.clone();
        let state = Arc::downgrade(&self.0);
        let changed = Arc::new(Notify::new());
        let worker_changed = Arc::clone(&changed);
        std::thread::Builder::new()
            .name("terminal-reader".into())
            .spawn(move || {
                let mut chunk = [0u8; 8192];
                loop {
                    match reader.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(count) => {
                            let Ok(mut buffer) = worker_output.buffer.lock() else {
                                return;
                            };
                            buffer.append(&chunk[..count]);
                            worker_changed.notify_waiters();
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
                if let Ok(mut buffer) = worker_output.buffer.lock() {
                    buffer.closed = true;
                }
                if let Some(state) = state.upgrade() {
                    state.profile_dirty.store(true, Ordering::Release);
                }
                worker_output.drained.notify_all();
                worker_changed.notify_waiters();
            })
            .map_err(|e| error("readerFailed", e))?;
        let id = self.0.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let session_id = logical_id.unwrap_or(id);
        diagnostics.emit(Event::SessionStarted { session_id });
        Ok(Running {
            pty,
            diagnostics,
            session_id,
            id,
            read_sequence: 0,
            changed,
            stopped: false,
            output,
            exit_code: None,
        })
    }

    fn launch_program(&self, request: &LaunchRequest) -> Result<String, TerminalError> {
        let resolved = if let Some(harness) = request.harness {
            let preferences = self.preferences()?;
            harness
                .resolve(
                    preferences
                        .harness_overrides
                        .get(&harness)
                        .map(PathBuf::as_path),
                )
                .map(Some)
        } else {
            #[cfg(windows)]
            {
                crate::features::harnesses::resolve_windows_codex(&request.program, || {
                    crate::features::harnesses::installed_harness("codex")
                })
            }
            #[cfg(not(windows))]
            {
                Ok(None)
            }
        }
        .map_err(|e| error("launchFailed", e))?;
        match resolved {
            Some(path) => path
                .into_os_string()
                .into_string()
                .map_err(|_| error("launchFailed", "Launcher path is not valid Unicode")),
            None => Ok(request.program.clone()),
        }
    }

    #[cfg(test)]
    pub(crate) fn named_sessions(&self) -> Result<Vec<SessionSummary>, TerminalError> {
        let mut sessions = self.list()?;
        sessions.retain(|session| session.owner_id.is_none());
        Ok(sessions)
    }

    pub fn list(&self) -> Result<Vec<SessionSummary>, TerminalError> {
        self.access(|records| {
            refresh_records(records, &self.0.profile_dirty)?;
            Ok(records
                .iter()
                .map(|(&id, record)| record.summary(id))
                .collect())
        })
    }

    pub fn restart(&self, id: u32, cols: u16, rows: u16) -> Result<SessionSummary, TerminalError> {
        terminal_size(cols, rows)?;
        self.access(|records| {
            if self.0.shutting_down.load(Ordering::Acquire) {
                return Err(error("shuttingDown", "The desktop application is closing"));
            }
            let record = records
                .get_mut(&id)
                .ok_or_else(|| error("unknownSession", "Terminal session is unavailable"))?;
            record.stop()?;
            close_owned(records, id)?;
            let record = records.get_mut(&id).expect("restarted session");
            record.launch.cols = cols;
            record.launch.rows = rows;
            record.running = Some(self.launch(&record.launch, Some(id))?);
            record.restored_history.clear();
            record.restored_exit_code = None;
            self.0.profile_dirty.store(true, Ordering::Release);
            Ok(record.summary(id))
        })
    }

    pub fn close(&self, id: u32) -> Result<(), TerminalError> {
        self.access(|records| {
            let record = records
                .get_mut(&id)
                .ok_or_else(|| error("unknownSession", "Terminal session is unavailable"))?;
            record.stop()?;
            close_owned(records, id)?;
            records.remove(&id);
            let mut preferences = self
                .0
                .preferences
                .lock()
                .map_err(|e| error("profileLock", e))?;
            if preferences.selected_session_id == Some(id) {
                preferences.selected_session_id = None;
            }
            self.0.profile_dirty.store(true, Ordering::Release);
            Ok(())
        })
    }

    /// A process incarnation never transfers to a restarted or manual session.
    pub(crate) fn agent_directory(&self, process: u32) -> Option<String> {
        self.access(|records| {
            Ok(records
                .values()
                .find(|record| {
                    record.owner_id.is_none()
                        && record.launch.agent
                        && record
                            .running
                            .as_ref()
                            .is_some_and(|running| running.id == process && running.is_running())
                })
                .map(|record| record.launch.directory.clone()))
        })
        .ok()
        .flatten()
    }

    pub(crate) fn session_directory(&self, id: u32) -> Option<String> {
        self.access(|records| {
            Ok(records
                .get(&id)
                .map(|record| record.launch.directory.clone()))
        })
        .ok()
        .flatten()
    }

    pub fn write(&self, id: u32, input: &str) -> Result<(), TerminalError> {
        if input.len() > 16 * 1024 {
            return Err(error(
                "inputLimit",
                "Terminal input exceeds the per-request limit",
            ));
        }
        let writer = self.access(|records| {
            let running = find_process(records, id)?;
            running
                .pty
                .input
                .clone()
                .ok_or_else(|| error("notRunning", "The process has exited"))
        })?;
        let mut writer = writer.lock().map_err(|e| error("inputLock", e))?;
        writer
            .write_all(input.as_bytes())
            .map_err(|e| error("writeFailed", e))
    }

    pub fn resize(&self, id: u32, cols: u16, rows: u16) -> Result<(), TerminalError> {
        let size = terminal_size(cols, rows)?;
        self.access(|records| {
            let running = find_process(records, id)?;
            running
                .pty
                .master
                .as_ref()
                .ok_or_else(|| error("notRunning", "The process has exited"))?
                .resize(size)
                .map_err(|e| error("resizeFailed", e))
        })
    }

    #[cfg(any(test, feature = "native-smoke"))]
    pub fn current_id(&self) -> Result<Option<u32>, TerminalError> {
        self.access(|records| {
            Ok(records
                .values()
                .rev()
                .find_map(|record| record.running.as_ref().map(|running| running.id)))
        })
    }

    pub fn begin_read(&self, session_id: u32) -> Result<ReadSubscription, TerminalError> {
        self.access(|records| {
            let running = find_process(records, session_id)?;
            running.read_sequence = running.read_sequence.wrapping_add(1);
            running.changed.notify_waiters();
            Ok(ReadSubscription {
                sequence: running.read_sequence,
                changed: running.changed.clone(),
            })
        })
    }

    pub fn is_current_read(&self, process_id: u32, read: u32) -> bool {
        self.access(|records| Ok(find_process(records, process_id)?.read_sequence == read))
            .unwrap_or(false)
    }

    pub fn cancel_read(&self, process_id: u32) -> Result<(), TerminalError> {
        self.access(|records| {
            if let Ok(running) = find_process(records, process_id) {
                running.read_sequence = running.read_sequence.wrapping_add(1);
                running.changed.notify_waiters();
            }
            Ok(())
        })
    }

    pub fn snapshot(&self, id: u32, cursor: u64) -> Result<Snapshot, TerminalError> {
        self.access(|records| {
            let running = find_process(records, id)?;
            running.refresh_exit(&self.0.profile_dirty)?;
            let buffer = running
                .output
                .buffer
                .lock()
                .map_err(|e| error("outputLock", e))?;
            let mut frame = buffer.snapshot(cursor, running.exit_code);
            frame.stopped = running.stopped
                && buffer.closed
                && frame.next_cursor == (buffer.first + buffer.bytes.len() as u64).to_string();
            Ok(frame)
        })
    }

    pub fn stop(&self, id: u32) -> Result<(), TerminalError> {
        self.access(|records| {
            let (&record_id, record) = records
                .iter_mut()
                .find(|(_, record)| {
                    record
                        .running
                        .as_ref()
                        .is_some_and(|running| running.id == id && running.is_running())
                })
                .ok_or_else(|| error("notRunning", "Terminal process is unavailable"))?;
            record.stop()?;
            self.0.profile_dirty.store(true, Ordering::Release);
            close_owned(records, record_id)
        })
    }

    pub fn stop_for_shutdown(&self) -> Result<(), TerminalError> {
        let (outputs, first_error) = self.access(|records| {
            let mut first_error = None;
            let mut outputs = Vec::new();
            for record in records.values_mut() {
                if let Err(error) = record.stop() {
                    first_error.get_or_insert(error);
                }
                if let Some(running) = record.running.as_ref() {
                    outputs.push(Arc::clone(&running.output));
                }
            }
            Ok((outputs, first_error))
        })?;
        let deadline = Instant::now() + Duration::from_millis(500);
        for output in outputs {
            let buffer = output.buffer.lock().map_err(|e| error("outputLock", e))?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            let _result = output
                .drained
                .wait_timeout_while(buffer, remaining, |buffer| !buffer.closed)
                .map_err(|e| error("outputLock", e))?;
        }
        first_error.map_or(Ok(()), Err)
    }

    pub fn begin_shutdown(&self) -> bool {
        !self.0.shutting_down.swap(true, Ordering::AcqRel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn profile_write_retries_transient_errors_with_backoff() {
        let now = Instant::now();
        let dirty = AtomicBool::new(true);
        let mut retry = ProfileRetry::new(now);
        assert!(!retry.flush(now, &dirty, || false));
        assert!(dirty.load(Ordering::Acquire));
        assert!(retry.flush(now + PROFILE_RETRY_MIN / 2, &dirty, || panic!(
            "retried too soon"
        )));
        assert!(!retry.flush(now + PROFILE_RETRY_MIN, &dirty, || false));
        assert!(retry.flush(now + PROFILE_RETRY_MIN * 2, &dirty, || panic!(
            "backoff did not grow"
        )));
        assert!(retry.flush(now + PROFILE_RETRY_MIN * 3, &dirty, || true));
        assert!(!dirty.load(Ordering::Acquire));
        assert_eq!(retry.delay, PROFILE_RETRY_MIN);
    }

    #[test]
    fn output_snapshot_replays_numbered_batches_without_consuming_them() {
        let mut buffer = OutputBuffer::default();
        let numbered: Vec<u8> = (0..FRAME_SIZE * 3).map(|i| (i % 251) as u8).collect();
        buffer.append(&numbered[..FRAME_SIZE - 1]);
        let first = buffer.snapshot(0, None);
        buffer.append(&numbered[FRAME_SIZE - 1..]);
        let second = buffer.snapshot(first.next_cursor.parse().unwrap(), None);
        let replay = buffer.snapshot(first.next_cursor.parse().unwrap(), None);
        assert_eq!(first.output, numbered[..FRAME_SIZE - 1]);
        assert_eq!(second.output, numbered[FRAME_SIZE - 1..FRAME_SIZE * 2 - 1]);
        assert_eq!(second.output, replay.output);
        assert_eq!(second.next_cursor, replay.next_cursor);
        assert!(!replay.resync);
    }

    #[test]
    fn resync_keeps_only_the_bounded_tail_and_skips_split_utf8_prefix() {
        let mut buffer = OutputBuffer::default();
        buffer.append("😀".as_bytes());
        buffer.append(&vec![b'.'; OUTPUT_CAPACITY - 2]);
        let replay = buffer.snapshot(0, None);
        assert!(replay.resync);
        assert_eq!(buffer.bytes.len(), OUTPUT_CAPACITY);
        assert_eq!(buffer.first, 2);
        assert_eq!(replay.output, vec![b'.'; FRAME_SIZE]);
        assert_eq!(replay.next_cursor, (FRAME_SIZE + 4).to_string());
    }

    #[test]
    fn frames_preserve_a_character_split_across_reads_until_exit() {
        let mut buffer = OutputBuffer::default();
        let symbol = "😀".as_bytes();
        buffer.append(&symbol[..2]);
        let first = buffer.snapshot(0, Some(0));
        buffer.append(&symbol[2..]);
        buffer.closed = true;
        let last = buffer.snapshot(first.next_cursor.parse().unwrap(), Some(0));
        assert_eq!(first.exit_code, None);
        assert_eq!(last.exit_code, Some(0));
        assert_eq!([first.output, last.output].concat(), symbol);
    }

    fn request(program: &str, args: &[&str], directory: &Path) -> LaunchRequest {
        LaunchRequest {
            model: None,
            gateway: None,
            harness: None,
            agent: false,
            program: program.into(),
            args: args.iter().map(|arg| (*arg).into()).collect(),
            directory: directory.to_string_lossy().into(),
            cols: 80,
            rows: 24,
        }
    }

    #[test]
    #[cfg_attr(
        target_os = "linux",
        ignore = "requires an unlocked Secret Service keyring"
    )]
    fn gateway_session_passes_model_and_scoped_child_credential() {
        let folder = tempfile::tempdir().unwrap();
        let launcher = folder
            .path()
            .join(if cfg!(windows) { "codex.cmd" } else { "codex" });
        let source = if cfg!(windows) {
            "@if defined AGENTIC_COMMAND_LITELLM_KEY echo credential-present\r\n@echo %*\r\n@exit /b 0\r\n"
        } else {
            "#!/bin/sh\n[ -z \"$AGENTIC_COMMAND_LITELLM_KEY\" ] || printf 'credential-present\\n'\nprintf '%s\\n' \"$@\"\n"
        };
        std::fs::write(&launcher, source).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let sessions = Session::default();
        sessions.open_profile(folder.path().into(), false).unwrap();
        sessions
            .set_harness_override(HarnessId::Codex, Some(launcher))
            .unwrap();
        let gateway = sessions.gateway().unwrap();
        let endpoint = gateway
            .save("https://example.test", "fixture-launch-secret")
            .unwrap();
        let managed = LaunchRequest {
            harness: Some(HarnessId::Codex),
            model: Some("coding-default".into()),
            gateway: Some(endpoint),
            ..request("", &[], folder.path())
        };
        let launched = sessions.create(managed, None, None);
        gateway.remove().unwrap();
        launched.unwrap();
        let (output, exit) = poll_until_exit(&sessions);
        assert_eq!(exit, 0);
        assert!(output.contains("credential-present"));
        assert!(output.contains("coding-default"));
        assert!(output.contains("https://example.test/v1"));
        assert!(!output.contains("fixture-launch-secret"));
        sessions.persist_profile().unwrap();
        let profile = std::fs::read_to_string(folder.path().join("sessions.json")).unwrap();
        assert!(profile.contains("coding-default"));
        assert!(!profile.contains("fixture-launch-secret"));
    }

    #[test]
    fn saved_model_and_gateway_round_trip_without_credentials() {
        let raw = serde_json::json!({
            "program": "", "harness": "codex", "args": [], "directory": "/workspace",
            "cols": 80, "rows": 24, "model": "coding-default",
            "gateway": "https://gateway.example/v1", "credential": "never-persist-this"
        });
        let request: LaunchRequest = serde_json::from_value(raw).unwrap();
        let stored = serde_json::to_value(request).unwrap();
        assert_eq!(stored["gateway"], "https://gateway.example/v1");
        assert_eq!(stored["model"], "coding-default");
        assert!(!stored.to_string().contains("never-persist-this"));
    }

    #[test]
    fn saved_harness_identity_round_trips_and_legacy_programs_still_load() {
        let legacy = serde_json::json!({
            "program": "custom-codex", "args": ["resume"], "directory": "/workspace",
            "cols": 80, "rows": 24
        });
        let request: LaunchRequest = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(request.program, "custom-codex");
        let mut managed = legacy;
        managed["harness"] = "codex".into();
        let request: LaunchRequest = serde_json::from_value(managed).unwrap();
        assert_eq!(serde_json::to_value(request).unwrap()["harness"], "codex");
    }

    fn poll_until_exit(session: &Session) -> (String, u32) {
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut bytes = Vec::new();
        while Instant::now() < deadline {
            let update = session
                .snapshot(session.current_id().unwrap().unwrap(), bytes.len() as u64)
                .expect("snapshot session");
            assert!(!update.resync);
            bytes.extend(update.output);
            if let Some(exit) = update.exit_code {
                return (String::from_utf8_lossy(&bytes).into_owned(), exit);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!(
            "PTY did not exit; received {:?}",
            String::from_utf8_lossy(&bytes)
        );
    }

    #[test]
    fn restored_harness_uses_the_current_override_on_restart() {
        fn launcher(folder: &Path, marker: &str) -> PathBuf {
            std::fs::create_dir_all(folder).unwrap();
            let path = folder.join(if cfg!(windows) { "codex.cmd" } else { "codex" });
            let script = if cfg!(windows) {
                format!("@echo {marker}-%~1\r\n@exit /b 0\r\n")
            } else {
                format!("#!/bin/sh\nprintf '%s-%s\\n' '{marker}' \"$1\"\n")
            };
            std::fs::write(&path, script).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            }
            path
        }

        let fixture = tempfile::tempdir().unwrap();
        let profile = fixture.path().join("profile");
        std::fs::create_dir(&profile).unwrap();
        let old = launcher(&fixture.path().join("old"), "old-launcher");
        let new = launcher(&fixture.path().join("new"), "new-launcher");
        let id = {
            let sessions = Session::default();
            sessions.open_profile(profile.clone(), false).unwrap();
            sessions
                .set_harness_override(HarnessId::Codex, Some(old.clone()))
                .unwrap();
            let mut launch = request("", &["resume"], fixture.path());
            launch.harness = Some(HarnessId::Codex);
            let id = sessions
                .create(launch, Some("Saved Codex".into()), None)
                .unwrap()
                .id;
            assert!(poll_until_exit(&sessions).0.contains("old-launcher-resume"));
            sessions.persist_profile().unwrap();
            id
        };
        std::fs::remove_file(old).unwrap();
        let restored = Session::default();
        restored.open_profile(profile, false).unwrap();
        assert_eq!(
            restored
                .restart(id, 80, 24)
                .err()
                .expect("missing override")
                .code,
            "launchFailed"
        );
        assert!(!restored.list().unwrap()[0].is_running);
        restored
            .set_harness_override(HarnessId::Codex, Some(new))
            .unwrap();
        let result = restored.restart(id, 80, 24).unwrap();
        assert_eq!(result.id, id);
        assert!(poll_until_exit(&restored).0.contains("new-launcher-resume"));
        restored
            .set_harness_override(HarnessId::Codex, None)
            .unwrap();
        assert!(restored.preferences().unwrap().harness_overrides.is_empty());
    }

    #[test]
    fn missing_executable_returns_structured_error() {
        let session = Session::default();
        let failure = session.start(request(
            "invalid-agentic-command-fixture-executable",
            &[],
            &std::env::temp_dir(),
        ));
        assert_eq!(failure.unwrap_err().code, "launchFailed");
    }

    #[test]
    fn pty_advertises_color_capable_terminal() {
        let session = Session::default();
        let (program, args): (&str, &[&str]) = if cfg!(windows) {
            (
                "powershell.exe",
                &[
                    "-NoProfile",
                    "-Command",
                    "[Console]::WriteLine($env:TERM + '|' + $env:COLORTERM)",
                ],
            )
        } else {
            (
                "/bin/sh",
                &["-c", "printf '%s|%s\\n' \"$TERM\" \"$COLORTERM\""],
            )
        };
        session
            .start(request(program, args, &std::env::temp_dir()))
            .unwrap();
        let (output, exit) = poll_until_exit(&session);
        assert_eq!(exit, 0);
        assert!(output.contains("xterm-256color|truecolor"), "{output:?}");
    }

    #[test]
    fn stale_operations_do_not_touch_the_replacement_session() {
        let session = Session::default();
        let (program, args): (&str, &[&str]) = if cfg!(windows) {
            (
                "powershell.exe",
                &["-NoProfile", "-Command", "Start-Sleep -Seconds 60"],
            )
        } else {
            ("/bin/sh", &["-c", "sleep 60"])
        };
        let launch = || request(program, args, &std::env::temp_dir());
        let previous = session.start(launch()).unwrap();
        session.stop(previous).unwrap();
        let current = session.start(launch()).unwrap();

        assert_ne!(previous, current);
        assert_eq!(
            session.write(previous, "stale").unwrap_err().code,
            "notRunning"
        );
        assert_eq!(
            session.resize(previous, 100, 20).unwrap_err().code,
            "notRunning"
        );
        assert_eq!(session.stop(previous).unwrap_err().code, "notRunning");
        assert_eq!(session.current_id().unwrap(), Some(current));
        session.resize(current, 101, 31).unwrap();
        session.stop(current).unwrap();
    }

    #[test]
    fn named_and_manual_terminals_replay_and_restart_independently() {
        fn launch(marker: &str) -> LaunchRequest {
            let temp_dir = std::env::temp_dir();
            if cfg!(windows) {
                let script = format!("[Console]::WriteLine('{marker}'); $null = Read-Host 'continue'; [Console]::WriteLine('ack-{marker}'); $null = Read-Host 'finish'");
                request(
                    "powershell.exe",
                    &["-NoProfile", "-Command", &script],
                    &temp_dir,
                )
            } else {
                let script = format!("printf '%s\\n' '{marker}'; read -r value; printf '%s\\n' 'ack-{marker}'; read -r value");
                request("/bin/sh", &["-c", &script], &temp_dir)
            }
        }
        fn read_until(session: &Session, process_id: u32, marker: &str) -> String {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut output = Vec::new();
            let mut cursor = 0;
            loop {
                let frame = session.snapshot(process_id, cursor).unwrap();
                cursor = frame.next_cursor.parse().unwrap();
                output.extend(frame.output);
                let text = String::from_utf8_lossy(&output);
                if text.contains(marker) {
                    return text.into_owned();
                }
                assert!(Instant::now() < deadline, "No {marker} in {text:?}");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let sessions = Session::default();
        sessions.watch_background_exits().unwrap();
        let first = sessions
            .create(
                LaunchRequest {
                    agent: true,
                    ..launch("alpha-marker")
                },
                Some("Alpha".into()),
                None,
            )
            .unwrap();
        let second = sessions
            .create(launch("bravo-marker"), Some("Bravo".into()), None)
            .unwrap();
        let manual = sessions
            .create(
                LaunchRequest {
                    agent: true,
                    ..launch("manual-marker")
                },
                None,
                Some(second.id),
            )
            .unwrap();
        let alpha = first.process_id.unwrap();
        let bravo = second.process_id.unwrap();
        let manual_process = manual.process_id.unwrap();
        let named = sessions.named_sessions().unwrap();
        assert_eq!(named.len(), 2);
        assert_eq!(named[0].id, first.id);
        assert_eq!(named[0].label, "Alpha");
        assert!(named[0].is_running);
        assert_ne!(named[0].session_key, named[1].session_key);
        assert!(sessions.agent_directory(alpha).is_some());
        assert!(sessions.agent_directory(bravo).is_none());
        assert!(sessions.agent_directory(manual_process).is_none());
        let alpha_read = sessions.begin_read(alpha).unwrap();
        let bravo_read = sessions.begin_read(bravo).unwrap();
        assert!(sessions.is_current_read(alpha, alpha_read.sequence));
        assert!(sessions.is_current_read(bravo, bravo_read.sequence));
        assert!(!Arc::ptr_eq(&alpha_read.changed, &bravo_read.changed));
        sessions.cancel_read(alpha).unwrap();
        let remounted = sessions.begin_read(alpha).unwrap();
        assert!(!sessions.is_current_read(alpha, alpha_read.sequence));
        assert!(sessions.is_current_read(alpha, remounted.sequence));
        assert!(sessions.is_current_read(bravo, bravo_read.sequence));
        for (id, marker) in [
            (alpha, "alpha-marker"),
            (bravo, "bravo-marker"),
            (manual_process, "manual-marker"),
        ] {
            for _ in 0..2 {
                let text = read_until(&sessions, id, marker);
                assert_eq!(text.matches(marker).count(), 1);
                for other in ["alpha-marker", "bravo-marker", "manual-marker"] {
                    assert!(marker == other || !text.contains(other));
                }
            }
        }
        let alpha_manual = sessions
            .create(launch("alpha-manual-end"), None, Some(first.id))
            .unwrap();
        let restarted = sessions.restart(first.id, 80, 24).unwrap();
        assert_eq!(restarted.id, first.id);
        assert_eq!(
            sessions.named_sessions().unwrap()[0].session_key,
            named[0].session_key
        );
        assert_ne!(restarted.process_id, first.process_id);
        assert!(sessions.agent_directory(alpha).is_none());
        assert!(sessions
            .agent_directory(restarted.process_id.unwrap())
            .is_some());
        assert!(!sessions.is_current_read(alpha, remounted.sequence));
        assert!(sessions.is_current_read(bravo, bravo_read.sequence));
        assert!(sessions
            .write(alpha_manual.process_id.unwrap(), "stale")
            .is_err());
        assert_eq!(
            sessions.write(alpha, "stale").unwrap_err().code,
            "notRunning"
        );
        assert_eq!(
            sessions.snapshot(alpha, 0).err().unwrap().code,
            "notRunning"
        );
        read_until(&sessions, restarted.process_id.unwrap(), "alpha-marker");
        let enter = if cfg!(windows) { "\r\n" } else { "\n" };
        sessions.write(bravo, enter).unwrap();
        sessions.write(manual_process, enter).unwrap();
        read_until(&sessions, bravo, "ack-bravo-marker");
        read_until(&sessions, manual_process, "ack-manual-marker");
        sessions.stop(restarted.process_id.unwrap()).unwrap();
        let records = sessions.list().unwrap();
        assert!(!records[0].is_running);
        assert!(records[1].is_running);
        assert!(records[2].is_running);
        read_until(&sessions, restarted.process_id.unwrap(), "alpha-marker");
        sessions.close(manual.id).unwrap();
        assert_eq!(
            sessions
                .list()
                .unwrap()
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            vec![first.id, second.id]
        );
        assert_eq!(
            sessions.write(manual_process, "closed").unwrap_err().code,
            "notRunning"
        );
        let closed_with_owner = sessions
            .create(launch("owner-close-end"), None, Some(second.id))
            .unwrap();
        sessions.close(second.id).unwrap();
        assert_eq!(sessions.list().unwrap().len(), 1);
        assert!(sessions
            .write(closed_with_owner.process_id.unwrap(), "closed")
            .is_err());
        let natural = sessions
            .create(launch("background-owner"), None, None)
            .unwrap();
        let background_manual = sessions
            .create(launch("background-manual"), None, Some(natural.id))
            .unwrap();
        let process_id = natural.process_id.unwrap();
        // Observe the state directly. A list request would itself refresh exit status.
        read_until(&sessions, process_id, "background-owner");
        sessions.write(process_id, enter).unwrap();
        read_until(&sessions, process_id, "ack-background-owner");
        sessions.write(process_id, enter).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let observed = sessions
                .access(|records| {
                    Ok(
                        records[&natural.id].running.as_ref().unwrap().exit_code == Some(0)
                            && !records.contains_key(&background_manual.id),
                    )
                })
                .unwrap();
            if observed {
                break;
            }
            assert!(Instant::now() < deadline, "background owner was not reaped");
            std::thread::sleep(Duration::from_millis(20));
        }
        sessions.stop_for_shutdown().unwrap();
    }

    #[test]
    fn interactive_shell_round_trips_input_and_exit() {
        let directory =
            std::env::temp_dir().join(format!("agentic pty fixture {}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let session = Session::default();
        let (program, args, commands) = if cfg!(windows) {
            (
                "powershell.exe",
                vec!["-NoLogo", "-NoProfile", "-NoExit", "-Command", "Remove-Module PSReadLine -ErrorAction SilentlyContinue"],
                "[Console]::WriteLine('first-' + 'marker')\r\n[Console]::WriteLine('second-' + 'marker')\r\n[Console]::WriteLine((Get-Location).Path)\r\n[Console]::WriteLine(\"$([Console]::WindowHeight) $([Console]::WindowWidth)\")\r\nexit 17\r\n",
            )
        } else {
            (
                "/bin/sh",
                vec!["-i"],
                "printf 'first-%s\\n' marker\nprintf 'second-%s\\n' marker\npwd\nstty size\nexit 17\n",
            )
        };
        let id = session.start(request(program, &args, &directory)).unwrap();
        session.resize(id, 101, 31).unwrap();
        session.write(id, commands).unwrap();
        let (output, exit) = poll_until_exit(&session);
        std::fs::remove_dir(&directory).unwrap();
        assert_eq!(exit, 17, "{output:?}");
        assert!(
            output.contains("first-marker") && output.contains("second-marker"),
            "{output:?}"
        );
        assert!(output.contains("agentic pty fixture"), "{output:?}");
        assert!(output.contains("31 101"), "{output:?}");
    }

    #[cfg(windows)]
    #[test]
    fn batch_launcher_handles_spaces_in_its_path_and_argument() {
        let directory =
            std::env::temp_dir().join(format!("agentic batch fixture {}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let script = directory.join("launch test.cmd");
        std::fs::write(
            &script,
            "@echo off\r\nset /p ignored=\r\necho [%~1]\r\nexit /b 19\r\n",
        )
        .unwrap();
        let session = Session::default();
        session
            .start(request(
                script.to_str().unwrap(),
                &["with spaces"],
                &directory,
            ))
            .unwrap();
        session
            .write(session.current_id().unwrap().unwrap(), "continue\r\n")
            .unwrap();
        let (output, exit) = poll_until_exit(&session);
        std::fs::remove_file(script).unwrap();
        std::fs::remove_dir(directory).unwrap();
        assert_eq!(exit, 19, "{output:?}");
        assert!(output.contains("[with spaces]"), "{output:?}");
    }

    #[test]
    fn stop_terminates_the_shell_and_a_running_child() {
        assert_process_cleanup(true);
    }

    #[test]
    fn shutdown_drops_the_shell_and_a_running_child() {
        assert_process_cleanup(false);
    }

    #[test]
    fn natural_exit_stops_a_child_spawned_during_launcher_startup() {
        let session = Session::default();
        let (program, args) = if cfg!(windows) {
            ("powershell.exe", vec!["-NoLogo", "-NoProfile", "-Command",
                "$child = Start-Process cmd.exe -ArgumentList '/d','/c','ping -n 60 127.0.0.1 > nul' -PassThru -WindowStyle Hidden; [Console]::WriteLine('child-' + $child.Id); exit 31"])
        } else {
            (
                "/bin/sh",
                vec!["-c", "sleep 60 & printf 'child-%s\\n' \"$!\"; exit 31"],
            )
        };
        session
            .start(request(program, &args, &std::env::temp_dir()))
            .unwrap();
        let (output, exit) = poll_until_exit(&session);
        assert_eq!(exit, 31, "{output:?}");
        let child = output
            .lines()
            .find_map(|line| {
                let (_, number) = line.split_once("child-")?;
                number.trim().parse::<u32>().ok()
            })
            .unwrap_or_else(|| panic!("Missing startup child ID: {output:?}"));
        let deadline = Instant::now() + Duration::from_secs(5);
        while process_alive(child) {
            assert!(
                Instant::now() < deadline,
                "Startup child {child} survived launcher exit"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn assert_process_cleanup(explicit_stop: bool) {
        let session = Session::default();
        let (program, args, commands) = if cfg!(windows) {
            ("powershell.exe", vec!["-NoLogo", "-NoProfile", "-NoExit", "-Command", "Remove-Module PSReadLine -ErrorAction SilentlyContinue"],
                "$child = Start-Process cmd.exe -ArgumentList '/d','/c','ping -n 60 127.0.0.1 > nul' -PassThru -WindowStyle Hidden\r\n[Console]::WriteLine('pids-' + $PID + ',' + $child.Id)\r\n")
        } else {
            (
                "/bin/sh",
                vec!["-i"],
                "sleep 60 &\nprintf 'pids-%s,%s\\n' \"$$\" \"$!\"\n",
            )
        };
        session
            .start(request(program, &args, &std::env::temp_dir()))
            .unwrap();
        session
            .write(session.current_id().unwrap().unwrap(), commands)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut output = Vec::new();
        let pids = loop {
            let frame = session
                .snapshot(session.current_id().unwrap().unwrap(), output.len() as u64)
                .unwrap();
            output.extend(frame.output);
            let display = String::from_utf8_lossy(&output);
            if let Some(pair) = display.lines().find_map(|line| {
                let (_, suffix) = line.split_once("pids-")?;
                let (parent, child) = suffix.trim().split_once(',')?;
                Some([parent.parse::<u32>().ok()?, child.parse::<u32>().ok()?])
            }) {
                break pair;
            }
            assert!(
                Instant::now() < deadline,
                "Missing shell and child IDs: {display:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(pids.iter().all(|pid| process_alive(*pid)));
        if explicit_stop {
            session
                .stop(session.current_id().unwrap().unwrap())
                .unwrap();
        }
        drop(session);
        let deadline = Instant::now() + Duration::from_secs(10);
        while pids.iter().any(|pid| process_alive(*pid)) {
            assert!(
                Instant::now() < deadline,
                "Processes survived stop: {pids:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(windows)]
    fn process_alive(pid: u32) -> bool {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};
        const SYNCHRONIZE: u32 = 0x0010_0000;
        unsafe {
            let handle = OpenProcess(SYNCHRONIZE, 0, pid);
            if handle.is_null() {
                return false;
            }
            let pending = WaitForSingleObject(handle, 0) == WAIT_TIMEOUT;
            CloseHandle(handle);
            pending
        }
    }

    #[cfg(target_os = "linux")]
    fn process_alive(pid: u32) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|stat| {
                stat.rsplit_once(") ")
                    .and_then(|(_, rest)| rest.chars().next())
            })
            .is_some_and(|state| state != 'Z' && state != 'X')
    }
}
