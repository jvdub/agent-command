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
                        .and_then(|run| {
                            let approved = run
                                .approvals
                                .iter()
                                .find(|item| item.phase == RunPhase::Shape)?;
                            run.artifacts
                                .iter()
                                .find(|item| item.revision == approved.artifact_revision)
                        })
                        .ok_or_else(|| {
                            RunError::Rejected("Approve Shape before advancing.".into())
                        })?;
                    match &shape.artifact {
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
