mod features;
mod infrastructure;
mod platform;
#[cfg(feature = "native-smoke")]
mod terminal_exit_smoke;

pub fn run() {
    use tauri::Manager;
    let app = tauri::Builder::default()
        .manage(features::sessions::Session::default())
        .setup(platform::setup)
        .invoke_handler(tauri::generate_handler![
            platform::health,
            platform::terminal_defaults,
            platform::terminal_start,
            platform::terminal_input,
            platform::terminal_resize,
            platform::terminal_poll,
            platform::terminal_stop
        ])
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
                    handle.exit(if session.stop().is_ok() { 0 } else { 1 });
                });
            }
        }
    });
}
