use super::workspace::{Workspace, WorkspaceError};
use serde::Serialize;
use specta::Type;
use std::io::Read;
use std::path::{Component, Path};
use std::process::{Command, Stdio};

const MAX_STATUS_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFile {
    pub status: String,
    pub file_path: String,
}

#[derive(Debug, Serialize, Type)]
pub struct WorkspaceChanges {
    pub supported: bool,
    pub files: Vec<ChangedFile>,
}

/// Run on the native blocking pool. Only the workspace picker grants a root.
pub fn list_changes(workspace: &Workspace, id: u32) -> Result<WorkspaceChanges, WorkspaceError> {
    let root = workspace.resolve(id, "")?;
    let files = changes_in(&root);
    // Discard results if the user selected another workspace during the scan.
    workspace.resolve(id, "")?;
    Ok(WorkspaceChanges {
        supported: files.is_some(),
        files: files.unwrap_or_default(),
    })
}

pub fn target(
    workspace: &Workspace,
    id: u32,
    sessions: &super::sessions::Session,
    process: u32,
) -> Result<Option<String>, WorkspaceError> {
    let root = workspace.resolve(id, "")?;
    Ok(sessions
        .agent_directory(process)
        .filter(|directory| std::fs::canonicalize(directory).is_ok_and(|path| path == root)))
}

fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(["--no-pager", "-c", "core.fsmonitor=false"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    let mut output = Vec::new();
    let read = child
        .stdout
        .take()?
        .take(MAX_STATUS_BYTES + 1)
        .read_to_end(&mut output);
    if read.is_err() || output.len() as u64 > MAX_STATUS_BYTES {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    child.wait().ok()?.success().then_some(output)
}

/// Review the recognized documentation in the explicitly granted repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShapeDocumentation {
    pub preview: Vec<u8>,
    files: Vec<(String, Option<Vec<u8>>)>,
}
impl ShapeDocumentation {
    #[cfg(test)]
    pub fn fixture(preview: &[u8]) -> Self {
        Self {
            preview: preview.to_vec(),
            files: Vec::new(),
        }
    }

    /// Apply the reviewed bytes to a newly created and verified worktree.
    pub fn paths(&self) -> impl Iterator<Item = String> + '_ {
        self.files.iter().map(|(path, _)| path.clone())
    }

    pub fn base_revision(&self) -> Option<&str> {
        std::str::from_utf8(self.preview.split(|&byte| byte == b'\n').next()?).ok()
    }

    pub fn materialize(&self, worktree: &Path) -> Option<()> {
        for (relative, bytes) in &self.files {
            let target = worktree.join(relative);
            let mut parent = worktree.to_owned();
            let segments = Path::new(relative).components();
            for part in segments.take(Path::new(relative).components().count().saturating_sub(1)) {
                let Component::Normal(name) = part else {
                    return None;
                };
                parent.push(name);
                match parent.symlink_metadata() {
                    Ok(info)
                        if info.is_dir() && parent.canonicalize().ok()?.starts_with(worktree) =>
                    {
                        ()
                    }
                    Ok(_) => return None,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::NotFound && bytes.is_some() =>
                    {
                        std::fs::create_dir(&parent).ok()?
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                    Err(_) => return None,
                }
            }
            match target.symlink_metadata() {
                Ok(info) if info.is_file() && target.canonicalize().ok()?.starts_with(worktree) => {
                    ()
                }
                Ok(_) => return None,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(_) => return None,
            }
            if let Some(bytes) = bytes {
                let mut temporary = tempfile::NamedTempFile::new_in(target.parent()?).ok()?;
                std::io::Write::write_all(temporary.as_file_mut(), bytes).ok()?;
                temporary.persist(target).ok()?;
            } else if let Err(error) = std::fs::remove_file(target) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    return None;
                }
            }
        }
        Some(())
    }
}

pub(crate) fn shape_documentation(root: &Path) -> Option<ShapeDocumentation> {
    let canonical = root.canonicalize().ok()?;
    let root = canonical.as_path();
    if git(root, &["rev-parse", "--show-prefix"])? != b"\n" {
        return None;
    }
    let mut evidence = git(root, &["rev-parse", "HEAD"])?;
    let tracked = git(root, &["ls-tree", "-r", "--name-only", "-z", "HEAD"])?;
    let current = git(
        root,
        &[
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ],
    )?;
    let paths: std::collections::BTreeSet<_> = tracked
        .split(|&byte| byte == 0)
        .chain(current.split(|&byte| byte == 0))
        .filter_map(|path| std::str::from_utf8(path).ok())
        .filter(|path| is_shape_document(path))
        .collect();
    if paths.len() > 128 {
        return None;
    }
    let mut files = Vec::new();
    for path in paths {
        let relative = Path::new(path);
        if !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        {
            return None;
        }
        let target = root.join(relative);
        evidence.extend(format!("\n--- {path:?} ---\n").as_bytes());
        let bytes = match target.symlink_metadata() {
            Ok(metadata)
                if metadata.is_file()
                    && root
                        .join(relative)
                        .canonicalize()
                        .ok()
                        .is_some_and(|file| file.starts_with(root)) =>
            {
                let mut file = std::fs::File::open(target).ok()?.take(MAX_STATUS_BYTES + 1);
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes).ok()?;
                evidence.extend_from_slice(&bytes);
                Some(bytes)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                evidence.extend_from_slice(b"(deleted)\n");
                None
            }
            _ => return None,
        };
        files.push((path.to_owned(), bytes));
        if evidence.len() as u64 > MAX_STATUS_BYTES {
            return None;
        }
        let literal = format!(":(literal){path}");
        for args in [
            vec![
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--cached",
                "--",
                &literal,
            ],
            vec!["diff", "--no-ext-diff", "--no-textconv", "--", &literal],
        ] {
            evidence.extend(git(root, &args)?);
            if evidence.len() as u64 > MAX_STATUS_BYTES {
                return None;
            }
        }
    }
    Some(ShapeDocumentation {
        preview: evidence,
        files,
    })
}

fn is_shape_document(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or_default();
    if ![".md", ".mdx", ".txt"]
        .iter()
        .any(|extension| name.ends_with(extension))
    {
        return false;
    }
    if [
        "context.md",
        "domain.md",
        "domain-model.md",
        "glossary.md",
        "ubiquitous-language.md",
    ]
    .contains(&name)
    {
        return true;
    }
    let path = lower.strip_prefix("docs/").unwrap_or(&lower);
    [
        "adr/",
        "adrs/",
        "decisions/",
        "decision-records/",
        "architecture/decisions/",
        "architecture/decision-records/",
        "domain/",
        "glossary/",
        "ubiquitous-language/",
        "domain.",
        "glossary.",
        "ubiquitous-language.",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
}
fn changes_in(root: &Path) -> Option<Vec<ChangedFile>> {
    // Porcelain v1 always emits repository-relative paths, even for a subfolder.
    let prefix = git(root, &["rev-parse", "--show-prefix"])?;
    let prefix = prefix.strip_suffix(b"\n")?;
    let status = git(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--",
            ".",
        ],
    )?;
    parse_status(prefix, &status)
}

fn parse_status(prefix: &[u8], status: &[u8]) -> Option<Vec<ChangedFile>> {
    let mut files = Vec::new();
    let mut entries = status.split_inclusive(|byte| *byte == 0);
    while let Some(entry) = entries.next() {
        let entry = entry.strip_suffix(&[0])?;
        let code = entry.get(..2)?;
        if entry.get(2) != Some(&b' ') || !code.is_ascii() {
            return None;
        }
        // With -z the new path comes first, followed by the old path.
        if code.contains(&b'R') || code.contains(&b'C') {
            entries.next()?.strip_suffix(&[0])?;
        }
        let relative = std::str::from_utf8(entry[3..].strip_prefix(prefix)?).ok()?;
        if relative.is_empty()
            || Path::new(relative)
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            return None;
        }
        files.push(ChangedFile {
            status: std::str::from_utf8(code).ok()?.to_owned(),
            file_path: relative.to_owned(),
        });
    }
    Some(files)
}

#[cfg(feature = "native-smoke")]
pub fn init_fixture(root: &Path) -> Result<(), WorkspaceError> {
    git(root, &["init", "-q"]).ok_or(WorkspaceError::Unavailable)?;
    git(root, &["add", "src/hello.txt"]).ok_or(WorkspaceError::Unavailable)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn keeps_verbatim_names_and_consumes_old_rename_paths() {
        let entries = parse_status(b"", b"R  new\0old\0?? a -> b\nline\0").unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].file_path, "new");
        assert_eq!(entries[1].file_path, "a -> b\nline");
        assert!(parse_status(b"", b"R  new\0").is_none());
        assert!(parse_status(b"", b"?? ../outside\0").is_none());
        assert!(parse_status(b"", b"?? incomplete").is_none());
        assert!(parse_status(b"", b"?? invalid\xff\0").is_none());
    }

    #[test]
    fn reports_index_worktree_and_untracked_changes_inside_the_grant() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let run = |args: &[&str]| {
            git(root, args).expect("fixture Git command failed");
        };
        run(&["init", "-q"]);
        let folder = root.join("work space");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("note.txt"), "original").unwrap();
        fs::write(folder.join("old.txt"), "rename").unwrap();
        run(&["add", "."]);
        run(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "base",
        ]);
        let workspace = Workspace::default();
        let id = workspace.select(&folder).unwrap().id;
        let clean = list_changes(&workspace, id).unwrap();
        assert!(clean.supported && clean.files.is_empty());
        fs::write(folder.join("note.txt"), "staged").unwrap();
        run(&["add", "."]);
        fs::write(folder.join("note.txt"), "unstaged").unwrap();
        run(&["mv", "work space/old.txt", "work space/new name.txt"]);
        fs::write(folder.join("λ.txt"), "new").unwrap();
        fs::write(root.join("unrelated.txt"), "preserve").unwrap();
        let changes = list_changes(&workspace, id).unwrap();
        assert!(changes.supported);
        assert_eq!(changes.files.len(), 3);
        for (path, code) in [("note.txt", "MM"), ("new name.txt", "R "), ("λ.txt", "??")] {
            assert!(changes
                .files
                .iter()
                .any(|entry| entry.file_path == path && entry.status == code));
        }
        assert_eq!(
            fs::read_to_string(root.join("unrelated.txt")).unwrap(),
            "preserve"
        );
        workspace.select(root).unwrap();
        assert_eq!(
            list_changes(&workspace, id).unwrap_err(),
            WorkspaceError::SelectionExpired
        );
    }

    #[test]
    fn non_repository_is_unavailable() {
        let directory = tempfile::tempdir().unwrap();
        let workspace = Workspace::default();
        let id = workspace.select(directory.path()).unwrap().id;
        let changes = list_changes(&workspace, id).unwrap();
        assert!(!changes.supported && changes.files.is_empty());
    }
}
