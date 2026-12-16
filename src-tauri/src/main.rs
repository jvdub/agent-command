#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "linux")]
    if let Some(code) = agentic_command::managed_worker_helper() {
        std::process::exit(code);
    }
    agentic_command::run();
}
