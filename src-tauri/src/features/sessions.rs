use crate::infrastructure::pty::Pty;
use portable_pty::PtySize;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const OUTPUT_CAPACITY: usize = 256 * 1024;
const POLL_SIZE: usize = 16 * 1024;

#[derive(Clone, Default)]
pub struct Session(Arc<State>);

#[derive(Default)]
struct State {
    running: Mutex<Option<Running>>,
    shutting_down: AtomicBool,
}

struct Running {
    pty: Pty,
    output: Arc<Mutex<OutputBuffer>>,
    exit_code: Option<u32>,
}

#[derive(Default)]
struct OutputBuffer {
    bytes: VecDeque<u8>,
    dropped: bool,
    closed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRequest {
    pub(crate) program: String,
    pub(crate) args: Vec<String>,
    pub(crate) directory: String,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

#[derive(Debug, Serialize)]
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub(crate) output: Vec<u8>,
    output_dropped: bool,
    exit_code: Option<u32>,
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

    pub fn start(&self, request: LaunchRequest) -> Result<(), TerminalError> {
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
            if session.is_some() {
                return Err(error("alreadyRunning", "A terminal session already exists"));
            }
            let (pty, mut reader) = Pty::start(&request.program, &request.args, directory, size)
                .map_err(|e| error("launchFailed", e))?;
            let output = Arc::new(Mutex::new(OutputBuffer::default()));
            let worker_output = output.clone();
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
                                let excess =
                                    (buffer.bytes.len() + count).saturating_sub(OUTPUT_CAPACITY);
                                buffer.bytes.drain(..excess);
                                buffer.dropped |= excess > 0;
                                buffer.bytes.extend(&chunk[..count]);
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                            Err(_) => break,
                        }
                    }
                    if let Ok(mut buffer) = worker_output.lock() {
                        buffer.closed = true;
                    }
                })
                .map_err(|e| error("readerFailed", e))?;
            *session = Some(Running {
                pty,
                output,
                exit_code: None,
            });
            Ok(())
        })
    }

    pub fn write(&self, input: &str) -> Result<(), TerminalError> {
        if input.len() > 16 * 1024 {
            return Err(error(
                "inputLimit",
                "Terminal input exceeds the per-request limit",
            ));
        }
        let writer = self.access(|session| {
            let running = session
                .as_ref()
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

    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), TerminalError> {
        let size = terminal_size(cols, rows)?;
        self.access(|session| {
            let running = session
                .as_ref()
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

    pub fn poll(&self) -> Result<Snapshot, TerminalError> {
        self.access(|session| {
            let running = session
                .as_mut()
                .ok_or_else(|| error("notRunning", "Start a terminal first"))?;
            if running.exit_code.is_none() {
                running.exit_code = running.pty.try_exit().map_err(|e| error("waitFailed", e))?;
            }
            let snapshot = {
                let mut buffer = running.output.lock().map_err(|e| error("outputLock", e))?;
                let count = buffer.bytes.len().min(POLL_SIZE);
                let output = buffer.bytes.drain(..count).collect();
                let output_dropped = std::mem::take(&mut buffer.dropped);
                let exit_code = if buffer.closed && buffer.bytes.is_empty() {
                    running.exit_code
                } else {
                    None
                };
                Snapshot {
                    output,
                    output_dropped,
                    exit_code,
                }
            };
            if snapshot.exit_code.is_some() {
                *session = None;
            }
            Ok(snapshot)
        })
    }

    pub fn stop(&self) -> Result<(), TerminalError> {
        self.access(|session| {
            if let Some(running) = session.as_mut() {
                running.pty.stop().map_err(|e| error("stopFailed", e))?;
                *session = None;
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
            let update = session.poll().expect("poll session");
            assert!(!update.output_dropped);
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
        session.start(request(program, &args, &directory)).unwrap();
        session.resize(101, 31).unwrap();
        session.write(commands).unwrap();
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
        session.write("continue\r\n").unwrap();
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
        session.write(commands).unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut output = Vec::new();
        let pids = loop {
            output.extend(session.poll().unwrap().output);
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
            session.stop().unwrap();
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
