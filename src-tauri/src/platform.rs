use crate::features::harnesses::HarnessId;
use crate::features::sessions::{
    LaunchRequest, ProfilePreferences, ProfileTheme, Session, SessionSummary, Snapshot,
    TerminalError,
};
use crate::infrastructure::diagnostics::Operation;
use serde::Serialize;
use std::{error::Error, fs, io, path::PathBuf};
use tauri::{Manager, WebviewWindowBuilder};

pub mod desktop;
mod desktop_links;
pub mod gateway;
pub mod workspace;

pub struct Profile {
    smoke_directory: Option<PathBuf>,
    #[cfg(feature = "native-smoke")]
    streaming_smoke: bool,
    #[cfg(feature = "native-smoke")]
    profile_smoke: bool,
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
    fs::create_dir_all(&profile_directory)?;
    let disable_protection = cfg!(feature = "native-smoke")
        && smoke_directory.is_some()
        && std::env::var("AGENTIC_COMMAND_DISABLE_HISTORY_PROTECTION")
            .is_ok_and(|value| value == "1");
    app.state::<Session>()
        .open_profile(profile_directory, !disable_protection)?;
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
    let mut builder = WebviewWindowBuilder::from_config(app, window)?
        .menu(desktop::file_menu(app.handle())?)
        .on_menu_event(|window, event| {
            if let Some(main) = window.get_webview_window("main") {
                let _ = desktop::handle_menu(&main, event.id().as_ref());
            }
        })
        .on_navigation(move |url| {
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
        })
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny);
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
    #[cfg(feature = "native-smoke")]
    let profile_smoke = smoke_directory.is_some()
        && std::env::var("AGENTIC_COMMAND_PROFILE_SMOKE").is_ok_and(|phase| {
            matches!(phase.as_str(), "write" | "restore" | "restore-unprotected")
        });
    #[cfg(feature = "native-smoke")]
    if profile_smoke {
        let phase = serde_json::to_string(&std::env::var("AGENTIC_COMMAND_PROFILE_SMOKE")?)?;
        builder = builder.initialization_script(format!(
            "const agenticProfileSmokePhase = {phase};\n{}",
            include_str!("../../scripts/profile-smoke-fixture.js")
        ));
    }
    app.manage(Profile {
        smoke_directory,
        #[cfg(feature = "native-smoke")]
        streaming_smoke,
        #[cfg(feature = "native-smoke")]
        profile_smoke,
    });
    builder.build()?;
    Ok(())
}

#[derive(Serialize, specta::Type)]
pub struct Health {
    ready: bool,
}

#[tauri::command]
pub fn health(
    _window: tauri::WebviewWindow,
    profile: tauri::State<'_, Profile>,
    diagnostic: Option<String>,
) -> Result<Health, &'static str> {
    if let Some(directory) = &profile.smoke_directory {
        if let Some(diagnostic) = diagnostic {
            #[cfg(feature = "native-smoke")]
            if profile.profile_smoke {
                if let Some(action) = diagnostic.strip_prefix("profile-smoke-menu:") {
                    desktop::handle_menu(&_window, action)
                        .map_err(|_| "Could not dispatch menu action")?;
                } else if diagnostic == "profile-smoke-ready" {
                    fs::write(directory.join("profile-smoke-ready"), "ready\n")
                        .map_err(|_| "Could not write the profile smoke result")?;
                    _window
                        .close()
                        .map_err(|_| "Could not close the profile smoke window")?;
                } else if let Some(failure) = diagnostic.strip_prefix("profile-smoke-error: ") {
                    fs::write(directory.join("profile-smoke-error"), failure)
                        .map_err(|_| "Could not write the profile smoke error")?;
                }
            }
            #[cfg(feature = "native-smoke")]
            if profile.streaming_smoke {
                if diagnostic == "editor-check-close" {
                    _window
                        .close()
                        .map_err(|_| "Could not request window close")?;
                }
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
        #[cfg(feature = "native-smoke")]
        if std::env::var_os("AGENTIC_COMMAND_SINGLE_INSTANCE_SMOKE").is_some() {
            _window
                .minimize()
                .map_err(|_| "Could not minimize the smoke window")?;
        }
        fs::write(directory.join("webview-ready"), "ready\n")
            .map_err(|_| "Could not write the smoke result")?;
    }
    Ok(Health { ready: true })
}

#[derive(Serialize, specta::Type)]
pub struct TerminalDefaults {
    program: String,
    directory: PathBuf,
    harnesses: Vec<CliHarness>,
}

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CliHarness {
    name: HarnessId,
    program: Option<PathBuf>,
    override_path: Option<PathBuf>,
}

#[tauri::command]
pub fn profile_get_preferences(
    session: tauri::State<'_, Session>,
) -> Result<ProfilePreferences, TerminalError> {
    session.preferences()
}

#[tauri::command]
pub async fn profile_set_selected(
    session: tauri::State<'_, Session>,
    session_id: Option<u32>,
) -> Result<(), TerminalError> {
    terminal_task(&session, Operation::Select, move |session| {
        session.select_for_profile(session_id)
    })
    .await
}

#[tauri::command]
pub fn profile_set_theme(
    session: tauri::State<'_, Session>,
    theme: ProfileTheme,
) -> Result<(), TerminalError> {
    session.set_theme(theme)
}

#[tauri::command]
pub async fn profile_get_history(
    session: tauri::State<'_, Session>,
    session_id: u32,
) -> Result<Vec<u8>, TerminalError> {
    terminal_task(&session, Operation::Profile, move |session| {
        session.restored_history(session_id)
    })
    .await
}

fn default_shell() -> String {
    if cfg!(windows) {
        "powershell.exe".into()
    } else {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into())
    }
}

#[tauri::command]
pub async fn terminal_defaults(app: tauri::AppHandle) -> Result<TerminalDefaults, String> {
    let directory = app.path().home_dir().map_err(|e| e.to_string())?;
    #[cfg(feature = "native-smoke")]
    let directory = {
        let profile = app.state::<Profile>();
        if profile.streaming_smoke || profile.profile_smoke {
            profile.smoke_directory.clone().unwrap_or(directory)
        } else {
            directory
        }
    };
    let preferences = app
        .state::<Session>()
        .preferences()
        .map_err(|_| "Could not read harness settings")?;
    tauri::async_runtime::spawn_blocking(move || TerminalDefaults {
        program: default_shell(),
        directory,
        harnesses: HarnessId::ALL
            .into_iter()
            .map(|name| {
                let override_path = preferences.harness_overrides.get(&name).cloned();
                CliHarness {
                    name,
                    program: name.resolve(override_path.as_deref()).ok(),
                    override_path,
                }
            })
            .collect(),
    })
    .await
    .map_err(|_| "Could not detect harness launchers".to_string())
}

#[tauri::command]
pub async fn terminal_pick_directory(
    window: tauri::WebviewWindow,
) -> Result<Option<PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt;
    if window.label() != "main" {
        return Err("Directory selection is unavailable".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Choose session folder")
            .blocking_pick_folder()
            .map(|folder| {
                folder
                    .into_path()
                    .map_err(|_| "Invalid directory".to_string())
            })
            .transpose()
    })
    .await
    .map_err(|_| "Could not choose a directory".to_string())?
}

#[tauri::command]
pub async fn terminal_start(
    session: tauri::State<'_, Session>,
    request: LaunchRequest,
    label: Option<String>,
) -> Result<SessionSummary, TerminalError> {
    terminal_task(&session, Operation::Start, move |session| {
        session.create(request, label, None)
    })
    .await
}

#[tauri::command]
pub async fn terminal_open_manual(
    session: tauri::State<'_, Session>,
    owner_id: u32,
    cols: u16,
    rows: u16,
) -> Result<SessionSummary, TerminalError> {
    let request = LaunchRequest {
        model: None,
        gateway: None,
        harness: None,
        agent: false,
        program: default_shell(),
        args: Vec::new(),
        directory: String::new(),
        cols,
        rows,
    };
    terminal_task(&session, Operation::Start, move |session| {
        session.create(request, None, Some(owner_id))
    })
    .await
}

#[tauri::command]
pub async fn terminal_restart(
    session: tauri::State<'_, Session>,
    id: u32,
    cols: u16,
    rows: u16,
) -> Result<SessionSummary, TerminalError> {
    terminal_task(&session, Operation::Restart, move |session| {
        session.restart(id, cols, rows)
    })
    .await
}

#[tauri::command]
pub async fn terminal_close(
    session: tauri::State<'_, Session>,
    id: u32,
) -> Result<(), TerminalError> {
    terminal_task(&session, Operation::Close, move |session| session.close(id)).await
}

#[tauri::command]
pub async fn terminal_input(
    session: tauri::State<'_, Session>,
    session_id: u32,
    input: String,
) -> Result<(), TerminalError> {
    terminal_task(&session, Operation::Input, move |session| {
        session.write(session_id, &input)
    })
    .await
}

#[tauri::command]
pub async fn terminal_resize(
    session: tauri::State<'_, Session>,
    session_id: u32,
    cols: u16,
    rows: u16,
) -> Result<(), TerminalError> {
    terminal_task(&session, Operation::Resize, move |session| {
        session.resize(session_id, cols, rows)
    })
    .await
}

#[tauri::command]
pub async fn terminal_list(
    session: tauri::State<'_, Session>,
) -> Result<Vec<SessionSummary>, TerminalError> {
    terminal_task(&session, Operation::List, Session::list).await
}

#[tauri::command]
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
    let read = terminal_task(&session, Operation::Read, move |session| {
        session.begin_read(session_id)
    })
    .await?;
    let sequence = read.sequence;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
    loop {
        // Register before taking a snapshot so writes racing this invocation wake it.
        let changed = read.changed.notified();
        let frame = terminal_task(&session, Operation::Read, move |session| {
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
pub async fn terminal_cancel_read(
    session: tauri::State<'_, Session>,
    window: tauri::WebviewWindow,
    session_id: u32,
) -> Result<(), TerminalError> {
    assert_terminal_window(&window)?;
    terminal_task(&session, Operation::Read, move |session| {
        session.cancel_read(session_id)
    })
    .await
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
pub async fn terminal_stop(
    session: tauri::State<'_, Session>,
    session_id: u32,
) -> Result<(), TerminalError> {
    terminal_task(&session, Operation::Stop, move |session| {
        session.stop(session_id)
    })
    .await
}

async fn terminal_task<T: Send + 'static>(
    session: &Session,
    operation: Operation,
    task: impl FnOnce(&Session) -> Result<T, TerminalError> + Send + 'static,
) -> Result<T, TerminalError> {
    let worker_session = session.clone();
    tauri::async_runtime::spawn_blocking(move || task(&worker_session))
        .await
        .map_err(|error| crate::features::sessions::error("nativeTaskFailed", error))
        .and_then(|result| result)
        .inspect_err(|failure| session.record_ipc_error(operation, failure))
}

#[cfg(test)]
mod harness_tests {
    use super::*;
    use crate::features::harnesses::find_harness;

    #[test]
    fn discovery_requires_absolute_paths_and_executable_files() {
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("first");
        let second = root.path().join("second");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        let filename = if cfg!(windows) { "codex.cmd" } else { "codex" };
        let candidate = second.join(filename);
        fs::create_dir(first.join(filename)).unwrap();
        fs::write(&candidate, "").unwrap();
        let paths = || [PathBuf::from("."), first.clone(), second.clone()].into_iter();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&candidate, fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(find_harness("codex", paths()), None);
            fs::set_permissions(&candidate, fs::Permissions::from_mode(0o700)).unwrap();
        }
        assert_eq!(find_harness("codex", paths()), Some(candidate));
        assert_eq!(find_harness("claude", paths()), None);
        assert_eq!(find_harness("opencode", paths()), None);
    }

    #[cfg(windows)]
    #[test]
    fn discovery_prefers_standalone_codex_to_desktop_bundle() {
        let root = tempfile::tempdir().unwrap();
        let desktop = root
            .path()
            .join("WindowsApps/OpenAI.Codex_fixture/app/resources");
        let standalone = root.path().join("bin");
        fs::create_dir_all(&desktop).unwrap();
        fs::create_dir_all(&standalone).unwrap();
        fs::write(desktop.join("codex.exe"), "").unwrap();
        fs::write(standalone.join("codex.cmd"), "").unwrap();
        assert_eq!(
            find_harness("codex", [desktop.clone(), standalone.clone()].into_iter()),
            Some(standalone.join("codex.cmd"))
        );
        assert_eq!(
            find_harness("codex", [desktop.clone()].into_iter()),
            Some(desktop.join("codex.exe"))
        );
    }
}
