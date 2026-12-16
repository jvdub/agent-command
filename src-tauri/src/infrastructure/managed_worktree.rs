use serde::{Deserialize, Serialize};
use std::{
    ffi::{OsStr, OsString},
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorktreeError {
    InvalidRepository,
    InvalidRevision,
    Unowned,
    Git,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Worktree {
    repository: PathBuf,
    path: PathBuf,
    base_revision: String,
}

impl Worktree {
    pub fn create(granted_repo: &Path, owned_root: &Path) -> Result<Self, WorktreeError> {
        let repository = repository_root(granted_repo)?;
        let head = git(&repository, ["rev-parse", "--verify", "HEAD^{commit}"])?;
        let revision = String::from_utf8(head).map_err(|_| WorktreeError::InvalidRevision)?;
        Self::create_at(&repository, owned_root, revision.trim())
    }

    pub fn create_at(
        granted_repo: &Path,
        owned_root: &Path,
        base_revision: &str,
    ) -> Result<Self, WorktreeError> {
        let repository = repository_root(granted_repo)?;
        if !matches!(base_revision.len(), 40 | 64)
            || !base_revision.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(WorktreeError::InvalidRevision);
        }
        git(
            &repository,
            ["cat-file", "-e", &format!("{base_revision}^{{commit}}")],
        )
        .map_err(|_| WorktreeError::InvalidRevision)?;
        let mut overrides = filter_overrides(&repository)?;
        fs::create_dir_all(owned_root).map_err(|_| WorktreeError::Unowned)?;
        let owned_root = owned_root
            .canonicalize()
            .map_err(|_| WorktreeError::Unowned)?;
        if owned_root.starts_with(&repository) || repository.starts_with(&owned_root) {
            return Err(WorktreeError::Unowned);
        }
        let mut nonce = [0u8; 16];
        getrandom::fill(&mut nonce).map_err(|_| WorktreeError::Unowned)?;
        let name = format!("run-{:032x}", u128::from_le_bytes(nonce));
        let path = owned_root.join(name);
        if path.symlink_metadata().is_ok() {
            return Err(WorktreeError::Unowned);
        }
        overrides.extend([
            "worktree".into(),
            "add".into(),
            "--detach".into(),
            "--".into(),
            git_path(&path),
            base_revision.into(),
        ]);
        git(&repository, overrides)?;
        let result = Self {
            repository,
            path,
            base_revision: base_revision.into(),
        };
        result.verify(granted_repo, &owned_root)?;
        Ok(result)
    }

    pub fn restore(
        granted_repo: &Path,
        owned_root: &Path,
        path: &Path,
        base_revision: &str,
    ) -> Result<Self, WorktreeError> {
        let tree = Self {
            repository: repository_root(granted_repo)?,
            path: path.to_owned(),
            base_revision: base_revision.into(),
        };
        tree.verify(granted_repo, owned_root)?;
        if !matches!(base_revision.len(), 40 | 64)
            || !base_revision.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(WorktreeError::InvalidRevision);
        }
        git(
            &tree.repository,
            ["cat-file", "-e", &format!("{base_revision}^{{commit}}")],
        )
        .map_err(|_| WorktreeError::InvalidRevision)?;
        Ok(tree)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn base_revision(&self) -> &str {
        &self.base_revision
    }

    pub fn verify(&self, granted_repo: &Path, owned_root: &Path) -> Result<(), WorktreeError> {
        let repository = repository_root(granted_repo)?;
        let owned_root = owned_root
            .canonicalize()
            .map_err(|_| WorktreeError::Unowned)?;
        let name = self
            .path
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or_default();
        if self.repository != repository
            || self.path.parent() != Some(owned_root.as_path())
            || !name.strip_prefix("run-").is_some_and(|suffix| {
                suffix.len() == 32 && suffix.bytes().all(|b| b.is_ascii_hexdigit())
            })
            || self.path.canonicalize().ok().as_ref() != Some(&self.path)
        {
            return Err(WorktreeError::Unowned);
        }
        let rows = git(&repository, ["worktree", "list", "--porcelain", "-z"])?;
        let registered = rows
            .split(|&b| b == 0)
            .filter_map(|row| row.strip_prefix(b"worktree "))
            .filter_map(|entry| std::str::from_utf8(entry).ok())
            .any(|entry| Path::new(entry).canonicalize().ok().as_ref() == Some(&self.path));
        if !registered {
            return Err(WorktreeError::Unowned);
        }
        Ok(())
    }

    pub fn commit_documentation(
        &self,
        granted_repo: &Path,
        owned_root: &Path,
        paths: impl Iterator<Item = String>,
    ) -> Result<(), WorktreeError> {
        self.verify(granted_repo, owned_root)?;
        let paths: Vec<_> = paths.map(|path| format!(":(literal){path}")).collect();
        if paths.is_empty() {
            return Ok(());
        }
        let mut args = filter_overrides(&self.path)?;
        args.extend(["add".into(), "-A".into(), "--".into()]);
        args.extend(paths.into_iter().map(OsString::from));
        git(&self.path, args)?;
        let (status, _) = git_output(&self.path, ["diff", "--cached", "--quiet", "--no-ext-diff"])?;
        match status {
            Some(0) => Ok(()),
            Some(1) => {
                git(
                    &self.path,
                    [
                        "-c",
                        "user.name=Agentic Command",
                        "-c",
                        "user.email=agentic-command@localhost",
                        "commit",
                        "--no-gpg-sign",
                        "-m",
                        "Record approved Shape documentation",
                    ],
                )?;
                Ok(())
            }
            _ => Err(WorktreeError::Git),
        }
    }

    /// Git refuses removal when the owned checkout has tracked or untracked edits.
    pub fn remove(self, granted_repo: &Path, owned_root: &Path) -> Result<(), WorktreeError> {
        self.verify(granted_repo, owned_root)?;
        if !git(
            &self.path,
            [
                "status",
                "--porcelain",
                "--ignored",
                "--untracked-files=all",
            ],
        )?
        .is_empty()
        {
            return Err(WorktreeError::Git);
        }
        git(
            &self.repository,
            [
                OsStr::new("worktree"),
                OsStr::new("remove"),
                OsStr::new("--"),
                git_path(&self.path).as_os_str(),
            ],
        )?;
        Ok(())
    }
}

fn filter_overrides(repository: &Path) -> Result<Vec<OsString>, WorktreeError> {
    // Disable each configured checkout filter without changing repo config.
    let (filter_status, filters) = git_output(
        repository,
        ["config", "--name-only", "--get-regexp", "^filter\\."],
    )?;
    if !matches!(filter_status, Some(0 | 1)) {
        return Err(WorktreeError::InvalidRepository);
    }
    let filters = String::from_utf8(filters).map_err(|_| WorktreeError::InvalidRepository)?;
    let mut overrides = Vec::new();
    for key in filters.lines() {
        if let Some((driver, _)) = key.rsplit_once('.') {
            if !driver.starts_with("filter.") || driver.contains('=') {
                return Err(WorktreeError::InvalidRepository);
            }
            for assignment in ["process=", "smudge=", "clean=", "required=false"] {
                overrides.push(OsString::from("-c"));
                overrides.push(OsString::from(format!("{driver}.{assignment}")));
            }
        }
    }
    Ok(overrides)
}

fn git_path(path: &Path) -> OsString {
    #[cfg(windows)]
    if let Some(path) = path.to_str() {
        if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{unc}").into();
        }
        if let Some(regular) = path.strip_prefix(r"\\?\") {
            return regular.into();
        }
    }
    path.as_os_str().to_owned()
}

fn repository_root(granted: &Path) -> Result<PathBuf, WorktreeError> {
    let repository = granted
        .canonicalize()
        .map_err(|_| WorktreeError::InvalidRepository)?;
    let prefix = git(&repository, ["rev-parse", "--show-prefix"])?;
    let inside = git(&repository, ["rev-parse", "--is-inside-work-tree"])?;
    if !matches!(prefix.as_slice(), b"\n" | b"\r\n") || !inside.starts_with(b"true") {
        return Err(WorktreeError::InvalidRepository);
    }
    Ok(repository)
}

fn git(
    root: &Path,
    args: impl IntoIterator<Item = impl AsRef<OsStr>>,
) -> Result<Vec<u8>, WorktreeError> {
    let (status, bytes) = git_output(root, args)?;
    if status == Some(0) {
        Ok(bytes)
    } else {
        Err(WorktreeError::Git)
    }
}

fn git_output(
    root: &Path,
    args: impl IntoIterator<Item = impl AsRef<OsStr>>,
) -> Result<(Option<i32>, Vec<u8>), WorktreeError> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let mut command = Command::new("git");
    command.current_dir(root);
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
    // A disabled hooks path must be a device, not a relative path inside a repo.
    let hooks = if cfg!(windows) {
        "core.hooksPath=NUL"
    } else {
        "core.hooksPath=/dev/null"
    };
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "--no-pager",
            "-c",
            hooks,
            "-c",
            "core.fsmonitor=false",
            "-c",
            "submodule.recurse=false",
        ])
        .args(args.into_iter().map(|arg| OsString::from(arg.as_ref())))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|_| WorktreeError::Git)?;
    let mut bytes = Vec::new();
    let result = child
        .stdout
        .take()
        .ok_or(WorktreeError::Git)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes);
    if result.is_err() || bytes.len() as u64 > LIMIT {
        let _ = child.kill();
        let _ = child.wait();
        return Err(WorktreeError::Git);
    }
    let code = child.wait().map_err(|_| WorktreeError::Git)?.code();
    Ok((code, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(path: &Path) {
        fs::create_dir(path).unwrap();
        git(path, ["init", "-q"]).unwrap();
        fs::write(path.join("file.txt"), "committed").unwrap();
        fs::write(path.join(".gitignore"), "ignored\n").unwrap();
        git(path, ["add", "file.txt", ".gitignore"]).unwrap();
        git(
            path,
            [
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-qm",
                "base",
            ],
        )
        .unwrap();
    }

    #[test]
    fn isolates_checkout_and_refuses_dirty_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let owned = dir.path().join("owned");
        repo(&source);
        fs::write(source.join("file.txt"), "unrelated").unwrap();
        let tree = Worktree::create(&source, &owned).unwrap();
        assert_eq!(
            fs::read_to_string(tree.path().join("file.txt")).unwrap(),
            "committed"
        );
        assert_eq!(
            fs::read_to_string(source.join("file.txt")).unwrap(),
            "unrelated"
        );
        assert_eq!(
            tree.base_revision(),
            String::from_utf8(git(tree.path(), ["rev-parse", "HEAD"]).unwrap())
                .unwrap()
                .trim()
        );
        assert!(tree.verify(&source, dir.path()).is_err());
        assert!(Worktree::restore(&source, &owned, tree.path(), tree.base_revision()).is_ok());
        assert!(Worktree::restore(&source, &owned, &source, tree.base_revision()).is_err());
        fs::write(tree.path().join("ignored"), "keep me").unwrap();
        assert_eq!(
            tree.clone().remove(&source, &owned),
            Err(WorktreeError::Git)
        );
        assert!(tree.path().join("ignored").exists());
        fs::remove_file(tree.path().join("ignored")).unwrap();
        let path = tree.path().to_owned();
        tree.remove(&source, &owned).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn rejects_subfolder_grant_and_disables_checkout_filters() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let child = source.join("child");
        let owned = dir.path().join("owned");
        repo(&source);
        fs::create_dir(&child).unwrap();
        assert!(matches!(
            Worktree::create(&child, &owned),
            Err(WorktreeError::InvalidRepository)
        ));
        fs::write(source.join(".gitattributes"), "*.txt filter=custom\n").unwrap();
        git(&source, ["add", ".gitattributes"]).unwrap();
        git(
            &source,
            [
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-qm",
                "attributes",
            ],
        )
        .unwrap();
        git(
            &source,
            ["config", "filter.custom.smudge", "untrusted-filter"],
        )
        .unwrap();
        git(&source, ["config", "filter.custom.required", "true"]).unwrap();
        let tree = Worktree::create(&source, &owned).unwrap();
        assert_eq!(
            fs::read_to_string(tree.path().join("file.txt")).unwrap(),
            "committed"
        );
    }
}
