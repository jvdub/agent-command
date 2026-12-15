use crate::features::managed_run::{ManagedRun, ManagedRuns, RunCommand, RunError};
use crate::features::work_graph::GraphQuery;
use std::{path::PathBuf, sync::Mutex};
use tauri::{Manager, WebviewWindow};

pub struct RunState {
    directory: PathBuf,
    runs: Mutex<Option<ManagedRuns>>,
}

impl RunState {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            runs: Mutex::default(),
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
