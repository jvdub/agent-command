use crate::infrastructure::pty::Pty;
use portable_pty::PtySize;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

const OUTPUT_CAPACITY: usize = 256 * 1024;
const FRAME_SIZE: usize = 16 * 1024;

#[derive(Clone, Default)]
pub struct Session(Arc<State>);

#[derive(Default)]
struct State {
    running: Mutex<Option<Running>>,
    shutting_down: AtomicBool,
    next_id: AtomicU32,
    read_sequence: AtomicU32,
    changed: Arc<Notify>,
}

struct Running {
    pty: Pty,
    id: u32,
    finished: bool,
    output: Arc<Mutex<OutputBuffer>>,
    exit_code: Option<u32>,
}

#[derive(Default)]
struct OutputBuffer {
    bytes: VecDeque<u8>,
    first: u64,
    closed: bool,
}

#[derive(Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRequest {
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
    fn access<T>(
        &self,
        use_session: impl FnOnce(&mut Option<Running>) -> Result<T, TerminalError>,
    ) -> Result<T, TerminalError> {
        let mut session = self.0.running.lock().map_err(|e| error("sessionLock", e))?;
        use_session(&mut session)
    }

    pub fn start(&self, request: LaunchRequest) -> Result<u32, TerminalError> {
        let size = terminal_size(request.cols, request.rows)?;
        let directory = Path::new(&request.directory);
        if !directory.is_absolute() || !directory.is_dir() {
            return Err(error(
                "invalidDirectory",
                "Select an existing absolute working directory",
            ));
        }
        self.access(|session| {
            if self.0.shutting_down.load(Ordering::Acquire) {
                return Err(error("shuttingDown", "The desktop application is closing"));
            }
            if session.as_ref().is_some_and(|running| !running.finished) {
                return Err(error("alreadyRunning", "A terminal session already exists"));
            }
            let (pty, mut reader) = Pty::start(&request.program, &request.args, directory, size)
                .map_err(|e| error("launchFailed", e))?;
            let output = Arc::new(Mutex::new(OutputBuffer::default()));
            let worker_output = output.clone();
            let changed = Arc::clone(&self.0.changed);
            std::thread::Builder::new()
                .name("terminal-reader".into())
                .spawn(move || {
                    let mut chunk = [0u8; 8192];
                    loop {
                        match reader.read(&mut chunk) {
                            Ok(0) => break,
                            Ok(count) => {
                                let Ok(mut buffer) = worker_output.lock() else {
                                    return;
                                };
                                buffer.append(&chunk[..count]);
                                changed.notify_waiters();
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                            Err(_) => break,
                        }
                    }
                    if let Ok(mut buffer) = worker_output.lock() {
                        buffer.closed = true;
                    }
                    changed.notify_waiters();
                })
                .map_err(|e| error("readerFailed", e))?;
            let id = self.0.next_id.fetch_add(1, Ordering::Relaxed) + 1;
            *session = Some(Running {
                pty,
                id,
                finished: false,
                output,
                exit_code: None,
            });
            self.0.changed.notify_waiters();
            Ok(id)
        })
    }

    pub fn write(&self, id: u32, input: &str) -> Result<(), TerminalError> {
        if input.len() > 16 * 1024 {
            return Err(error(
                "inputLimit",
                "Terminal input exceeds the per-request limit",
            ));
        }
        let writer = self.access(|session| {
            let running = session
                .as_ref()
                .filter(|running| running.id == id)
                .ok_or_else(|| error("notRunning", "Start a terminal first"))?;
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
        self.access(|session| {
            let running = session
                .as_ref()
                .filter(|running| running.id == id)
                .ok_or_else(|| error("notRunning", "Start a terminal first"))?;
            running
                .pty
                .master
                .as_ref()
                .ok_or_else(|| error("notRunning", "The process has exited"))?
                .resize(size)
                .map_err(|e| error("resizeFailed", e))
        })
    }

    pub fn current_id(&self) -> Result<Option<u32>, TerminalError> {
        self.access(|session| Ok(session.as_ref().map(|running| running.id)))
    }

    pub fn begin_read(&self, session_id: u32) -> Result<u32, TerminalError> {
        self.access(|session| {
            if session.as_ref().map(|running| running.id) != Some(session_id) {
                return Err(error("notRunning", "Terminal session is unavailable"));
            }
            let read = self
                .0
                .read_sequence
                .fetch_add(1, Ordering::AcqRel)
                .wrapping_add(1);
            self.0.changed.notify_waiters();
            Ok(read)
        })
    }

    pub fn is_current_read(&self, read: u32) -> bool {
        self.0.read_sequence.load(Ordering::Acquire) == read
    }

    pub fn changed(&self) -> &Notify {
        &self.0.changed
    }

    pub fn snapshot(&self, id: u32, cursor: u64) -> Result<Snapshot, TerminalError> {
        self.access(|session| {
            let running = session
                .as_mut()
                .filter(|running| running.id == id)
                .ok_or_else(|| error("notRunning", "Start a terminal first"))?;
            if running.exit_code.is_none() {
                running.exit_code = running.pty.try_exit().map_err(|e| error("waitFailed", e))?;
            }
            let snapshot = {
                let buffer = running.output.lock().map_err(|e| error("outputLock", e))?;
                buffer.snapshot(cursor, running.exit_code)
            };
            if snapshot.exit_code.is_some() {
                running.finished = true;
            }
            Ok(snapshot)
        })
    }

    pub fn stop(&self, id: u32) -> Result<(), TerminalError> {
        self.stop_matching(Some(id))
    }

    pub fn stop_for_shutdown(&self) -> Result<(), TerminalError> {
        self.stop_matching(None)
    }

    fn stop_matching(&self, id: Option<u32>) -> Result<(), TerminalError> {
        self.access(|session| {
            if id.is_some() && session.as_ref().map(|running| running.id) != id {
                return Err(error("notRunning", "Terminal session is unavailable"));
            }
            if let Some(running) = session.as_mut() {
                running.pty.stop().map_err(|e| error("stopFailed", e))?;
                *session = None;
                self.0.changed.notify_waiters();
            }
            Ok(())
        })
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
            program: program.into(),
            args: args.iter().map(|arg| (*arg).into()).collect(),
            directory: directory.to_string_lossy().into(),
            cols: 80,
            rows: 24,
        }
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
