use serde::Serialize;
use std::{error::Error, fs, io, path::PathBuf};
use tauri::{Manager, WebviewWindowBuilder};

pub struct Profile {
    smoke_directory: Option<PathBuf>,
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
        .filter(|_| cfg!(debug_assertions));
    let mut builder = WebviewWindowBuilder::from_config(app, window)?.on_navigation(move |url| {
        if let Some(dev_url) = &dev_url {
            return url.origin() == dev_url.origin();
        }
        matches!(
            (url.scheme(), url.host_str(), url.port()),
            ("tauri", Some("localhost"), None) | ("http", Some("tauri.localhost"), None)
        )
    });
    if let Some(directory) = &smoke_directory {
        builder = builder.data_directory(directory.join("webview"));
    }
    app.manage(Profile { smoke_directory });
    builder.build()?;
    Ok(())
}

#[derive(Serialize)]
pub struct Health {
    ready: bool,
}

#[tauri::command]
pub fn health(profile: tauri::State<'_, Profile>) -> Result<Health, &'static str> {
    if let Some(directory) = &profile.smoke_directory {
        fs::write(directory.join("webview-ready"), "ready\n")
            .map_err(|_| "Could not write the smoke result")?;
    }
    Ok(Health { ready: true })
}
