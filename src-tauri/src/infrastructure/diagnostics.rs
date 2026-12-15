use serde::Serialize;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::PathBuf,
    sync::mpsc::{self, SyncSender},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const LOG_NAME: &str = "agentic-command.log";
const PREVIOUS_LOG_NAME: &str = "agentic-command.log.1";
const LOCK_NAME: &str = "agentic-command.log.lock";
const FILE_LIMIT: u64 = 1024 * 1024;
#[cfg(test)]
const TAIL_LIMIT: u64 = 64 * 1024;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    InvalidRequest,
    NotFound,
    PermissionDenied,
    Unavailable,
    Internal,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Start,
    Restart,
    Stop,
    Close,
    Select,
    Resize,
    Input,
    Read,
    Profile,
    List,
}

/// Persist only typed fields. Never add command, output, path, or raw error fields.
#[derive(Clone, Copy, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Startup,
    SessionStarted {
        session_id: u32,
    },
    SessionLaunchFailed {
        reason: FailureKind,
    },
    SessionStopped {
        session_id: u32,
    },
    SessionExited {
        session_id: u32,
        exit_code: Option<u32>,
    },
    IpcFailed {
        operation: Operation,
        reason: FailureKind,
    },
    Shutdown,
    ShutdownFailed {
        reason: FailureKind,
    },
}

#[derive(Serialize)]
struct Record {
    timestamp_ms: u64,
    #[serde(flatten)]
    event: Event,
}

pub struct Diagnostics {
    directory: PathBuf,
    file_limit: u64,
}

/// A slow or unavailable log disk must never stall the PTY or session lock.
#[derive(Clone, Default)]
pub struct EventSink(Option<SyncSender<Event>>);

impl EventSink {
    pub fn emit(&self, event: Event) {
        if let Some(sender) = &self.0 {
            let _ = sender.try_send(event);
        }
    }
}

pub struct LogWorker(mpsc::Receiver<()>);

impl LogWorker {
    pub fn wait_for_shutdown(self) {
        let _ = self.0.recv_timeout(Duration::from_secs(2));
    }
}

impl Diagnostics {
    pub fn start(self) -> io::Result<(EventSink, LogWorker)> {
        let (sender, events) = mpsc::sync_channel(256);
        let (flushed, done) = mpsc::channel();
        std::thread::Builder::new()
            .name("local-diagnostics".into())
            .spawn(move || {
                for event in events {
                    let _ = self.record(event);
                    if matches!(event, Event::Shutdown | Event::ShutdownFailed { .. }) {
                        break;
                    }
                }
                let _ = flushed.send(());
            })?;
        Ok((EventSink(Some(sender)), LogWorker(done)))
    }
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
            file_limit: FILE_LIMIT,
        }
    }

    fn record(&self, event: Event) -> io::Result<()> {
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let mut line = serde_json::to_vec(&Record {
            timestamp_ms: elapsed.as_millis().min(u128::from(u64::MAX)) as u64,
            event,
        })?;
        line.push(b'\n');
        let pending = line.len() as u64;
        if pending > self.file_limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Diagnostic record exceeds the file size limit",
            ));
        }

        let _lock = self.lock()?;
        let path = self.directory.join(LOG_NAME);
        let previous = self.directory.join(PREVIOUS_LOG_NAME);
        let mut length = match fs::metadata(&path) {
            Ok(metadata) => metadata.len(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
            Err(error) => return Err(error),
        };
        if length.saturating_add(pending) > self.file_limit {
            match fs::remove_file(&previous) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            fs::rename(&path, &previous)?;
            length = 0;
        }

        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        length = recover_partial_line(&mut file, length)?;
        if let Err(error) = file.write_all(&line) {
            // Discard a partial write when the filesystem still allows truncation.
            let _ = file.set_len(length);
            return Err(error);
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn recent(&self) -> io::Result<String> {
        let _lock = self.lock()?;
        read_tail(&self.directory.join(LOG_NAME), TAIL_LIMIT)
    }

    fn lock(&self) -> io::Result<File> {
        fs::create_dir_all(&self.directory)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join(LOCK_NAME))?;
        file.lock()?;
        Ok(file)
    }
}

fn recover_partial_line(file: &mut File, length: u64) -> io::Result<u64> {
    if length == 0 {
        return Ok(0);
    }
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0];
    file.read_exact(&mut last)?;
    if last[0] == b'\n' {
        return Ok(length);
    }

    file.rewind()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let complete = bytes
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |index| index as u64 + 1);
    file.set_len(complete)?;
    file.seek(SeekFrom::Start(complete))?;
    Ok(complete)
}

#[cfg(test)]
fn read_tail(path: &std::path::Path, limit: u64) -> io::Result<String> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(error) => return Err(error),
    };
    let size = file.metadata()?.len();
    let offset = size.saturating_sub(limit);
    // Include the preceding byte to distinguish a complete line at the cutoff.
    file.seek(SeekFrom::Start(offset.saturating_sub(1)))?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    let start = if offset == 0 {
        0
    } else {
        bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(bytes.len(), |index| index + 1)
    };
    let end = bytes
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(start, |index| (index + 1).max(start));
    String::from_utf8(bytes[start..end].to_vec())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn events(log: &str) -> Vec<Value> {
        log.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn records_useful_allowlisted_launch_failure_and_stop_fields() {
        let directory = tempfile::tempdir().unwrap();
        let log = Diagnostics::new(directory.path());
        assert_eq!(log.recent().unwrap(), "");
        log.record(Event::Startup).unwrap();
        log.record(Event::SessionLaunchFailed {
            reason: FailureKind::NotFound,
        })
        .unwrap();
        log.record(Event::SessionStopped { session_id: 14 })
            .unwrap();
        let entries = events(&log.recent().unwrap());
        assert_eq!(entries[0]["event"], "startup");
        assert!(entries[0]["timestamp_ms"].as_u64().is_some());
        assert_eq!(entries[1]["event"], "session_launch_failed");
        assert_eq!(entries[1]["reason"], "not_found");
        assert_eq!(entries[1].as_object().unwrap().len(), 3);
        assert_eq!(entries[2]["event"], "session_stopped");
        assert_eq!(entries[2]["session_id"], 14);
        assert_eq!(entries[2].as_object().unwrap().len(), 3);
    }

    #[test]
    fn rotation_enforces_file_limits_and_keeps_one_previous_file() {
        let directory = tempfile::tempdir().unwrap();
        let mut log = Diagnostics::new(directory.path());
        log.file_limit = 130;
        for session_id in 0..=10 {
            log.record(Event::SessionStopped { session_id }).unwrap();
        }

        let active = directory.path().join(LOG_NAME);
        let previous = directory.path().join(PREVIOUS_LOG_NAME);
        for path in [&active, &previous] {
            assert!(fs::metadata(path).unwrap().len() <= log.file_limit);
        }
        let current_events = events(&log.recent().unwrap());
        let previous_events = events(&fs::read_to_string(previous).unwrap());
        assert!(current_events.len() + previous_events.len() < 11);
        assert_eq!(current_events.last().unwrap()["session_id"], 10);
        assert!(
            previous_events.last().unwrap()["session_id"]
                .as_u64()
                .unwrap()
                < 10
        );
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 3);
    }

    #[test]
    fn independent_writers_preserve_complete_records() {
        let directory = tempfile::tempdir().unwrap();
        std::thread::scope(|scope| {
            for writer in 0..4 {
                let path = directory.path();
                scope.spawn(move || {
                    let log = Diagnostics::new(path);
                    for offset in 0..25 {
                        log.record(Event::SessionStarted {
                            session_id: writer * 25 + offset,
                        })
                        .unwrap();
                    }
                });
            }
        });
        let entries = events(&Diagnostics::new(directory.path()).recent().unwrap());
        let mut ids: Vec<_> = entries
            .iter()
            .map(|entry| entry["session_id"].as_u64().unwrap())
            .collect();
        ids.sort_unstable();
        assert_eq!(ids, (0..100).collect::<Vec<_>>());
    }

    #[test]
    fn tail_skips_partial_boundary_lines() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(LOG_NAME);
        fs::write(&path, b"old line\nsecond line\nincomplete").unwrap();
        assert_eq!(read_tail(&path, 22).unwrap(), "second line\n");
        assert_eq!(read_tail(&path, 21).unwrap(), "");
    }

    #[test]
    fn append_recovers_after_an_interrupted_record() {
        let directory = tempfile::tempdir().unwrap();
        let log = Diagnostics::new(directory.path());
        log.record(Event::Startup).unwrap();
        OpenOptions::new()
            .append(true)
            .open(directory.path().join(LOG_NAME))
            .unwrap()
            .write_all(br#"{"timestamp_ms":"#)
            .unwrap();
        log.record(Event::Shutdown).unwrap();
        let entries = events(&log.recent().unwrap());
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1]["event"], "shutdown");
    }
}
