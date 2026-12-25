use crate::features::sessions::{LaunchRequest, Session};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

const TIMEOUT: Duration = Duration::from_secs(25);
const INTERVAL: Duration = Duration::from_millis(25);
const MARKER: &str = "tauri-exit-pids=";

pub fn start(app: &AppHandle) {
    if std::env::var_os("AGENTIC_COMMAND_TERMINAL_EXIT_SMOKE").is_none() {
        return;
    }
    let Some(directory) = std::env::var_os("AGENTIC_COMMAND_SMOKE_PROFILE").map(PathBuf::from)
    else {
        app.exit(1);
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = exercise(&app, directory.clone()) {
            let _ = app.state::<Session>().stop_for_shutdown();
            let _ = std::fs::write(directory.join("terminal-exit-error"), &error);
            eprintln!("Native terminal exit smoke failed: {error}");
            app.exit(1);
        }
    });
}

fn exercise(app: &AppHandle, directory: PathBuf) -> Result<(), String> {
    let deadline = Instant::now() + TIMEOUT;
    let window = loop {
        if let Some(window) = app.get_webview_window("main") {
            break window;
        }
        if Instant::now() >= deadline {
            return Err("Main window did not appear".into());
        }
        std::thread::sleep(INTERVAL);
    };
    let (program, args) = if cfg!(windows) {
        let script = "$child = Start-Process powershell.exe -ArgumentList '-NoProfile','-Command','Start-Sleep -Seconds 60' -PassThru -WindowStyle Hidden; [Console]::WriteLine('tauri-exit-pids=' + $PID + ',' + $child.Id); Wait-Process -Id $child.Id";
        (
            "powershell.exe",
            vec!["-NoLogo", "-NoProfile", "-Command", script],
        )
    } else {
        let script = "sleep 60 & printf 'tauri-exit-pids=%s,%s\\n' \"$$\" \"$!\"; wait";
        ("/bin/sh", vec!["-c", script])
    };
    let session = app.state::<Session>();
    session
        .start(LaunchRequest {
            model: None,
            gateway: None,
            harness: None,
            agent: false,
            program: program.into(),
            args: args.into_iter().map(str::to_owned).collect(),
            directory: directory.to_string_lossy().into_owned(),
            cols: 80,
            rows: 24,
        })
        .map_err(|error| format!("{error:?}"))?;

    let deadline = Instant::now() + TIMEOUT;
    let mut output = Vec::new();
    let pids = loop {
        let snapshot = session
            .snapshot(
                session
                    .current_id()
                    .map_err(|error| format!("{error:?}"))?
                    .ok_or("Missing terminal session")?,
                output.len() as u64,
            )
            .map_err(|error| format!("{error:?}"))?;
        output.extend(snapshot.output);
        if let Some(pids) = String::from_utf8_lossy(&output).lines().find_map(|line| {
            let (_, pair) = line.split_once(MARKER)?;
            let (parent, child) = pair.trim().split_once(',')?;
            Some((parent.parse::<u32>().ok()?, child.parse::<u32>().ok()?))
        }) {
            break pids;
        }
        if Instant::now() >= deadline || output.len() > 32 * 1024 {
            return Err("PTY did not report two process IDs".into());
        }
        std::thread::sleep(INTERVAL);
    };
    std::fs::write(
        directory.join("terminal-exit-pids"),
        format!("{},{}", pids.0, pids.1),
    )
    .map_err(|error| error.to_string())?;
    let deadline = Instant::now() + TIMEOUT;
    while !directory.join("terminal-exit-ack").exists() {
        if Instant::now() >= deadline {
            return Err("Smoke harness did not acknowledge the process IDs".into());
        }
        std::thread::sleep(INTERVAL);
    }
    window.close().map_err(|error| error.to_string())
}
