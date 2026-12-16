use crate::features::{
    sessions::Session,
    work_graph::{GraphCommand, GraphError, GraphQuery, GraphResult, WorkGraph},
};
use std::{path::PathBuf, sync::Mutex};
use tauri::{Manager, WebviewWindow};

pub struct GraphState {
    directory: PathBuf,
    graph: Mutex<Option<WorkGraph>>,
}

impl GraphState {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            graph: Mutex::default(),
        }
    }
}

// Open lazily so a damaged document cannot prevent terminal recovery.
async fn graph_task(
    window: WebviewWindow,
    operation: impl FnOnce(&mut WorkGraph) -> Result<GraphResult, GraphError> + Send + 'static,
) -> Result<GraphResult, GraphError> {
    if window.label() != "main" {
        return Err(GraphError::Unavailable("Work Graph unavailable.".into()));
    }
    tauri::async_runtime::spawn_blocking(move || with_graph(&window, operation))
        .await
        .map_err(|_| GraphError::Unavailable("Work Graph task failed.".into()))?
}

pub(super) fn with_graph<T, E: From<GraphError>>(
    window: &WebviewWindow,
    operation: impl FnOnce(&mut WorkGraph) -> Result<T, E>,
) -> Result<T, E> {
    let state = window.state::<GraphState>();
    let mut guard = state
        .graph
        .lock()
        .map_err(|_| GraphError::Unavailable("Work Graph unavailable.".into()))?;
    let graph = match guard.as_mut() {
        Some(graph) => graph,
        None => guard.insert(WorkGraph::open(
            &state.directory,
            window.state::<Session>().inner().clone(),
        )?),
    };
    operation(graph)
}
#[tauri::command]
#[specta::specta]
pub async fn graph_query(
    window: WebviewWindow,
    query: GraphQuery,
) -> Result<GraphResult, GraphError> {
    graph_task(window, move |graph| graph.query(query)).await
}

#[tauri::command]
#[specta::specta]
pub async fn graph_dispatch(
    window: WebviewWindow,
    command: GraphCommand,
) -> Result<GraphResult, GraphError> {
    let caller = window.clone();
    graph_task(window, move |graph| {
        if matches!(&command, GraphCommand::ArchiveInitiative { .. })
            && caller
                .state::<super::runs::RunnerState>()
                .active(None)
                .map_err(|_| {
                    GraphError::Unavailable("Cannot check Managed Run execution.".into())
                })?
        {
            return Err(GraphError::Rejected(
                "Cancel active execution before archiving.".into(),
            ));
        }
        graph.dispatch(command)
    })
    .await
}
