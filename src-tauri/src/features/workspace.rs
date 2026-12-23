use serde::Serialize;
use specta::Type;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

const ENTRY_LIMIT: usize = 1_000;
const SCAN_LIMIT: usize = 2_000;
const EXCLUDED: &[&str] = &[".git", "node_modules", ".next", "dist", "build"];

#[derive(Default)]
pub struct Workspace {
    selected: Mutex<Option<Root>>,
}

struct Root {
    id: u32,
    path: PathBuf,
}

#[derive(Debug, Serialize, Type)]
pub struct SelectedWorkspace {
    pub id: u32,
    pub name: String,
}

#[derive(Debug, Serialize, Type)]
pub struct DirectoryListing {
    pub entries: Vec<WorkspaceEntry>,
    pub truncated: bool,
}

#[derive(Debug, Serialize, Type)]
pub struct WorkspaceEntry {
    pub name: String,
    pub directory: bool,
}

#[derive(Debug, Serialize, Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum WorkspaceError {
    SelectionExpired,
    InvalidPath,
    OutsideWorkspace,
    NotDirectory,
    Unavailable,
}

impl Workspace {
    /// Called with a path selected in the native picker or a saved session's launch directory.
    pub fn select(&self, folder: &Path) -> Result<SelectedWorkspace, WorkspaceError> {
        if !folder.is_absolute() {
            return Err(WorkspaceError::InvalidPath);
        }
        let path = fs::canonicalize(folder).map_err(|_| WorkspaceError::Unavailable)?;
        if !path.is_dir() {
            return Err(WorkspaceError::NotDirectory);
        }
        let name = folder
            .file_name()
            .unwrap_or(folder.as_os_str())
            .to_string_lossy()
            .into_owned();
        let mut selected = self
            .selected
            .lock()
            .map_err(|_| WorkspaceError::Unavailable)?;
        let id = selected.as_ref().map_or(1, |root| root.id.wrapping_add(1));
        *selected = Some(Root { id, path });
        Ok(SelectedWorkspace { id, name })
    }

    /// Resolve a relative path against a specific selection. Never reinterpret an
    /// outstanding request against a newly selected folder.
    pub fn resolve(&self, id: u32, relative: &str) -> Result<PathBuf, WorkspaceError> {
        let root = self
            .selected
            .lock()
            .map_err(|_| WorkspaceError::Unavailable)?
            .as_ref()
            .filter(|root| root.id == id)
            .ok_or(WorkspaceError::SelectionExpired)?
            .path
            .clone();
        let mut candidate = root.clone();
        for component in Path::new(relative).components() {
            let Component::Normal(name) = component else {
                return Err(WorkspaceError::InvalidPath);
            };
            #[cfg(windows)]
            if name.to_string_lossy().contains(':') {
                return Err(WorkspaceError::InvalidPath);
            }
            candidate.push(name);
        }
        let path = fs::canonicalize(candidate).map_err(|_| WorkspaceError::Unavailable)?;
        if !path.starts_with(&root) {
            return Err(WorkspaceError::OutsideWorkspace);
        }
        Ok(path)
    }

    pub fn list(&self, id: u32, relative: &str) -> Result<DirectoryListing, WorkspaceError> {
        let path = self.resolve(id, relative)?;
        if !path.is_dir() {
            return Err(WorkspaceError::NotDirectory);
        }
        let directory = fs::read_dir(path).map_err(|_| WorkspaceError::Unavailable)?;
        let mut entries = Vec::new();
        let mut truncated = false;
        for (index, entry) in directory.enumerate() {
            if index == SCAN_LIMIT {
                truncated = true;
                break;
            }
            let entry = entry.map_err(|_| WorkspaceError::Unavailable)?;
            let kind = entry.file_type().map_err(|_| WorkspaceError::Unavailable)?;
            if !kind.is_file() && !kind.is_dir() {
                continue;
            }
            // A lossy path might open a different file with the same display name.
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if kind.is_dir() && EXCLUDED.contains(&name.as_str()) {
                continue;
            }
            if entries.len() == ENTRY_LIMIT {
                truncated = true;
                break;
            }
            entries.push(WorkspaceEntry {
                name,
                directory: kind.is_dir(),
            });
        }
        entries.sort_unstable_by(|left, right| {
            right
                .directory
                .cmp(&left.directory)
                .then_with(|| left.name.cmp(&right.name))
        });
        Ok(DirectoryListing { entries, truncated })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn lists_one_level_with_directories_first_and_filtered_build_outputs() {
        let root = tempdir().unwrap();
        for name in EXCLUDED.iter().copied().chain(["src", "docs"]) {
            fs::create_dir(root.path().join(name)).unwrap();
        }
        for name in ["z.md", "a.md", "src/λ.ts"] {
            fs::write(root.path().join(name), "").unwrap();
        }
        let workspace = Workspace::default();
        let id = workspace.select(root.path()).unwrap().id;
        let listing = workspace.list(id, "").unwrap();
        assert!(!listing.truncated);
        let names: Vec<_> = listing
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, ["docs", "src", "a.md", "z.md"]);
        assert_eq!(workspace.list(id, "src").unwrap().entries[0].name, "λ.ts");
        assert_eq!(
            workspace.list(id, "a.md").unwrap_err(),
            WorkspaceError::NotDirectory
        );
    }

    #[test]
    fn caps_directory_output_and_reports_truncation() {
        let root = tempdir().unwrap();
        for index in 0..=ENTRY_LIMIT {
            fs::write(root.path().join(index.to_string()), "").unwrap();
        }
        let workspace = Workspace::default();
        let id = workspace.select(root.path()).unwrap().id;
        let listing = workspace.list(id, "").unwrap();
        assert!(listing.truncated);
        assert_eq!(listing.entries.len(), ENTRY_LIMIT);
    }

    #[test]
    fn rejects_parent_absolute_and_expired_requests() {
        let root = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let workspace = Workspace::default();
        assert_eq!(
            workspace.select(Path::new(".")).unwrap_err(),
            WorkspaceError::InvalidPath
        );
        let id = workspace.select(root.path()).unwrap().id;
        for path in ["..", "src/../docs", outside.path().to_str().unwrap()] {
            assert_eq!(
                workspace.list(id, path).unwrap_err(),
                WorkspaceError::InvalidPath
            );
        }
        workspace.select(outside.path()).unwrap();
        assert_eq!(
            workspace.list(id, "").unwrap_err(),
            WorkspaceError::SelectionExpired
        );
    }

    #[test]
    fn rejects_directory_link_escape() {
        let root = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let link = root.path().join("link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), &link).unwrap();
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&link)
            .arg(outside.path())
            .status()
            .unwrap()
            .success());
        let workspace = Workspace::default();
        let id = workspace.select(root.path()).unwrap().id;
        assert_eq!(
            workspace.list(id, "link").unwrap_err(),
            WorkspaceError::OutsideWorkspace
        );
    }
}
