use crate::features::managed_run::{
    evidence::{Capture, ShapeEvidence},
    RunArtifact, RunPhase,
};
use crate::features::managed_run::{ManagedRun, ManagedRuns, RunCommand, RunError};
use crate::features::work_graph::GraphQuery;
use crate::features::{sessions::Session, workspace::Workspace};
use std::collections::BTreeMap;
use std::{path::PathBuf, sync::Mutex};
use tauri::{Manager, WebviewWindow};

pub struct RunState {
    directory: PathBuf,
    runs: Mutex<Option<ManagedRuns>>,
    captures: Mutex<BTreeMap<String, Capture>>,
}

impl RunState {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            runs: Mutex::default(),
            captures: Mutex::default(),
        }
    }
}

async fn run_task<T: Send + 'static>(
    window: WebviewWindow,
    operation: impl FnOnce(&WebviewWindow, &mut ManagedRuns) -> Result<T, RunError> + Send + 'static,
) -> Result<T, RunError> {
    if window.label() != "main" {
        return Err(RunError::Rejected("Managed Runs unavailable.".into()));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let state = window.state::<RunState>();
        let mut guard = state
            .runs
            .lock()
            .map_err(|_| RunError::Storage("Managed Runs unavailable.".into()))?;
        let runs = match guard.as_mut() {
            Some(runs) => runs,
            None => guard.insert(ManagedRuns::open(&state.directory)?),
        };
        operation(&window, runs)
    })
    .await
    .map_err(|_| RunError::Storage("Managed Run task failed.".into()))?
}

#[tauri::command]
#[specta::specta]
pub async fn run_list(window: WebviewWindow) -> Result<Vec<ManagedRun>, RunError> {
    run_task(window, |_, runs| Ok(runs.list().to_vec())).await
}

#[tauri::command]
#[specta::specta]
pub async fn run_dispatch(
    window: WebviewWindow,
    command: RunCommand,
) -> Result<ManagedRun, RunError> {
    run_task(window, |window, runs| {
        let (initiative_id, node_id) = match &command {
            RunCommand::Create {
                initiative_id,
                node_id,
                ..
            } => (initiative_id, node_id),
            RunCommand::Edit { run_id, .. } | RunCommand::Approve { run_id, .. } => {
                let run = runs
                    .list()
                    .iter()
                    .find(|run| &run.id == run_id)
                    .ok_or_else(|| RunError::Rejected("Managed Run unavailable.".into()))?;
                if window.state::<RunnerState>().active(Some(run_id))? {
                    return Err(RunError::Conflict(
                        "Cancel execution before editing this run.".into(),
                    ));
                }
                (&run.initiative_id, &run.node_id)
            }
        };
        let initiative_id = initiative_id.clone();
        let query = GraphQuery::Initiative {
            initiative_id: initiative_id.clone(),
        };
        let node_id = node_id.clone();
        super::graph::with_graph(window, |graph| {
            let snapshot = graph.query(query)?;
            if !snapshot.initiative.is_some_and(|initiative| {
                initiative.status == "active"
                    && initiative
                        .nodes
                        .iter()
                        .any(|node| node.id == node_id && node.kind == "delivery")
            }) {
                return Err(RunError::Rejected(
                    "Select the delivery node of an active initiative.".into(),
                ));
            }
            let shape = match &command {
                RunCommand::Edit {
                    run_id,
                    artifact:
                        RunArtifact::Shape {
                            conversation_revision,
                            documentation_revision,
                            ..
                        },
                    ..
                } => Some((
                    run_id,
                    *conversation_revision,
                    documentation_revision.as_str(),
                )),
                RunCommand::Approve {
                    run_id,
                    phase: RunPhase::Shape,
                    artifact_revision,
                    ..
                } => {
                    let artifact = runs
                        .list()
                        .iter()
                        .find(|run| &run.id == run_id)
                        .and_then(|run| {
                            run.artifacts
                                .iter()
                                .find(|item| item.revision == *artifact_revision)
                        })
                        .ok_or_else(|| RunError::Conflict("Shape revision unavailable.".into()))?;
                    match &artifact.artifact {
                        RunArtifact::Shape {
                            conversation_revision,
                            documentation_revision,
                            ..
                        } => Some((
                            run_id,
                            *conversation_revision,
                            documentation_revision.as_str(),
                        )),
                        _ => return Err(RunError::Rejected("Select a Shape revision.".into())),
                    }
                }
                RunCommand::Edit { run_id, .. } | RunCommand::Approve { run_id, .. } => {
                    let shape = runs
                        .list()
                        .iter()
                        .find(|run| &run.id == run_id)
                        .and_then(|run| run.approved_artifact(RunPhase::Shape))
                        .ok_or_else(|| {
                            RunError::Rejected("Approve Shape before advancing.".into())
                        })?;
                    match shape {
                        RunArtifact::Shape {
                            conversation_revision,
                            documentation_revision,
                            ..
                        } => Some((
                            run_id,
                            *conversation_revision,
                            documentation_revision.as_str(),
                        )),
                        _ => return Err(capture_unavailable()),
                    }
                }
                RunCommand::Create { .. } => None,
            };
            if let Some((run_id, conversation, documentation)) = shape {
                let state = window.state::<RunState>();
                let captures = state.captures.lock().map_err(|_| capture_unavailable())?;
                let capture = captures.get(run_id).ok_or_else(capture_unavailable)?;
                verify_link(graph, &initiative_id, &node_id, &capture.session_key)?;
                capture.verify(
                    &window.state::<Session>(),
                    &window.state::<Workspace>(),
                    conversation,
                    documentation,
                )?;
            }
            runs.dispatch(command)
        })
    })
    .await
}

impl From<crate::features::work_graph::GraphError> for RunError {
    fn from(_: crate::features::work_graph::GraphError) -> Self {
        Self::Rejected("Initiative unavailable.".into())
    }
}

fn capture_unavailable() -> RunError {
    RunError::Conflict("Capture and review Shape evidence first.".into())
}

fn verify_link(
    graph: &mut crate::features::work_graph::WorkGraph,
    initiative_id: &str,
    node_id: &str,
    key: &str,
) -> Result<(), RunError> {
    let snapshot = graph.query(GraphQuery::Inspect {
        initiative_id: initiative_id.into(),
        node_id: node_id.into(),
    })?;
    if snapshot
        .initiative
        .is_some_and(|item| item.status == "active")
        && snapshot.inspector.is_some_and(|item| {
            item.sessions
                .iter()
                .any(|row| row.session_key == key && row.session_id.is_some())
        })
    {
        Ok(())
    } else {
        Err(RunError::Rejected(
            "Select a session linked to this delivery node.".into(),
        ))
    }
}

#[tauri::command]
#[specta::specta]
pub async fn run_capture_shape(
    window: WebviewWindow,
    run_id: String,
    session_key: String,
    workspace_id: u32,
) -> Result<ShapeEvidence, RunError> {
    run_task(window, move |window, runs| {
        let run = runs
            .list()
            .iter()
            .find(|run| run.id == run_id)
            .ok_or_else(|| RunError::Rejected("Managed Run unavailable.".into()))?;
        super::graph::with_graph(window, |graph| {
            verify_link(graph, &run.initiative_id, &run.node_id, &session_key)?;
            let sources = Capture::read(
                &window.state::<Session>(),
                &window.state::<Workspace>(),
                workspace_id,
                &session_key,
            )?;
            let capture = Capture::new(session_key, workspace_id, sources)?;
            let result = capture.review.clone();
            let state = window.state::<RunState>();
            let mut captures = state.captures.lock().map_err(|_| capture_unavailable())?;
            if captures.len() >= 8 && !captures.contains_key(&run_id) {
                captures.pop_first();
            }
            captures.insert(run_id, capture);
            Ok(result)
        })
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn run_execution_list(window: WebviewWindow) -> Result<Vec<Execution>, RunError> {
    run_task(window, |window, _| {
        window.state::<RunnerState>().get()?.list()
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn run_execution_cancel(window: WebviewWindow, run_id: String) -> Result<(), RunError> {
    run_task(window, move |window, _| {
        window.state::<RunnerState>().get()?.cancel(&run_id)?;
        Ok(())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn run_execution_start(
    window: WebviewWindow,
    run_id: String,
    revision: u32,
    workspace_id: u32,
    provider: Provider,
    retry: bool,
) -> Result<Execution, RunError> {
    run_task(window, move |window, runs| {
        let run = runs
            .list()
            .iter()
            .find(|run| run.id == run_id)
            .ok_or_else(|| RunError::Rejected("Managed Run unavailable.".into()))?;
        let RunArtifact::Shape {
            conversation_revision,
            documentation_revision,
            ..
        } = run
            .approved_artifact(RunPhase::Shape)
            .ok_or_else(capture_unavailable)?
        else {
            return Err(capture_unavailable());
        };
        let state = window.state::<RunState>();
        let workspace = window.state::<Workspace>();
        let repository = workspace
            .resolve(workspace_id, "")
            .map_err(|_| RunError::Rejected("Select the approved repository again.".into()))?;
        let runner = window.state::<RunnerState>().get()?;
        let execution = super::graph::with_graph(window, |graph| {
            let captures = state.captures.lock().map_err(|_| capture_unavailable())?;
            let capture = captures
                .get(&run_id)
                .filter(|capture| capture.workspace_id == workspace_id)
                .ok_or_else(capture_unavailable)?;
            verify_link(
                graph,
                &run.initiative_id,
                &run.node_id,
                &capture.session_key,
            )?;
            capture.verify(
                &window.state::<Session>(),
                &workspace,
                *conversation_revision,
                documentation_revision,
            )?;
            if retry {
                runner.retry(run, revision, &repository)
            } else {
                runner.queue(
                    run,
                    revision,
                    &repository,
                    provider,
                    Some(capture.documentation()),
                )
            }
        })?;
        let run = run.clone();
        #[cfg(feature = "native-smoke")]
        let smoke = window.state::<super::Profile>().profile_smoke;
        tauri::async_runtime::spawn_blocking(move || {
            #[cfg(feature = "native-smoke")]
            if smoke {
                let _ = runner.drive_smoke(&run);
                return;
            }
            let _ = runner.drive(&run);
        });
        Ok(execution)
    })
    .await
}

use crate::features::managed_run::{
    execution::{Execution, Status},
    runner::Runner,
};
use crate::infrastructure::managed_worker::Provider;

pub struct RunnerState {
    directory: PathBuf,
    inner: Mutex<Option<Runner>>,
    evidence_protection: bool,
    shutting_down: std::sync::atomic::AtomicBool,
}

impl RunnerState {
    pub fn new(directory: PathBuf, evidence_protection: bool) -> Self {
        Self {
            directory,
            evidence_protection,
            inner: Mutex::default(),
            shutting_down: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn get(&self) -> Result<Runner, RunError> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| RunError::Storage("Execution unavailable.".into()))?;
        if self
            .shutting_down
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err(RunError::Rejected("Application is shutting down.".into()));
        }
        let runner = match inner.as_ref() {
            Some(runner) => runner,
            None => inner.insert(Runner::open(&self.directory, self.evidence_protection)?),
        };
        Ok(runner.clone())
    }

    pub(super) fn active(&self, run_id: Option<&str>) -> Result<bool, RunError> {
        let inner = self
            .inner
            .lock()
            .map_err(|_| RunError::Storage("Execution unavailable.".into()))?;
        let Some(runner) = inner.as_ref() else {
            return Ok(false);
        };
        Ok(runner.list()?.iter().any(|execution| {
            run_id.is_none_or(|id| execution.run_id == id)
                && matches!(execution.status, Status::Queued | Status::Running)
        }))
    }

    pub fn shutdown(&self) -> Result<(), RunError> {
        self.shutting_down
            .store(true, std::sync::atomic::Ordering::Release);
        let inner = self
            .inner
            .lock()
            .map_err(|_| RunError::Storage("Execution unavailable.".into()))?;
        if let Some(runner) = inner.as_ref() {
            runner.shutdown()?;
        }
        Ok(())
    }
}

#[tauri::command]
#[specta::specta]
pub async fn run_execution_evidence(
    window: WebviewWindow,
    run_id: String,
    attempt_id: u32,
) -> Result<Option<String>, RunError> {
    run_task(window, move |window, _| {
        window
            .state::<RunnerState>()
            .get()?
            .evidence(&run_id, attempt_id)
    })
    .await
}
