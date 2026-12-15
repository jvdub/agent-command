use crate::features::editor::{self, Editor, EditorError};
use crate::features::workspace::{DirectoryListing, SelectedWorkspace, Workspace, WorkspaceError};
use tauri::{Manager, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

async fn editor_task<T: Send + 'static>(
    window: WebviewWindow,
    operation: impl FnOnce(&Workspace, &Editor) -> Result<T, EditorError> + Send + 'static,
) -> Result<T, EditorError> {
    if window.label() != "main" {
        return Err(EditorError::Unavailable);
    }
    tauri::async_runtime::spawn_blocking(move || {
        operation(&window.state::<Workspace>(), &window.state::<Editor>())
    })
    .await
    .map_err(|_| EditorError::Unavailable)?
}

#[tauri::command]
#[specta::specta]
pub async fn editor_open(
    window: WebviewWindow,
    id: u32,
    relative: String,
) -> Result<String, EditorError> {
    editor_task(window, move |workspace, _| {
        editor::open_file(workspace, id, &relative)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn editor_save(
    window: WebviewWindow,
    id: u32,
    relative: String,
    expected: String,
    content: String,
) -> Result<(), EditorError> {
    editor_task(window, move |workspace, editor| {
        editor.save_file(workspace, id, &relative, &expected, &content)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn editor_resolve_link(
    window: WebviewWindow,
    id: u32,
    target: String,
) -> Result<String, EditorError> {
    editor_task(window, move |workspace, _| {
        editor::resolve_link(workspace, id, &target)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn workspace_pick(
    window: WebviewWindow,
) -> Result<Option<SelectedWorkspace>, WorkspaceError> {
    if window.label() != "main" {
        return Err(WorkspaceError::Unavailable);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let workspace = window.state::<Workspace>();
        #[cfg(feature = "native-smoke")]
        {
            let profile = window.state::<super::Profile>();
            if profile.streaming_smoke {
                let directory = profile
                    .smoke_directory
                    .as_ref()
                    .ok_or(WorkspaceError::Unavailable)?;
                let root = directory.join("Workspace fixture");
                std::fs::create_dir_all(root.join("src"))
                    .map_err(|_| WorkspaceError::Unavailable)?;
                std::fs::create_dir_all(root.join("node_modules"))
                    .map_err(|_| WorkspaceError::Unavailable)?;
                std::fs::write(root.join("src/hello.txt"), "Hello")
                    .map_err(|_| WorkspaceError::Unavailable)?;
                std::fs::write(root.join("src/check.ts"), "const value: number = 'wrong';")
                    .map_err(|_| WorkspaceError::Unavailable)?;
                return workspace.select(&root).map(Some);
            }
        }
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Open workspace")
            .blocking_pick_folder();
        selected
            .map(|folder| {
                let path = folder
                    .into_path()
                    .map_err(|_| WorkspaceError::InvalidPath)?;
                workspace.select(&path)
            })
            .transpose()
    })
    .await
    .map_err(|_| WorkspaceError::Unavailable)?
}

#[tauri::command]
#[specta::specta]
pub async fn workspace_list(
    window: WebviewWindow,
    id: u32,
    relative: String,
) -> Result<DirectoryListing, WorkspaceError> {
    if window.label() != "main" {
        return Err(WorkspaceError::Unavailable);
    }
    tauri::async_runtime::spawn_blocking(move || window.state::<Workspace>().list(id, &relative))
        .await
        .map_err(|_| WorkspaceError::Unavailable)?
}
