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
    app.manage(Profile { smoke_directory });
    builder.build()?;
    Ok(())
}

#[derive(Serialize)]
pub struct Health {
    ready: bool,
}

#[tauri::command]
pub fn health(
    profile: tauri::State<'_, Profile>,
    diagnostic: Option<String>,
) -> Result<Health, &'static str> {
    if let Some(directory) = &profile.smoke_directory {
        if let Some(diagnostic) = diagnostic {
            eprintln!("[host smoke] WebView diagnostic {diagnostic:?}");
            return Ok(Health { ready: false });
        }
        eprintln!("[host smoke] health invoked");
        fs::write(directory.join("webview-ready"), "ready\n")
            .map_err(|_| "Could not write the smoke result")?;
    }
    Ok(Health { ready: true })
}
