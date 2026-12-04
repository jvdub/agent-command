mod platform;

pub fn run() {
    tauri::Builder::default()
        .setup(platform::setup)
        .invoke_handler(tauri::generate_handler![platform::health])
        .run(tauri::generate_context!())
        .expect("Agentic Command failed to run");
}
