use super::{
    execution::{Execution, ExecutionConfig, ExecutionStore, Status, Usage, WorkerRole},
    worker_evidence::WorkerEvidence,
    ManagedRun, RunArtifact, RunError, RunPhase,
};
use crate::features::git_status::ShapeDocumentation;
use crate::infrastructure::{
    managed_worker::{self, Provider, Role, State},
    managed_worktree::Worktree,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct Runner(Arc<Inner>);
struct Inner {
    root: PathBuf,
    state: Mutex<Control>,
    evidence: Mutex<WorkerEvidence>,
}
struct Control {
    store: ExecutionStore,
    active: Option<(String, Arc<AtomicBool>)>,
    shutdown: bool,
}

impl Control {
    fn is_busy(&self) -> bool {
        self.shutdown
            || self.active.is_some()
            || self
                .store
                .list()
                .iter()
                .any(|entry| matches!(entry.status, Status::Queued | Status::Running))
    }
}

type Execute = fn(
    Provider,
    Role,
    &Path,
    &str,
    &AtomicBool,
    Duration,
) -> std::io::Result<managed_worker::Outcome>;

fn unavailable() -> RunError {
    RunError::Storage("Managed execution unavailable.".into())
}
fn scope_error() -> RunError {
    RunError::Rejected("The approved repository worktree is unavailable.".into())
}

impl Runner {
    pub fn open(profile: &Path, protection: bool) -> Result<Self, RunError> {
        let store = ExecutionStore::open(profile)?;
        let mut evidence = WorkerEvidence::open(profile, protection)
            .or_else(|_| WorkerEvidence::open(profile, false))
            .map_err(|_| unavailable())?;
        let _ = evidence.prune(
            |id, attempt| Self::eligible(&store, id, attempt),
            std::time::SystemTime::now(),
        );
        Ok(Self(Arc::new(Inner {
            root: profile.join("managed-worktrees"),
            evidence: Mutex::new(evidence),
            state: Mutex::new(Control {
                store,
                active: None,
                shutdown: false,
            }),
        })))
    }

    fn eligible(store: &ExecutionStore, id: &str, attempt: u32) -> bool {
        store.list().iter().any(|run| {
            run.run_id == id
                && matches!(
                    run.status,
                    Status::Succeeded | Status::Failed | Status::Cancelled
                )
                && run.attempts.iter().any(|item| item.id == attempt)
        })
    }

    pub fn evidence(&self, id: &str, attempt: u32) -> Result<Option<String>, RunError> {
        let state = self.0.state.lock().map_err(|_| unavailable())?;
        if !state.store.list().iter().any(|run| {
            run.run_id == id
                && run
                    .attempts
                    .iter()
                    .any(|item| item.id == attempt && item.status != Status::Running)
        }) {
            return Ok(None);
        }
        self.0
            .evidence
            .lock()
            .map_err(|_| unavailable())?
            .read(id, attempt)
            .map(|output| output.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
            .map_err(|_| unavailable())
    }

    pub fn list(&self) -> Result<Vec<Execution>, RunError> {
        Ok(self
            .0
            .state
            .lock()
            .map_err(|_| unavailable())?
            .store
            .list()
            .to_vec())
    }

    pub fn queue(
        &self,
        run: &ManagedRun,
        revision: u32,
        repository: &Path,
        provider: Provider,
        documentation: Option<&ShapeDocumentation>,
    ) -> Result<Execution, RunError> {
        check_approval(run, revision)?;
        let mut state = self.0.state.lock().map_err(|_| unavailable())?;
        if state.is_busy() || state.store.list().iter().any(|item| item.run_id == run.id) {
            return Err(unavailable());
        }
        let repository = repository.canonicalize().map_err(|_| scope_error())?;
        let repository_text = repository.to_str().ok_or_else(scope_error)?.to_owned();
        let provider = serde_json::to_value(provider)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .ok_or_else(unavailable)?;
        let worktree = if let Some(documentation) = documentation {
            let base = documentation
                .base_revision()
                .ok_or_else(scope_error)?
                .trim();
            Worktree::create_at(&repository, &self.0.root, base)
        } else {
            Worktree::create(&repository, &self.0.root)
        }
        .map_err(|_| scope_error())?;
        if documentation.is_some_and(|review| {
            review.materialize(worktree.path()).is_none()
                || worktree
                    .commit_documentation(&repository, &self.0.root, review.paths())
                    .is_err()
        }) {
            let _ = worktree.remove(&repository, &self.0.root);
            return Err(scope_error());
        }
        let config = ExecutionConfig {
            repository: repository_text,
            worktree: worktree.path().to_str().ok_or_else(scope_error)?.into(),
            base_revision: worktree.base_revision().into(),
            provider,
        };
        let result = state.store.queue(run, revision, config);
        if result.is_err() {
            let _ = worktree.remove(&repository, &self.0.root);
        }
        result
    }

    pub fn retry(
        &self,
        run: &ManagedRun,
        revision: u32,
        repository: &Path,
    ) -> Result<Execution, RunError> {
        check_approval(run, revision)?;
        let mut state = self.0.state.lock().map_err(|_| unavailable())?;
        if state.is_busy() {
            return Err(unavailable());
        }
        #[cfg(target_os = "linux")]
        if state
            .store
            .list()
            .iter()
            .any(|item| item.run_id == run.id && item.status == Status::Interrupted)
        {
            return Err(RunError::Conflict(
                "Interrupted execution needs confirmed worker cleanup before retry.".into(),
            ));
        }
        let config = state
            .store
            .list()
            .iter()
            .find(|item| item.run_id == run.id)
            .map(|item| &item.config)
            .ok_or_else(unavailable)?;
        if repository.canonicalize().ok().as_deref() != Some(Path::new(&config.repository)) {
            return Err(scope_error());
        }
        self.restore(config)?;
        state.store.retry(&run.id, revision)
    }

    pub fn cancel(&self, id: &str) -> Result<(), RunError> {
        let mut state = self.0.state.lock().map_err(|_| unavailable())?;
        if let Some((active, flag)) = &state.active {
            if active == id {
                flag.store(true, Ordering::Release);
                return Ok(());
            }
        }
        state.store.cancel(id)?;
        Ok(())
    }

    pub fn drive(&self, run: &ManagedRun) -> Result<(), RunError> {
        self.drive_with(run, managed_worker::execute)
    }

    #[cfg(feature = "native-smoke")]
    pub fn drive_smoke(&self, run: &ManagedRun) -> Result<(), RunError> {
        self.drive_with(run, smoke_worker)
    }

    fn drive_with(&self, run: &ManagedRun, execute: Execute) -> Result<(), RunError> {
        let mut state = self.0.state.lock().map_err(|_| unavailable())?;
        if state.shutdown || state.active.is_some() {
            return Err(unavailable());
        }
        let config = state
            .store
            .list()
            .iter()
            .find(|item| item.run_id == run.id)
            .map(|item| item.config.clone())
            .ok_or_else(unavailable)?;
        let tree = match self.restore(&config) {
            Ok(tree) => tree,
            Err(error) => {
                if let Some(item) = state.store.next(&run.id)? {
                    state.store.finish(
                        &run.id,
                        item.attempt_id,
                        Status::Failed,
                        Usage::default(),
                    )?;
                }
                return Err(error);
            }
        };
        let provider = serde_json::from_value(serde_json::Value::String(config.provider.clone()))
            .map_err(|_| unavailable())?;
        let flag = Arc::new(AtomicBool::new(false));
        state.active = Some((run.id.clone(), flag.clone()));
        drop(state);
        let result = self.attempts(run, &config, &tree, provider, &flag, execute);
        self.0.state.lock().map_err(|_| unavailable())?.active = None;
        result
    }

    fn attempts(
        &self,
        run: &ManagedRun,
        config: &ExecutionConfig,
        tree: &Worktree,
        provider: Provider,
        flag: &AtomicBool,
        execute: Execute,
    ) -> Result<(), RunError> {
        loop {
            let mut state = self.0.state.lock().map_err(|_| unavailable())?;
            if flag.load(Ordering::Acquire) {
                state.store.cancel(&run.id)?;
                return Ok(());
            }
            let Some(item) = state.store.next(&run.id)? else {
                return Ok(());
            };
            drop(state);
            let (role, instruction) = match item.role {
                WorkerRole::Implement => (
                    Role::Implement,
                    "Implement only this approved ticket in the provided worktree.",
                ),
                WorkerRole::Verify => (
                    Role::Verify,
                    "Independently verify this ticket. Do not modify any files. End your final response with AGENTIC_VERIFY_PASSED only if every acceptance criterion passed.",
                ),
            };
            let spec = match run.approved_artifact(RunPhase::Spec) {
                Some(RunArtifact::Spec { markdown }) => markdown.as_str(),
                _ => "",
            };
            let prompt = format!(
                "{instruction}\n\nApproved ticket:\n{}\n\nApproved Spec:\n{spec}",
                serde_json::to_string(&item.ticket).unwrap_or_default()
            );
            let outcome = tree
                .verify(Path::new(&config.repository), &self.0.root)
                .ok()
                .and_then(|_| {
                    execute(
                        provider,
                        role,
                        tree.path(),
                        &prompt,
                        flag,
                        Duration::from_secs(600),
                    )
                    .ok()
                });
            let (status, usage) = match outcome {
                Some(outcome) => {
                    let status = match outcome.state {
                        State::Succeeded
                            if matches!(item.role, WorkerRole::Implement)
                                || managed_worker::verified(&outcome.output) =>
                        {
                            Status::Succeeded
                        }
                        State::Succeeded => Status::Failed,
                        State::Cancelled => Status::Cancelled,
                        State::Failed | State::TimedOut => Status::Failed,
                    };
                    if let Ok(mut evidence) = self.0.evidence.lock() {
                        let _ = evidence.record(&run.id, item.attempt_id, &outcome.output);
                    }
                    (
                        status,
                        Usage {
                            input_tokens: outcome.usage.input_tokens,
                            output_tokens: outcome.usage.output_tokens,
                        },
                    )
                }
                None => (Status::Failed, Usage::default()),
            };
            let mut state = self.0.state.lock().map_err(|_| unavailable())?;
            let status = if flag.load(Ordering::Acquire) {
                Status::Cancelled
            } else {
                status
            };
            let updated = state
                .store
                .finish(&run.id, item.attempt_id, status, usage)?;
            if updated.status != Status::Queued {
                return Ok(());
            }
        }
    }

    pub fn shutdown(&self) -> Result<(), RunError> {
        let mut state = self.0.state.lock().map_err(|_| unavailable())?;
        state.shutdown = true;
        if let Some((_, flag)) = &state.active {
            flag.store(true, Ordering::Release);
        }
        drop(state);
        let start = Instant::now();
        while self
            .0
            .state
            .lock()
            .map_err(|_| unavailable())?
            .active
            .is_some()
        {
            if start.elapsed() > Duration::from_secs(10) {
                return Err(unavailable());
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        Ok(())
    }

    fn restore(&self, config: &ExecutionConfig) -> Result<Worktree, RunError> {
        Worktree::restore(
            Path::new(&config.repository),
            &self.0.root,
            Path::new(&config.worktree),
            &config.base_revision,
        )
        .map_err(|_| scope_error())
    }
}

fn check_approval(run: &ManagedRun, revision: u32) -> Result<(), RunError> {
    if !run.approvals.last().is_some_and(|approval| {
        approval.phase == RunPhase::Tickets && approval.artifact_revision == revision
    }) {
        return Err(RunError::Rejected(
            "Approve the exact Tickets revision first.".into(),
        ));
    }
    Ok(())
}

#[cfg(feature = "native-smoke")]
fn smoke_worker(
    _: Provider,
    role: Role,
    cwd: &Path,
    _: &str,
    cancel: &AtomicBool,
    timeout: Duration,
) -> std::io::Result<managed_worker::Outcome> {
    let event = r#"{"type":"item.completed","item":{"type":"agent_message","text":"managed-worker-fixture\nAGENTIC_VERIFY_PASSED"}}"#;
    let (program, args) = if cfg!(windows) {
        let operation = if matches!(role, Role::Implement) {
            "$ErrorActionPreference='Stop'; Set-Content -LiteralPath fixture.txt -Value managed-worker-fixture -NoNewline"
        } else {
            "$ErrorActionPreference='Stop'; if ((Get-Content -Raw -LiteralPath fixture.txt) -ne 'managed-worker-fixture') { exit 1 }"
        };
        (
            "powershell.exe",
            vec![
                "-NoProfile".into(),
                "-NonInteractive".into(),
                "-Command".into(),
                format!("{operation}; Write-Output '{event}'"),
            ],
        )
    } else {
        let operation = if matches!(role, Role::Implement) {
            "printf managed-worker-fixture > fixture.txt"
        } else {
            "test \"$(cat fixture.txt)\" = managed-worker-fixture"
        };
        (
            "/bin/sh",
            vec![
                "-c".into(),
                format!("{operation} && printf '%s\\n' '{event}'"),
            ],
        )
    };
    managed_worker::execute_command(program, &args, cwd, cancel, timeout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    fn fixture() -> (tempfile::TempDir, PathBuf, Runner, ManagedRun) {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repository");
        let profile = dir.path().join("profile");
        fs::create_dir(&repo).unwrap();
        fs::create_dir(&profile).unwrap();
        let git = |args: &[&str]| {
            assert!(Command::new("git")
                .current_dir(&repo)
                .args(args)
                .output()
                .unwrap()
                .status
                .success());
        };
        git(&["init", "-q"]);
        fs::write(repo.join("notes.txt"), "baseline").unwrap();
        git(&["add", "notes.txt"]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "baseline",
        ]);
        fs::write(repo.join("notes.txt"), "unrelated change").unwrap();
        let runner = Runner::open(&profile, false).unwrap();
        let run = super::super::execution::tests::run();
        (dir, repo, runner, run)
    }

    fn fixture_worker(
        _: Provider,
        role: Role,
        cwd: &Path,
        _: &str,
        cancel: &AtomicBool,
        timeout: Duration,
    ) -> std::io::Result<managed_worker::Outcome> {
        let (program, args) = if cfg!(windows) {
            (
                "powershell.exe",
                vec![
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    if matches!(role, Role::Implement) {
                        "$ErrorActionPreference = 'Stop'; Set-Content -LiteralPath worker.txt -Value fixture -NoNewline"
                    } else {
                        "if ((Get-Content -Raw -LiteralPath worker.txt) -ne 'fixture') { exit 1 }; Write-Output '{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"AGENTIC_VERIFY_PASSED\"}}'"
                    },
                ],
            )
        } else {
            (
                "/bin/sh",
                vec![
                    "-c",
                    if matches!(role, Role::Implement) {
                        "printf fixture > worker.txt"
                    } else {
                        "test \"$(cat worker.txt)\" = fixture && printf '%s\n' '{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"AGENTIC_VERIFY_PASSED\"}}'"
                    },
                ],
            )
        };
        let args = args.into_iter().map(str::to_owned).collect::<Vec<_>>();
        let outcome = managed_worker::execute_command(program, &args, cwd, cancel, timeout)?;
        if matches!(role, Role::Implement) {
            assert!(
                cwd.join("worker.txt").is_file(),
                "Fixture implementation output: {:?}",
                String::from_utf8_lossy(&outcome.output)
            );
        }
        if matches!(role, Role::Verify) {
            assert!(
                managed_worker::verified(&outcome.output),
                "Fixture verifier output: {:?}",
                String::from_utf8_lossy(&outcome.output)
            );
        }
        Ok(outcome)
    }

    #[test]
    fn scoped_fixture_completes_implementation_and_verification_without_touching_source() {
        let (_dir, repo, runner, run) = fixture();
        fs::write(repo.join("CONTEXT.md"), "Reviewed vocabulary").unwrap();
        let documentation =
            crate::features::git_status::shape_documentation(&repo.canonicalize().unwrap())
                .unwrap();
        let execution = runner
            .queue(&run, 7, &repo, Provider::Codex, Some(&documentation))
            .unwrap();
        assert_eq!(
            fs::read_to_string(Path::new(&execution.config.worktree).join("CONTEXT.md")).unwrap(),
            "Reviewed vocabulary",
        );
        let committed = std::process::Command::new("git")
            .args(["show", "HEAD:CONTEXT.md"])
            .current_dir(&execution.config.worktree)
            .output()
            .unwrap();
        assert!(committed.status.success());
        assert_eq!(committed.stdout, b"Reviewed vocabulary");
        let mut competing = run.clone();
        competing.id = "run-2".into();
        assert!(runner
            .queue(&competing, 7, &repo, Provider::Codex, None)
            .is_err());
        runner.drive_with(&run, fixture_worker).unwrap();
        let result = runner.list().unwrap().pop().unwrap();
        assert!(result.status == Status::Succeeded);
        assert_eq!(result.attempts.len(), 4);
        assert_eq!(
            fs::read_to_string(repo.join("notes.txt")).unwrap(),
            "unrelated change"
        );
        assert!(!repo.join("worker.txt").exists());
        assert!(Path::new(&execution.config.worktree)
            .join("worker.txt")
            .is_file());
    }

    fn failure_once(
        provider: Provider,
        role: Role,
        cwd: &Path,
        prompt: &str,
        cancel: &AtomicBool,
        timeout: Duration,
    ) -> std::io::Result<managed_worker::Outcome> {
        if !cwd.join("fixture-attempted").exists() {
            fs::write(cwd.join("fixture-attempted"), "failed")?;
            return Ok(managed_worker::Outcome {
                state: State::Failed,
                usage: managed_worker::Usage {
                    input_tokens: 3,
                    output_tokens: 4,
                },
                output: Vec::new(),
            });
        }
        fixture_worker(provider, role, cwd, prompt, cancel, timeout)
    }

    #[test]
    fn retries_failed_attempt_and_preserves_usage() {
        let (_dir, repo, runner, run) = fixture();
        runner.queue(&run, 7, &repo, Provider::Codex, None).unwrap();
        runner.drive_with(&run, failure_once).unwrap();
        assert!(runner.list().unwrap()[0].status == Status::Failed);
        runner.retry(&run, 7, &repo).unwrap();
        runner.drive_with(&run, failure_once).unwrap();
        let result = runner.list().unwrap().pop().unwrap();
        assert!(result.status == Status::Succeeded);
        assert_eq!(result.attempts.len(), 5);
        assert_eq!(result.usage.input_tokens, 3);
        assert_eq!(result.usage.output_tokens, 4);
    }

    fn blocked(
        _: Provider,
        _: Role,
        cwd: &Path,
        _: &str,
        cancel: &AtomicBool,
        _: Duration,
    ) -> std::io::Result<managed_worker::Outcome> {
        let (program, args) = if cfg!(windows) {
            (
                "powershell.exe",
                vec![
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Start-Sleep -Seconds 20",
                ],
            )
        } else {
            ("/bin/sh", vec!["-c", "sleep 20"])
        };
        let args = args.into_iter().map(str::to_owned).collect::<Vec<_>>();
        managed_worker::execute_command(program, &args, cwd, cancel, Duration::from_secs(30))
    }

    #[test]
    fn shutdown_waits_for_cancelled_attempt() {
        let (_dir, repo, runner, run) = fixture();
        runner.queue(&run, 7, &repo, Provider::Codex, None).unwrap();
        let worker = runner.clone();
        let join = std::thread::spawn(move || worker.drive_with(&run, blocked));
        let start = Instant::now();
        while runner.list().unwrap()[0].status != Status::Running {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(20));
        }
        runner.shutdown().unwrap();
        join.join().unwrap().unwrap();
        assert!(runner.list().unwrap()[0].status == Status::Cancelled);
    }
}
