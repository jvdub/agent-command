use super::workspace::{Workspace, WorkspaceError};
use serde::Serialize;
use specta::Type;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Default)]
pub struct Editor {
    saves: Mutex<()>,
}

#[derive(Debug, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum EditorError {
    Workspace(WorkspaceError),
    NotFile,
    TooLarge,
    NotText,
    Changed,
    Unavailable,
}

impl From<WorkspaceError> for EditorError {
    fn from(error: WorkspaceError) -> Self {
        Self::Workspace(error)
    }
}

fn validate_text(content: &str) -> Result<(), EditorError> {
    if content.len() > MAX_BYTES {
        return Err(EditorError::TooLarge);
    }
    if content.contains('\0') {
        return Err(EditorError::NotText);
    }
    Ok(())
}

fn read_text(path: &Path) -> Result<String, EditorError> {
    let metadata = fs::metadata(path).map_err(|_| EditorError::Unavailable)?;
    if !metadata.is_file() {
        return Err(EditorError::NotFile);
    }
    if metadata.len() > MAX_BYTES as u64 {
        return Err(EditorError::TooLarge);
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    File::open(path)
        .and_then(|file| file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| EditorError::Unavailable)?;
    let content = String::from_utf8(bytes).map_err(|_| EditorError::NotText)?;
    validate_text(&content)?;
    Ok(content)
}

pub fn open_file(workspace: &Workspace, id: u32, relative: &str) -> Result<String, EditorError> {
    read_text(&workspace.resolve(id, relative)?)
}

/// Accept absolute terminal locations only after converting them to a path
/// inside the current grant. The renderer never receives the native root.
pub fn resolve_link(workspace: &Workspace, id: u32, target: &str) -> Result<String, EditorError> {
    let root = workspace.resolve(id, "")?;
    let path = Path::new(target);
    let resolved = if path.is_absolute() {
        // Do not probe network shares or device paths supplied by terminal output.
        #[cfg(windows)]
        if !matches!(path.components().next(), Some(std::path::Component::Prefix(prefix))
            if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
        {
            return Err(WorkspaceError::InvalidPath.into());
        }
        fs::canonicalize(path).map_err(|_| EditorError::Unavailable)?
    } else {
        workspace.resolve(id, target)?
    };
    let relative = resolved
        .strip_prefix(&root)
        .map_err(|_| WorkspaceError::OutsideWorkspace)?
        .to_str()
        .ok_or(WorkspaceError::InvalidPath)?;
    if !workspace.resolve(id, relative)?.is_file() {
        return Err(EditorError::NotFile);
    }
    #[cfg(windows)]
    let relative = relative.replace('\\', "/");
    Ok(relative.to_owned())
}

impl Editor {
    pub fn save_file(
        &self,
        workspace: &Workspace,
        id: u32,
        relative: &str,
        expected: &str,
        content: &str,
    ) -> Result<(), EditorError> {
        validate_text(content)?;
        let _lock = self.saves.lock().map_err(|_| EditorError::Unavailable)?;
        let path: PathBuf = workspace.resolve(id, relative)?;
        let metadata = fs::metadata(&path).map_err(|_| EditorError::Unavailable)?;
        if !metadata.is_file() {
            return Err(EditorError::NotFile);
        }
        if metadata.permissions().readonly() {
            return Err(EditorError::Unavailable);
        }
        // Require write access to the existing file as well as its directory.
        OpenOptions::new()
            .write(true)
            .open(&path)
            .map_err(|_| EditorError::Unavailable)?;
        let mut temp = tempfile::NamedTempFile::new_in(path.parent().ok_or(EditorError::NotFile)?)
            .map_err(|_| EditorError::Unavailable)?;
        temp.write_all(content.as_bytes())
            .and_then(|_| temp.as_file().set_permissions(metadata.permissions()))
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|_| EditorError::Unavailable)?;
        // Recheck the grant and the current on-disk text immediately before replacement.
        if workspace.resolve(id, relative)? != path || read_text(&path)? != expected {
            return Err(EditorError::Changed);
        }
        temp.persist(path).map_err(|_| EditorError::Unavailable)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_save_preserves_external_changes_and_rejects_stale_grants() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("α.txt");
        fs::write(&file, "before").unwrap();
        let workspace = Workspace::default();
        let id = workspace.select(root.path()).unwrap().id;
        let editor = Editor::default();
        let body = "\u{feff}🦀\r\n";
        editor
            .save_file(&workspace, id, "α.txt", "before", body)
            .unwrap();
        assert_eq!(open_file(&workspace, id, "α.txt").unwrap(), body);
        assert_eq!(
            resolve_link(&workspace, id, file.to_str().unwrap()).unwrap(),
            "α.txt"
        );
        fs::write(&file, "external").unwrap();
        assert_eq!(
            editor.save_file(&workspace, id, "α.txt", body, "lost"),
            Err(EditorError::Changed)
        );
        workspace.select(root.path()).unwrap();
        assert_eq!(
            editor.save_file(&workspace, id, "α.txt", "external", "lost"),
            Err(EditorError::Workspace(WorkspaceError::SelectionExpired))
        );
        assert_eq!(fs::read_to_string(file).unwrap(), "external");
    }

    #[test]
    fn rejects_oversize_binary_and_outside_links() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::NamedTempFile::new().unwrap();
        let workspace = Workspace::default();
        let id = workspace.select(root.path()).unwrap().id;
        let file = root.path().join("data");
        fs::write(&file, [0, 42]).unwrap();
        assert_eq!(open_file(&workspace, id, "data"), Err(EditorError::NotText));
        fs::write(&file, [255]).unwrap();
        assert_eq!(open_file(&workspace, id, "data"), Err(EditorError::NotText));
        fs::write(&file, vec![b'x'; MAX_BYTES + 1]).unwrap();
        assert_eq!(
            open_file(&workspace, id, "data"),
            Err(EditorError::TooLarge)
        );
        assert!(resolve_link(&workspace, id, outside.path().to_str().unwrap()).is_err());
        assert!(open_file(&workspace, id, "../data").is_err());
    }

    #[test]
    fn unwritable_save_leaves_original_intact() {
        let root = tempfile::tempdir().unwrap();
        let workspace = Workspace::default();
        let id = workspace.select(root.path()).unwrap().id;
        let file = root.path().join("data");
        fs::write(&file, "original").unwrap();
        let permission = file.metadata().unwrap().permissions();
        let mut restricted = permission.clone();
        restricted.set_readonly(true);
        fs::set_permissions(&file, restricted).unwrap();
        let result = Editor::default().save_file(&workspace, id, "data", "original", "replacement");
        fs::set_permissions(&file, permission).unwrap();
        assert_eq!(result, Err(EditorError::Unavailable));
        assert_eq!(fs::read_to_string(file).unwrap(), "original");
    }
}
