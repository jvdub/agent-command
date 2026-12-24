use super::process_scope::ProcessScope;
use portable_pty::{CommandBuilder, PtySize};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub type Input = Arc<Mutex<Box<dyn Write + Send>>>;
pub type Output = Box<dyn Read + Send>;

#[cfg(target_os = "linux")]
type Master = Box<dyn portable_pty::MasterPty + Send>;
#[cfg(target_os = "linux")]
type Child = Box<dyn portable_pty::Child + Send + Sync>;
#[cfg(windows)]
use super::windows_pty::{Child, Master};

pub struct Pty {
    pub master: Option<Master>,
    child: Child,
    pub input: Option<Input>,
    scope: Option<ProcessScope>,
}

impl Pty {
    pub fn start(
        program: &str,
        args: &[String],
        directory: &Path,
        size: PtySize,
    ) -> Result<(Self, Output), Box<dyn std::error::Error + Send + Sync>> {
        #[cfg(windows)]
        let replacement = resolve_windows_codex(program, || installed_harness("codex"))?;
        #[cfg(windows)]
        let program = replacement
            .as_deref()
            .and_then(Path::to_str)
            .unwrap_or(program);
        let mut command = command_builder(program, args)?;
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.cwd(directory);
        #[cfg(windows)]
        let (master, child, input, output, scope) = {
            let (master, child, input, output, scope) =
                super::windows_pty::open(&command, directory, size)?;
            (
                master,
                child,
                Box::new(input) as Box<dyn Write + Send>,
                Box::new(output) as Output,
                scope,
            )
        };
        #[cfg(target_os = "linux")]
        let (master, child, input, output, scope) = {
            let pair = portable_pty::native_pty_system().openpty(size)?;
            let output = pair.master.try_clone_reader()?;
            let input = pair.master.take_writer()?;
            let mut child = pair.slave.spawn_command(command)?;
            let scope = ProcessScope::attach(child.as_ref()).inspect_err(|_| {
                let _ = child.kill();
            })?;
            (pair.master, child, input, output, scope)
        };
        Ok((
            Self {
                master: Some(master),
                child,
                input: Some(Arc::new(Mutex::new(input))),
                scope: Some(scope),
            },
            output,
        ))
    }

    pub fn stop(&mut self) -> io::Result<()> {
        self.terminate()?;
        self.child.wait()?;
        Ok(())
    }

    fn terminate(&mut self) -> io::Result<()> {
        if let Some(scope) = &self.scope {
            scope.stop()?;
            self.scope.take();
        }
        self.close_master();
        Ok(())
    }

    pub fn try_exit(&mut self) -> io::Result<Option<u32>> {
        #[cfg(windows)]
        {
            let Some(status) = self.child.try_wait()? else {
                return Ok(None);
            };
            self.terminate()?;
            Ok(Some(status.exit_code()))
        }
        #[cfg(target_os = "linux")]
        {
            if let Some(scope) = &self.scope {
                if !scope.finished()? {
                    return Ok(None);
                }
            }
            self.terminate()?;
            Ok(Some(self.child.wait()?.exit_code()))
        }
    }

    fn close_master(&mut self) {
        self.input.take();
        self.master.take();
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.stop();
    }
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
            if let Ok(metadata) = candidate.metadata() {
                #[cfg(unix)]
                let executable = {
                    use std::os::unix::fs::PermissionsExt;
                    metadata.permissions().mode() & 0o111 != 0
                };
                #[cfg(not(unix))]
                let executable = true;
                if metadata.is_file() && executable {
                    #[cfg(windows)]
                    if name == "codex" && is_desktop_codex(&candidate.to_string_lossy()) {
                        desktop_codex.get_or_insert(candidate);
                        continue;
                    }
                    return Some(candidate);
                }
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
        return super::windows_packages::installed_codex();
    }
    found
}

#[cfg(windows)]
fn resolve_windows_codex(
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

fn command_builder(program: &str, args: &[String]) -> io::Result<CommandBuilder> {
    #[cfg(windows)]
    if Path::new(program)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
    {
        let mut tokens = Vec::new();
        for token in std::iter::once(program).chain(args.iter().map(String::as_str)) {
            if token.contains(['"', '\r', '\n', '\0']) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Unsupported character in batch launcher argument",
                ));
            }
            tokens.push(format!("\"{token}\""));
        }
        let mut command =
            CommandBuilder::new(std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd.exe".into()));
        command.env("AGENTIC_COMMAND_BATCH", tokens.join(" "));
        command.args(["/d", "/v:off", "/c", "%AGENTIC_COMMAND_BATCH%"]);
        return Ok(command);
    }
    let mut command = CommandBuilder::new(program);
    // The Codex desktop package ships a CLI binary without the standalone
    // daemon payload. Interactive sessions can run directly in the PTY.
    #[cfg(windows)]
    if is_desktop_codex(program) && !args.iter().any(|arg| arg == "--no-daemon") {
        command.arg("--no-daemon");
    }
    command.args(args);
    Ok(command)
}

#[cfg(windows)]
pub(crate) fn is_desktop_codex(program: &str) -> bool {
    let path = Path::new(program);
    let Some(resources) = path.parent() else {
        return false;
    };
    let Some(app) = resources.parent() else {
        return false;
    };
    let Some(package) = app.parent() else {
        return false;
    };
    let Some(windows_apps) = package.parent() else {
        return false;
    };
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("codex.exe"))
        && resources
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("resources"))
        && app
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("app"))
        && package.file_name().is_some_and(|name| {
            name.to_string_lossy()
                .to_ascii_lowercase()
                .starts_with("openai.codex_")
        })
        && windows_apps
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("WindowsApps"))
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

    #[test]
    fn bundled_codex_uses_direct_mode_without_duplicate_flags() {
        let packaged =
            r"C:\Program Files\WindowsApps\OpenAI.Codex_1.0_x64__test\app\resources\codex.exe";
        let args = vec!["resume".into(), "--last".into()];
        let command = command_builder(packaged, &args).unwrap();
        assert_eq!(command.get_argv()[1], "--no-daemon");
        assert_eq!(command.get_argv()[2], "resume");
        let explicit = command_builder(packaged, &["--no-daemon".into()]).unwrap();
        assert_eq!(explicit.get_argv().len(), 2);
        let standalone = command_builder(r"C:\tools\codex.exe", &args).unwrap();
        assert_eq!(standalone.get_argv()[1], "resume");
    }
}
