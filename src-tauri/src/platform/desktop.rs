use super::{assert_terminal_window, desktop_links};
use crate::features::harnesses::HarnessId;
use crate::features::sessions::{error, Session, TerminalError};
use std::path::PathBuf;
use tauri::menu::{Menu, MenuBuilder, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

pub fn file_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let file = SubmenuBuilder::new(app, "&File")
        .text("app-settings", "Settings…")
        .text("app-preferences", "Preferences…")
        .separator()
        .text("app-close", "Close")
        .build()?;
    MenuBuilder::new(app).item(&file).build()
}

pub fn handle_menu(window: &WebviewWindow, id: &str) -> tauri::Result<()> {
    match id {
        "app-settings" | "app-preferences" => {
            window.emit_to(window.label(), "desktop-menu-action", id)
        }
        "app-close" => window.close(),
        _ => Ok(()),
    }
}

#[tauri::command]
pub async fn desktop_pick_launcher(
    window: WebviewWindow,
) -> Result<Option<PathBuf>, TerminalError> {
    assert_terminal_window(&window)?;
    desktop_task(move || {
        window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Choose a harness launcher")
            .blocking_pick_file()
            .map(|file| file.into_path().map_err(|e| error("invalidLauncher", e)))
            .transpose()
    })
    .await
}

#[tauri::command]
pub async fn desktop_set_harness_override(
    window: WebviewWindow,
    session: State<'_, Session>,
    harness: HarnessId,
    path: Option<PathBuf>,
) -> Result<(), TerminalError> {
    assert_terminal_window(&window)?;
    let session = session.inner().clone();
    desktop_task(move || session.set_harness_override(harness, path)).await
}

pub fn configure(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    let smoke_profile = std::env::var_os("AGENTIC_COMMAND_SMOKE_PROFILE").is_some();
    let verify_instance = cfg!(feature = "native-smoke")
        && std::env::var_os("AGENTIC_COMMAND_SINGLE_INSTANCE_SMOKE").is_some();
    let builder = if !smoke_profile || verify_instance {
        builder.plugin(tauri_plugin_single_instance::init(move |app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let result = window
                    .show()
                    .and_then(|_| window.unminimize())
                    .and_then(|_| window.set_focus());
                #[cfg(feature = "native-smoke")]
                if verify_instance && result.is_ok() {
                    if let Some(profile) = app.try_state::<super::Profile>() {
                        if let Some(directory) = &profile.smoke_directory {
                            let _ = std::fs::write(directory.join("window-activated"), "ready\n");
                        }
                    }
                }
                let _ = result;
            }
        }))
    } else {
        builder
    };
    builder
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
}

#[tauri::command]
pub async fn desktop_read_clipboard(
    window: WebviewWindow,
    app: AppHandle,
) -> Result<String, TerminalError> {
    assert_terminal_window(&window)?;
    desktop_task(move || {
        app.clipboard()
            .read_text()
            .map_err(|e| error("clipboardRead", e))
    })
    .await
}

#[tauri::command]
pub async fn desktop_write_clipboard(
    window: WebviewWindow,
    app: AppHandle,
    text: String,
) -> Result<(), TerminalError> {
    assert_terminal_window(&window)?;
    desktop_task(move || {
        app.clipboard()
            .write_text(text)
            .map_err(|e| error("clipboardWrite", e))
    })
    .await
}

#[tauri::command]
pub async fn desktop_open_url(
    window: WebviewWindow,
    app: AppHandle,
    _profile: State<'_, super::Profile>,
    url: String,
) -> Result<(), TerminalError> {
    assert_terminal_window(&window)?;
    let url = desktop_links::external_url(&url).map_err(|e| error("externalUrl", e))?;
    #[cfg(feature = "native-smoke")]
    if _profile.streaming_smoke {
        if let Some(directory) = &_profile.smoke_directory {
            let capture = directory.join("terminal-opened-url");
            return desktop_task(move || {
                use std::io::Write;
                let mut file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(capture)
                    .map_err(|e| error("openUrl", e))?;
                writeln!(file, "{url}").map_err(|e| error("openUrl", e))
            })
            .await;
        }
    }
    desktop_task(move || {
        app.opener()
            .open_url(url.to_string(), None::<&str>)
            .map_err(|e| error("openUrl", e))
    })
    .await
}

async fn desktop_task<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, TerminalError> + Send + 'static,
) -> Result<T, TerminalError> {
    tauri::async_runtime::spawn_blocking(operation)
        .await
        .map_err(|e| error("desktopTask", e))?
}
