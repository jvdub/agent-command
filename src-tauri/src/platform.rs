use crate::features::sessions::{LaunchRequest, Session, SessionSummary, Snapshot, TerminalError};
use serde::Serialize;
use std::{error::Error, fs, io, path::PathBuf};
use tauri::{Manager, WebviewWindowBuilder};

pub struct Profile {
    smoke_directory: Option<PathBuf>,
    #[cfg(feature = "native-smoke")]
    streaming_smoke: bool,
}

pub fn setup(app: &mut tauri::App) -> Result<(), Box<dyn Error>> {
    let smoke_directory = std::env::var_os("AGENTIC_COMMAND_SMOKE_PROFILE").map(PathBuf::from);
    let profile_directory = match &smoke_directory {
        Some(path) if path.is_absolute() => path.clone(),
        Some(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Smoke profile must be absolute",
            )
            .into());
        }
        None => app.path().app_data_dir()?,
    };
    fs::create_dir_all(profile_directory)?;
    let window = app
        .config()
        .app
        .windows
        .first()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Main window is missing"))?;
    let dev_url = app
        .config()
        .build
        .dev_url
        .clone()
        .filter(|_| tauri::is_dev());
    let trace_webview = smoke_directory.is_some();
    let mut builder = WebviewWindowBuilder::from_config(app, window)?.on_navigation(move |url| {
        let allowed = if let Some(dev_url) = &dev_url {
            url.origin() == dev_url.origin()
        } else {
            matches!(
                (url.scheme(), url.host_str(), url.port()),
                ("tauri", Some("localhost"), None) | ("http", Some("tauri.localhost"), None)
            )
        };
        if trace_webview {
            eprintln!("[host smoke] navigation allowed={allowed} {url}");
        }
        allowed
    });
    #[cfg(feature = "native-smoke")]
    let streaming_smoke = smoke_directory.is_some()
        && std::env::var("AGENTIC_COMMAND_TERMINAL_STREAM_SMOKE").is_ok_and(|value| value == "1");
    if let Some(directory) = &smoke_directory {
        builder = builder
            .data_directory(directory.join("webview"))
            .on_page_load(|_, payload| {
                eprintln!("[host smoke] page {:?} {}", payload.event(), payload.url());
            })
            .on_web_resource_request(|request, response| {
                eprintln!("[host smoke] {} {}", response.status(), request.uri().path());
            })
            .initialization_script(r#"
                (() => {
                    const report = (message) =>
                        window.__TAURI_INTERNALS__?.invoke("health", { diagnostic: String(message).slice(0, 500) }).catch(() => {});
                    window.addEventListener("error", (event) => report(event.message || event.target?.src || event.target?.href || "resource error"), true);
                    window.addEventListener("unhandledrejection", (event) => report(event.reason));
                    window.addEventListener("securitypolicyviolation", (event) => report(event.violatedDirective + " blocked " + event.blockedURI));
                    window.addEventListener("DOMContentLoaded", () => report("DOMContentLoaded"));
                })();
            "#);
    }
    #[cfg(feature = "native-smoke")]
    if streaming_smoke {
        builder =
            builder.initialization_script(include_str!("../../scripts/terminal-stream-fixture.js"));
    }
    app.manage(Profile {
        smoke_directory,
        #[cfg(feature = "native-smoke")]
        streaming_smoke,
    });
    builder.build()?;
    Ok(())
}

#[derive(Serialize, specta::Type)]
pub struct Health {
    ready: bool,
}

#[tauri::command]
#[specta::specta]
pub fn health(
    profile: tauri::State<'_, Profile>,
    diagnostic: Option<String>,
) -> Result<Health, &'static str> {
    if let Some(directory) = &profile.smoke_directory {
        if let Some(diagnostic) = diagnostic {
            #[cfg(feature = "native-smoke")]
            if profile.streaming_smoke {
                if diagnostic == "terminal-stream-ready" {
                    fs::write(directory.join("terminal-stream-ready"), "ready\n")
                        .map_err(|_| "Could not write the terminal stream smoke result")?;
                } else if let Some(failure) = diagnostic.strip_prefix("terminal-stream-error: ") {
                    fs::write(directory.join("terminal-stream-error"), failure)
                        .map_err(|_| "Could not write the terminal stream smoke error")?;
                }
            }
            eprintln!("[host smoke] WebView diagnostic {diagnostic:?}");
            return Ok(Health { ready: false });
        }
        eprintln!("[host smoke] health invoked");
        fs::write(directory.join("webview-ready"), "ready\n")
            .map_err(|_| "Could not write the smoke result")?;
    }
    Ok(Health { ready: true })
}

#[derive(Serialize, specta::Type)]
pub struct TerminalDefaults {
    program: String,
    directory: PathBuf,
}

#[tauri::command]
#[specta::specta]
pub fn terminal_defaults(app: tauri::AppHandle) -> Result<TerminalDefaults, String> {
    let program = if cfg!(windows) {
        "powershell.exe".into()
    } else {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into())
    };
    let directory = app.path().home_dir().map_err(|e| e.to_string())?;
    Ok(TerminalDefaults { program, directory })
}

#[tauri::command]
#[specta::specta]
pub async fn terminal_start(
    session: tauri::State<'_, Session>,
    request: LaunchRequest,
    label: Option<String>,
) -> Result<SessionSummary, TerminalError> {
    terminal_task(&session, move |session| {
        session.create(request, label, None)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn terminal_open_manual(
    session: tauri::State<'_, Session>,
    app: tauri::AppHandle,
    owner_id: u32,
    cols: u16,
    rows: u16,
) -> Result<SessionSummary, TerminalError> {
    let defaults =
        terminal_defaults(app).map_err(|e| crate::features::sessions::error("defaultShell", e))?;
    let request = LaunchRequest {
        program: defaults.program,
        args: Vec::new(),
        directory: String::new(),
        cols,
        rows,
    };
    terminal_task(&session, move |session| {
        session.create(request, None, Some(owner_id))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn terminal_restart(
    session: tauri::State<'_, Session>,
    id: u32,
    cols: u16,
    rows: u16,
) -> Result<SessionSummary, TerminalError> {
    terminal_task(&session, move |session| session.restart(id, cols, rows)).await
}

#[tauri::command]
#[specta::specta]
pub async fn terminal_close(
    session: tauri::State<'_, Session>,
    id: u32,
) -> Result<(), TerminalError> {
    terminal_task(&session, move |session| session.close(id)).await
}

#[tauri::command]
#[specta::specta]
pub async fn terminal_input(
    session: tauri::State<'_, Session>,
    session_id: u32,
    input: String,
) -> Result<(), TerminalError> {
    terminal_task(&session, move |session| session.write(session_id, &input)).await
}

#[tauri::command]
#[specta::specta]
pub async fn terminal_resize(
    session: tauri::State<'_, Session>,
    session_id: u32,
    cols: u16,
    rows: u16,
) -> Result<(), TerminalError> {
    terminal_task(&session, move |session| {
        session.resize(session_id, cols, rows)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn terminal_list(
    session: tauri::State<'_, Session>,
) -> Result<Vec<SessionSummary>, TerminalError> {
    terminal_task(&session, Session::list).await
}

#[tauri::command]
#[specta::specta]
pub async fn terminal_read(
    session: tauri::State<'_, Session>,
    window: tauri::WebviewWindow,
    session_id: u32,
    cursor: String,
    output: tauri::ipc::Channel<Snapshot>,
) -> Result<(), TerminalError> {
    use crate::features::sessions::error;
    assert_terminal_window(&window)?;
    let cursor = cursor.parse().map_err(|e| error("invalidCursor", e))?;
    let read = terminal_task(&session, move |session| session.begin_read(session_id)).await?;
    let sequence = read.sequence;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
    loop {
        // Register before taking a snapshot so writes racing this invocation wake it.
        let changed = read.changed.notified();
        let frame = terminal_task(&session, move |session| {
            let frame = session.snapshot(session_id, cursor)?;
            if !session.is_current_read(session_id, sequence) {
                return Err(error("streamReplaced", "A newer terminal reader took over"));
            }
            Ok(frame)
        })
        .await?;
        if tokio::time::Instant::now() >= deadline
            || !frame.output.is_empty()
            || frame.resync
            || frame.exit_code.is_some()
            || frame.stopped
        {
            return output.send(frame).map_err(|e| error("streamClosed", e));
        }
        let _ = tokio::time::timeout_at(deadline, changed).await;
    }
}

#[tauri::command]
#[specta::specta]
pub async fn terminal_cancel_read(
    session: tauri::State<'_, Session>,
    window: tauri::WebviewWindow,
    session_id: u32,
) -> Result<(), TerminalError> {
    assert_terminal_window(&window)?;
    terminal_task(&session, move |session| session.cancel_read(session_id)).await
}

fn assert_terminal_window(window: &tauri::WebviewWindow) -> Result<(), TerminalError> {
    if window.label() == "main" {
        return Ok(());
    }
    Err(crate::features::sessions::error(
        "invalidWindow",
        "Terminal output belongs to the main window",
    ))
}

#[tauri::command]
#[specta::specta]
pub async fn terminal_stop(
    session: tauri::State<'_, Session>,
    session_id: u32,
) -> Result<(), TerminalError> {
    terminal_task(&session, move |session| session.stop(session_id)).await
}

async fn terminal_task<T: Send + 'static>(
    session: &Session,
    task: impl FnOnce(&Session) -> Result<T, TerminalError> + Send + 'static,
) -> Result<T, TerminalError> {
    let session = session.clone();
    tauri::async_runtime::spawn_blocking(move || task(&session))
        .await
        .map_err(|error| crate::features::sessions::error("nativeTaskFailed", error))?
}
