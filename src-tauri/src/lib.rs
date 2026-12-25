mod features;
mod infrastructure;
mod platform;
#[cfg(feature = "native-smoke")]
mod terminal_exit_smoke;

pub fn run() {
    use tauri::Manager;
    let sessions = features::sessions::Session::default();
    sessions
        .watch_background_exits()
        .expect("Could not start terminal reaper");
    let app = platform::desktop::configure(tauri::Builder::default())
        .plugin(tauri_plugin_dialog::init())
        .manage(features::workspace::Workspace::default())
        .manage(features::editor::Editor::default())
        .manage(sessions)
        .setup(platform::setup)
        .invoke_handler(ipc().invoke_handler())
        .build(tauri::generate_context!())
        .expect("Agentic Command failed to run");
    #[cfg(feature = "native-smoke")]
    terminal_exit_smoke::start(app.handle());

    app.run(|handle, event| {
        if let tauri::RunEvent::ExitRequested {
            code: None, api, ..
        } = event
        {
            api.prevent_exit();
            let session = handle
                .state::<features::sessions::Session>()
                .inner()
                .clone();
            if session.begin_shutdown() {
                let handle = handle.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    let stopped = session.stop_for_shutdown();
                    let saved = session.persist_profile();
                    let success = stopped.is_ok() && saved.is_ok();
                    session.finish_diagnostics(success);
                    handle.exit(if success { 0 } else { 1 });
                });
            }
        }
    });
}

fn ipc() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::new()
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
        .commands(tauri_specta::collect_commands![
            platform::health,
            platform::workspace::workspace_pick,
            platform::workspace::workspace_for_session,
            platform::workspace::workspace_list,
            platform::workspace::git_changes,
            platform::workspace::git_target,
            platform::workspace::git_send,
            platform::workspace::editor_open,
            platform::workspace::editor_save,
            platform::workspace::editor_resolve_link,
            platform::desktop::desktop_read_clipboard,
            platform::desktop::desktop_write_clipboard,
            platform::desktop::desktop_open_url,
            platform::desktop::desktop_pick_launcher,
            platform::desktop::desktop_set_harness_override,
            platform::gateway::gateway_status,
            platform::gateway::gateway_save,
            platform::gateway::gateway_remove,
            platform::gateway::gateway_models,
            platform::gateway::codex_models,
            platform::profile_get_preferences,
            platform::profile_set_selected,
            platform::profile_set_theme,
            platform::profile_get_history,
            platform::terminal_defaults,
            platform::terminal_pick_directory,
            platform::terminal_start,
            platform::terminal_open_manual,
            platform::terminal_restart,
            platform::terminal_close,
            platform::terminal_input,
            platform::terminal_resize,
            platform::terminal_list,
            platform::terminal_read,
            platform::terminal_cancel_read,
            platform::terminal_stop
        ])
}

#[test]
#[ignore = "run explicitly to update generated IPC bindings"]
fn export_ipc_bindings() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../src/tauri-renderer/generated/bindings.ts");
    ipc()
        .export(specta_typescript::Typescript::default(), path)
        .expect("generate TypeScript IPC bindings");
}
