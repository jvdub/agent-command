//! Profile-local Work Graph. The caller serializes commands within the profile lock.
mod links;
mod model;
mod mutation;
mod projection;
#[cfg(test)]
mod tests;
use crate::{
    features::sessions::{Session, SessionSummary},
    infrastructure::json_file,
};
pub use model::*;
use serde::{Deserialize, Serialize};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Serialize, specta::Type)]
#[serde(tag = "code", content = "message", rename_all = "camelCase")]
pub enum GraphError {
    Unavailable(String),
    Storage(String),
    InvalidDocument(String),
    Rejected(String),
    Conflict(String),
}

impl From<String> for GraphError {
    fn from(message: String) -> Self {
        Self::Rejected(message)
    }
}

impl From<&str> for GraphError {
    fn from(message: &str) -> Self {
        Self::Rejected(message.into())
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Document {
    version: u32,
    initiatives: Vec<Initiative>,
}

pub struct WorkGraph {
    path: PathBuf,
    document: Document,
    sessions: Session,
}

impl WorkGraph {
    pub fn open(profile_dir: &Path, sessions: Session) -> Result<Self, GraphError> {
        let path = profile_dir.join("work-graphs.json");
        let document = json_file::read::<Document>(&path)
            .map_err(|error| match error.kind() {
                ErrorKind::InvalidData | ErrorKind::UnexpectedEof => {
                    GraphError::InvalidDocument("Invalid Work Graph document.".into())
                }
                _ => GraphError::Storage("Unable to read Work Graph.".into()),
            })?
            .unwrap_or(Document {
                version: 1,
                initiatives: Vec::new(),
            });
        if document.version != 1 {
            return Err(GraphError::InvalidDocument(
                "Unsupported Work Graph document version.".into(),
            ));
        }
        for (index, g) in document.initiatives.iter().enumerate() {
            if g.id != format!("initiative-{}", index + 1) {
                return Err(GraphError::InvalidDocument(
                    "Invalid initiative identifier.".into(),
                ));
            }
            g.validate().map_err(GraphError::InvalidDocument)?;
        }
        Ok(Self {
            path,
            document,
            sessions,
        })
    }

    fn named_sessions(&self) -> Result<Vec<SessionSummary>, GraphError> {
        self.sessions
            .named_sessions()
            .map_err(|_| GraphError::Unavailable("Session list unavailable.".into()))
    }

    pub fn query(&self, request: GraphQuery) -> Result<GraphResult, GraphError> {
        let (id, node) = match request {
            GraphQuery::List { include_archived } => {
                return Ok(GraphResult {
                    initiatives: self
                        .document
                        .initiatives
                        .iter()
                        .filter(|g| include_archived || g.status != "archived")
                        .map(Initiative::summary)
                        .collect(),
                    ..Default::default()
                })
            }
            GraphQuery::Initiative { initiative_id } => (initiative_id, None),
            GraphQuery::Inspect {
                initiative_id,
                node_id,
            } => (initiative_id, Some(node_id)),
        };
        let graph = self
            .document
            .initiatives
            .iter()
            .find(|g| g.id == id)
            .ok_or("Initiative not found.")?;
        let inspector = match node {
            Some(id) => Some(graph.inspect(&id, &self.named_sessions()?)?),
            None => None,
        };
        Ok(GraphResult {
            inspector,
            ..graph.result()
        })
    }

    pub fn dispatch(&mut self, command: GraphCommand) -> Result<GraphResult, GraphError> {
        let mut candidate = self.document.clone();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "Invalid system clock.")?
            .as_millis()
            .to_string();
        let (graph, node_id, message) = match command {
            GraphCommand::CreateInitiative { input } => {
                let g = Initiative::create(
                    format!("initiative-{}", candidate.initiatives.len() + 1),
                    input,
                    &now,
                )?;
                let node = g.view_state.selected_node_id.clone();
                candidate.initiatives.push(g);
                (
                    candidate.initiatives.last_mut().unwrap(),
                    Some(node),
                    "Initiative created.".into(),
                )
            }
            GraphCommand::ApplyAction {
                initiative_id,
                expected_revision,
                node_id,
                action_id,
                input,
            } => {
                let g = candidate.edit(&initiative_id, expected_revision)?;
                let (node, message) = g.apply(&node_id, &action_id, input, &now)?;
                (g, Some(node), message)
            }
            GraphCommand::LinkSession {
                initiative_id,
                expected_revision,
                node_id,
                session_id,
                session_key,
            } => {
                let g = candidate.edit(&initiative_id, expected_revision)?;
                g.link_session(
                    &node_id,
                    session_id,
                    &session_key,
                    &self.named_sessions()?,
                    &now,
                )?;
                // A freshly created or upgraded session must be durable before its link.
                self.sessions
                    .persist_profile()
                    .map_err(|_| GraphError::Storage("Unable to save linked session.".into()))?;
                (
                    g,
                    Some(node_id),
                    "Session linked to Work Graph node.".into(),
                )
            }
            GraphCommand::UpdateViewState {
                initiative_id,
                expected_revision,
                view_state,
            } => {
                let g = candidate.edit(&initiative_id, expected_revision)?;
                let v = &mut g.view_state;
                if let Some(id) = view_state.selected_node_id {
                    v.selected_node_id = id;
                }
                if let Some(ids) = view_state.expanded_node_ids {
                    v.expanded_node_ids = ids;
                }
                if let Some(zoom) = view_state.zoom {
                    v.zoom = zoom;
                }
                if let Some(pan) = view_state.pan {
                    v.pan = pan;
                }
                (g, None, "Work Graph view state updated.".into())
            }
            GraphCommand::ArchiveInitiative {
                initiative_id,
                expected_revision,
            } => {
                let g = candidate.edit(&initiative_id, expected_revision)?;
                g.status = "archived".into();
                (g, None, "Initiative archived.".into())
            }
        };
        graph.revision = graph.revision.checked_add(1).ok_or("Revision exhausted.")?;
        graph.updated_at = now.clone();
        graph.events.push(GraphHistory {
            id: format!("{}-event-{}", graph.id, graph.revision),
            at: now,
            message,
            node_id: node_id.clone(),
        });
        graph.validate()?;
        let event = GraphChanged {
            kind: "initiative-changed".into(),
            initiative_id: graph.id.clone(),
            revision: graph.revision,
            node_id,
        };
        let result = GraphResult {
            event: Some(event),
            ..graph.result()
        };
        // Never publish the new revision before its atomic replacement succeeds.
        json_file::replace(&self.path, &candidate)
            .map_err(|_| GraphError::Storage("Unable to save Work Graph.".into()))?;
        self.document = candidate;
        Ok(result)
    }
}
impl Document {
    fn edit(&mut self, id: &str, expected: u32) -> Result<&mut Initiative, GraphError> {
        let graph = self
            .initiatives
            .iter_mut()
            .find(|g| g.id == id)
            .ok_or("Initiative not found.")?;
        if graph.revision != expected {
            return Err(GraphError::Conflict(format!("Initiative changed from revision {expected} to {}. Refresh before applying this action.", graph.revision)));
        }
        if graph.status != "active" {
            return Err("Initiative is archived.".into());
        }
        Ok(graph)
    }
}
