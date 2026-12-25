use super::assert_terminal_window;
use crate::features::{
    gateway,
    sessions::{error, Session, TerminalError},
};
use std::path::PathBuf;
use tauri::{State, WebviewWindow};
use zeroize::Zeroizing;

#[tauri::command]
pub async fn codex_models(
    window: WebviewWindow,
    session: State<'_, Session>,
    directory: PathBuf,
) -> Result<Vec<String>, TerminalError> {
    use crate::features::harnesses::HarnessId;
    assert_terminal_window(&window)?;
    let session = session.inner().clone();
    let program = credential_task(move || {
        let preferences = session.preferences()?;
        HarnessId::Codex
            .resolve(
                preferences
                    .harness_overrides
                    .get(&HarnessId::Codex)
                    .map(PathBuf::as_path),
            )
            .map_err(|e| error("codexModels", e))
    })
    .await?;
    crate::features::codex_catalog::list(&program, &directory)
        .await
        .map_err(|e| error("codexModels", e))
}

async fn credential_task<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, TerminalError> + Send + 'static,
) -> Result<T, TerminalError> {
    tauri::async_runtime::spawn_blocking(operation)
        .await
        .map_err(|_| error("credentialStore", "Credential store unavailable"))?
}

#[tauri::command]
pub async fn gateway_status(
    window: WebviewWindow,
    session: State<'_, Session>,
) -> Result<Option<String>, TerminalError> {
    assert_terminal_window(&window)?;
    let session = session.inner().clone();
    credential_task(move || {
        session
            .gateway()?
            .status()
            .map_err(|e| error("credentialStore", e))
    })
    .await
}

#[tauri::command]
pub async fn gateway_save(
    window: WebviewWindow,
    session: State<'_, Session>,
    endpoint: String,
    key: String,
) -> Result<String, TerminalError> {
    let key = Zeroizing::new(key);
    assert_terminal_window(&window)?;
    let session = session.inner().clone();
    credential_task(move || {
        session
            .gateway()?
            .save(&endpoint, &key)
            .map_err(|e| error("credentialStore", e))
    })
    .await
}

#[tauri::command]
pub async fn gateway_remove(
    window: WebviewWindow,
    session: State<'_, Session>,
) -> Result<(), TerminalError> {
    assert_terminal_window(&window)?;
    let session = session.inner().clone();
    credential_task(move || {
        session
            .gateway()?
            .remove()
            .map_err(|e| error("credentialStore", e))
    })
    .await
}

#[tauri::command]
pub async fn gateway_models(
    window: WebviewWindow,
    session: State<'_, Session>,
    endpoint: String,
) -> Result<Vec<String>, TerminalError> {
    assert_terminal_window(&window)?;
    let session = session.inner().clone();
    let lookup = endpoint.clone();
    let key = credential_task(move || {
        session
            .gateway()?
            .key_for(&lookup)
            .map_err(|e| error("credentialStore", e))
    })
    .await?;
    gateway::models(&endpoint, &key)
        .await
        .map_err(|e| error("gatewayModels", e))
}
