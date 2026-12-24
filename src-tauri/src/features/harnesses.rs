#[cfg(windows)]
use crate::infrastructure::pty::is_desktop_codex;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

#[derive(
    Clone, Copy, Debug, Deserialize, Serialize, specta::Type, PartialEq, Eq, PartialOrd, Ord,
)]
#[serde(rename_all = "lowercase")]
pub enum HarnessId {
    Codex,
    Claude,
    Opencode,
}

impl HarnessId {
    pub const ALL: [Self; 3] = [Self::Codex, Self::Claude, Self::Opencode];

    pub fn command(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Opencode => "opencode",
        }
    }

    pub fn resolve(self, override_path: Option<&Path>) -> io::Result<PathBuf> {
        if let Some(path) = override_path {
            validate_override(path)?;
            return Ok(path.to_path_buf());
        }
        installed_harness(self.command()).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "{} was not detected. Install it or choose its launcher in Settings.",
                    self.command()
                ),
            )
        })
    }
}

fn is_launcher(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(windows)]
    {
        path.extension().is_some_and(|ext| {
            ["exe", "cmd", "bat", "com"]
                .iter()
                .any(|candidate| ext.eq_ignore_ascii_case(candidate))
        })
    }
}

pub fn validate_override(path: &Path) -> io::Result<()> {
    if is_launcher(path) {
        return Ok(());
    }
    Err(io::Error::new(io::ErrorKind::InvalidInput,
        "The configured launcher is unavailable or unsupported. Choose a launcher or reset to auto-detect in Settings."))
}

pub(crate) fn find_harness(name: &str, paths: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    #[cfg(windows)]
    let mut desktop_codex = None;
    let extensions: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ".com"]
    } else {
        &[""]
    };
    for directory in paths.filter(|directory| directory.is_absolute()) {
        for extension in extensions {
            let candidate = directory.join(format!("{name}{extension}"));
            if is_launcher(&candidate) {
                #[cfg(windows)]
                if name == "codex" && is_desktop_codex(&candidate.to_string_lossy()) {
                    desktop_codex.get_or_insert(candidate);
                    continue;
                }
                return Some(candidate);
            }
        }
    }
    #[cfg(windows)]
    return desktop_codex;
    #[cfg(not(windows))]
    None
}

pub(crate) fn installed_harness(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = find_harness(name, std::env::split_paths(&path));
    #[cfg(windows)]
    if name == "codex" && found.is_none() {
        return crate::infrastructure::windows_packages::installed_codex();
    }
    found
}

#[cfg(windows)]
pub(crate) fn resolve_windows_codex(
    program: &str,
    discover: impl FnOnce() -> Option<PathBuf>,
) -> io::Result<Option<PathBuf>> {
    if program.eq_ignore_ascii_case("codex")
        || program.eq_ignore_ascii_case("codex.exe")
        || (is_desktop_codex(program) && !Path::new(program).is_file())
    {
        return discover().map(Some).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Codex could not be found. Install Codex or make its executable available on PATH, then restart the session.",
            )
        });
    }
    Ok(None)
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;

    #[test]
    fn stale_desktop_session_resolves_without_changing_custom_programs() {
        let root = tempfile::tempdir().unwrap();
        let stale = root
            .path()
            .join("WindowsApps/OpenAI.Codex_old/app/resources/codex.exe");
        let current = root
            .path()
            .join("WindowsApps/OpenAI.Codex_new/app/resources/codex.exe");
        let stale = stale.to_str().unwrap();
        assert_eq!(
            resolve_windows_codex(stale, || Some(current.clone())).unwrap(),
            Some(current)
        );
        assert_eq!(
            resolve_windows_codex(stale, || None).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(
            resolve_windows_codex(r"C:\custom\codex.exe", || panic!(
                "custom path must not be replaced"
            ))
            .unwrap(),
            None
        );
    }
}
