use super::pty::Pty;
use portable_pty::PtySize;
use std::{
    io::{self, Read},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const OUTPUT_LIMIT: usize = 512 * 1024;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    Codex,
    Claude,
    OpenCode,
}

#[derive(Clone, Copy)]
pub enum Role {
    Implement,
    Verify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum State {
    Succeeded,
    Failed,
    Cancelled,
    TimedOut,
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Usage {
    pub input_tokens: u32,
    pub output_tokens: u32,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Outcome {
    pub state: State,
    pub usage: Usage,
    pub output: Vec<u8>,
}

pub fn execute(
    provider: Provider,
    role: Role,
    cwd: &Path,
    prompt: &str,
    cancel: &AtomicBool,
    timeout: Duration,
) -> io::Result<Outcome> {
    if prompt.is_empty() || prompt.len() > 24_000 || prompt.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid worker prompt",
        ));
    }
    let write = matches!(role, Role::Implement);
    let (program, args) = match provider {
        Provider::Codex => (
            "codex",
            vec![
                "--ask-for-approval",
                "never",
                "exec",
                "--ephemeral",
                "--json",
                "--sandbox",
                if write {
                    "workspace-write"
                } else {
                    "read-only"
                },
                "--",
                prompt,
            ],
        ),
        Provider::Claude => (
            "claude",
            vec![
                "-p",
                "--output-format",
                "stream-json",
                "--verbose",
                "--permission-mode",
                if write { "acceptEdits" } else { "plan" },
                "--max-turns",
                "20",
                "--",
                prompt,
            ],
        ),
        Provider::OpenCode => (
            "opencode",
            vec![
                "run",
                "--format",
                "json",
                "--agent",
                if write { "build" } else { "plan" },
                "--",
                prompt,
            ],
        ),
    };
    let args = args.into_iter().map(str::to_owned).collect::<Vec<_>>();
    execute_command(program, &args, cwd, cancel, timeout)
}

fn execute_direct(
    program: &str,
    args: &[String],
    cwd: &Path,
    cancel: &AtomicBool,
    timeout: Duration,
) -> io::Result<Outcome> {
    if cancel.load(Ordering::Acquire) {
        return Ok(Outcome {
            state: State::Cancelled,
            usage: Usage::default(),
            output: Vec::new(),
        });
    }
    // Windows PowerShell resolves relative locations inconsistently when the
    // process starts with a verbatim DOS path supplied by canonicalize().
    #[cfg(windows)]
    let launch_directory = {
        let text = cwd.to_string_lossy();
        if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
            std::path::PathBuf::from(format!(r"\\{unc}"))
        } else if let Some(dos) = text.strip_prefix(r"\\?\") {
            std::path::PathBuf::from(dos)
        } else {
            cwd.to_owned()
        }
    };
    #[cfg(windows)]
    let cwd = launch_directory.as_path();
    let (mut pty, mut output) = Pty::start(
        program,
        args,
        cwd,
        PtySize {
            rows: 24,
            cols: 160,
            pixel_width: 0,
            pixel_height: 0,
        },
    )
    .map_err(|_| io::Error::other("Unable to start scoped worker"))?;
    let reader = thread::Builder::new()
        .name("managed-worker-output".into())
        .spawn(move || {
            let mut captured = Vec::new();
            let mut chunk = [0; 8192];
            while let Ok(size @ 1..) = output.read(&mut chunk) {
                captured.extend_from_slice(&chunk[..size]);
                if captured.len() > OUTPUT_LIMIT {
                    captured.drain(..captured.len() - OUTPUT_LIMIT);
                }
            }
            captured
        })?;
    let started = Instant::now();
    let state = loop {
        let termination = if cancel.load(Ordering::Acquire) {
            Some(State::Cancelled)
        } else if started.elapsed() >= timeout {
            Some(State::TimedOut)
        } else {
            None
        };
        if let Some(state) = termination {
            pty.stop()?;
            break state;
        }
        if let Some(code) = pty.try_exit()? {
            break if code == 0 {
                State::Succeeded
            } else {
                State::Failed
            };
        }
        thread::sleep(Duration::from_millis(20));
    };
    drop(pty);
    let output = reader
        .join()
        .map_err(|_| io::Error::other("Worker output unavailable"))?;
    let usage = parse_usage(&output);
    Ok(Outcome {
        state,
        usage,
        output,
    })
}

fn parse_usage(output: &[u8]) -> Usage {
    let mut usage = Usage::default();
    for line in output.split(|byte| *byte == b'\n') {
        let Ok(event) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        let value = if event["type"] == "turn.completed" || event["type"] == "result" {
            &event["usage"]
        } else if event["type"] == "step_finish" {
            &event["part"]["tokens"]
        } else {
            continue;
        };
        let count = |primary: &str, alternate: &str| {
            value[primary]
                .as_u64()
                .or_else(|| value[alternate].as_u64())
                .unwrap_or_default()
                .min(u32::MAX as u64) as u32
        };
        usage.input_tokens = usage
            .input_tokens
            .saturating_add(count("input_tokens", "input"));
        usage.output_tokens = usage
            .output_tokens
            .saturating_add(count("output_tokens", "output"));
    }
    usage
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_provider_usage_and_ignores_unrelated_json() {
        let usage = parse_usage(
            br#"{"type":"turn.completed","usage":{"input_tokens":10,"output_tokens":4}}
{"type":"result","usage":{"input_tokens":2,"output_tokens":5}}
{"type":"step_finish","part":{"tokens":{"input":3,"output":1}}}
{"type":"other","usage":{"input_tokens":999}}
"#,
        );
        assert_eq!((usage.input_tokens, usage.output_tokens), (15, 10));
    }

    #[test]
    fn fixture_success_failure_and_timeout_are_distinct() {
        let worktree = tempfile::tempdir().unwrap();
        let cancelled = AtomicBool::new(false);
        #[cfg(windows)]
        let (program, prefix, commands) = (
            "powershell.exe",
            vec!["-NoProfile", "-NonInteractive", "-Command"],
            ["Write-Output READY", "exit 17", "Start-Sleep -Seconds 30"],
        );
        #[cfg(target_os = "linux")]
        let (program, prefix, commands) =
            ("/bin/sh", vec!["-c"], ["echo READY", "exit 17", "sleep 30"]);
        for (command, expected, timeout) in [
            (commands[0], State::Succeeded, Duration::from_secs(8)),
            (commands[1], State::Failed, Duration::from_secs(8)),
            (commands[2], State::TimedOut, Duration::from_millis(400)),
        ] {
            let args = prefix
                .iter()
                .copied()
                .chain([command])
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let outcome =
                execute_command(program, &args, worktree.path(), &cancelled, timeout).unwrap();
            assert_eq!(outcome.state, expected);
        }
        cancelled.store(true, Ordering::Release);
        let outcome = execute_command(
            program,
            &[],
            worktree.path(),
            &cancelled,
            Duration::from_secs(1),
        )
        .unwrap();
        assert_eq!(outcome.state, State::Cancelled);
    }
}

pub(crate) fn execute_command(
    program: &str,
    args: &[String],
    cwd: &Path,
    cancel: &AtomicBool,
    timeout: Duration,
) -> io::Result<Outcome> {
    #[cfg(all(target_os = "linux", not(test)))]
    {
        linux_helper::execute(program, args, cwd, cancel, timeout)
    }

    #[cfg(any(not(target_os = "linux"), test))]
    execute_direct(program, args, cwd, cancel, timeout)
}

#[cfg(target_os = "linux")]
pub(crate) fn helper_entry() -> Option<i32> {
    #[cfg(target_os = "linux")]
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--managed-worker-helper"))
    {
        return Some(if linux_helper::run().is_ok() { 0 } else { 1 });
    }

    None
}

#[cfg(target_os = "linux")]
mod linux_helper {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        path::PathBuf,
        sync::Arc,
    };

    #[cfg(not(test))]
    use std::{
        io::Write,
        process::{Command, Stdio},
    };

    const REQUEST_LIMIT: u64 = 256 * 1024;
    #[cfg(not(test))]
    const RESULT_LIMIT: u64 = OUTPUT_LIMIT as u64 * 5 + 4096;

    #[derive(serde::Serialize, serde::Deserialize)]
    struct Request {
        program: String,
        args: Vec<String>,
        cwd: PathBuf,
        timeout: Duration,
    }

    #[cfg(not(test))]
    pub(super) fn execute(
        program: &str,
        args: &[String],
        cwd: &Path,
        cancel: &AtomicBool,
        timeout: Duration,
    ) -> io::Result<Outcome> {
        let request = Request {
            program: program.into(),
            args: args.into(),
            cwd: cwd.into(),
            timeout,
        };
        let mut bytes = serde_json::to_vec(&request)?;
        if bytes.len() as u64 >= REQUEST_LIMIT {
            return Err(io::Error::other("Worker launch request too large"));
        }
        bytes.push(b'\n');

        let mut helper = Command::new(std::env::current_exe()?)
            .arg("--managed-worker-helper")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut lifetime = helper
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("Worker lifetime pipe unavailable"))?;
        if let Err(error) = lifetime.write_all(&bytes) {
            drop(lifetime);
            let _ = helper.wait();
            return Err(error);
        }
        let reader = helper
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("Worker result pipe unavailable"))?;
        let read_result = thread::spawn(move || {
            let mut bytes = Vec::new();
            reader.take(RESULT_LIMIT).read_to_end(&mut bytes)?;
            serde_json::from_slice::<Outcome>(&bytes).map_err(io::Error::from)
        });

        let mut lifetime = Some(lifetime);
        let status = loop {
            if cancel.load(Ordering::Acquire) {
                lifetime.take();
            }
            if let Some(status) = helper.try_wait()? {
                break status;
            }
            thread::sleep(Duration::from_millis(20));
        };
        if !status.success() {
            return Err(io::Error::other("Scoped worker helper failed"));
        }
        read_result
            .join()
            .map_err(|_| io::Error::other("Worker result unavailable"))?
    }

    pub(super) fn run() -> io::Result<()> {
        // The only owner of the write side is the application process. Keep
        // watching the read side after the request to detect application exit.
        let mut input = BufReader::new(io::stdin());
        let mut line = Vec::new();
        (&mut input)
            .take(REQUEST_LIMIT)
            .read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            return Err(io::Error::other("Incomplete worker request"));
        }
        let request: Request = serde_json::from_slice(&line)?;
        let cancel = Arc::new(AtomicBool::new(false));
        let watcher = Arc::clone(&cancel);
        thread::Builder::new()
            .name("managed-worker-lifetime".into())
            .spawn(move || {
                let _ = input.read(&mut [0]);
                watcher.store(true, Ordering::Release);
            })?;
        let outcome = execute_direct(
            &request.program,
            &request.args,
            &request.cwd,
            &cancel,
            request.timeout,
        )?;
        serde_json::to_writer(io::stdout().lock(), &outcome)?;
        Ok(())
    }
}

pub(crate) fn verified(output: &[u8]) -> bool {
    const MARKER: &str = "AGENTIC_VERIFY_PASSED";
    let text = String::from_utf8_lossy(output);
    for line in text.lines().rev() {
        let Some(begin) = line.find('{') else {
            continue;
        };
        let Some(end) = line.rfind('}') else {
            continue;
        };
        if begin >= end {
            continue;
        }
        let Ok(event) = serde_json::from_str::<serde_json::Value>(&line[begin..=end]) else {
            continue;
        };
        let message = match event.get("type").and_then(|value| value.as_str()) {
            Some("item.completed") if event["item"]["type"] == "agent_message" => {
                event["item"]["text"].as_str()
            }
            Some("result") if event["is_error"] == false => event["result"].as_str(),
            Some("text") => event["part"]["text"].as_str(),
            _ => None,
        };
        if let Some(message) = message {
            return message.trim_end().lines().last().map(str::trim) == Some(MARKER);
        }
    }
    false
}

#[cfg(test)]
#[test]
fn verification_ignores_quoted_requests_and_tool_output() {
    assert!(!verified(
        b"Return AGENTIC_VERIFY_PASSED only if checks pass"
    ));
    assert!(!verified(br#"{"type":"item.completed","item":{"type":"command_execution","output":"AGENTIC_VERIFY_PASSED"}}"#));
    assert!(verified(br#"{"type":"item.completed","item":{"type":"agent_message","text":"Checks passed.\nAGENTIC_VERIFY_PASSED"}}"#));
}

#[cfg(test)]
#[test]
#[ignore = "requires a local authenticated Codex CLI"]
fn codex_completes_benign_disposable_repository_fixture() {
    let root = tempfile::tempdir().unwrap();
    assert!(std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(root.path())
        .status()
        .unwrap()
        .success());
    let outcome = execute(Provider::Codex, Role::Implement, root.path(),
        "Create a file called greeting.txt containing exactly hello. Do not change any other files.",
        &AtomicBool::new(false), Duration::from_secs(75)).unwrap();
    assert_eq!(outcome.state, State::Succeeded);
    if !root.path().join("greeting.txt").is_file() {
        let text = String::from_utf8_lossy(&outcome.output);
        for line in text.lines() {
            let Some(start) = line.find('{') else {
                continue;
            };
            let Some(end) = line.rfind('}') else {
                continue;
            };
            if start >= end {
                continue;
            }
            if let Ok(event) = serde_json::from_str::<serde_json::Value>(&line[start..=end]) {
                if event["item"]["type"] == "agent_message" {
                    eprintln!("Provider fixture response: {}", event["item"]["text"]);
                }
            }
        }
    }
    assert_eq!(
        std::fs::read_to_string(root.path().join("greeting.txt"))
            .unwrap()
            .trim(),
        "hello"
    );
}
