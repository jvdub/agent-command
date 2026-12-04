use super::process_scope::ProcessScope;
use portable_pty::{CommandBuilder, PtySize};
use std::io::{self, Read, Write};
use std::path::Path;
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
        let mut command = command_builder(program, args)?;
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
            let scope = ProcessScope::attach(child.as_ref()).map_err(|error| {
                let _ = child.kill();
                error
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
    command.args(args);
    Ok(command)
}
