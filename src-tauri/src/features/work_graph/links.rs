//! A graph keeps only opaque, durable session keys. Never resolve a link by its
//! original numeric ID, label, or process: all of those can be reused.
use super::{GraphNode, Initiative};
use crate::features::sessions::SessionSummary;
use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LinkedSessionState {
    Running,
    Stopped,
    Missing,
}

#[derive(Clone, Debug, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkedSession {
    pub session_id: Option<u32>,
    pub session_key: String,
    pub label: String,
    pub role: String,
    pub state: LinkedSessionState,
}

impl Initiative {
    pub(super) fn link_session(
        &mut self,
        node_id: &str,
        session_id: u32,
        session_key: &str,
        sessions: &[SessionSummary],
        now: &str,
    ) -> Result<(), String> {
        let node = self
            .nodes
            .iter_mut()
            .find(|n| n.id == node_id)
            .ok_or("Node not found.")?;
        let session = sessions
            .iter()
            .find(|s| s.id == session_id && s.session_key == session_key)
            .ok_or("Named session not found.")?;
        let keys = node.data.session_keys.get_or_insert_with(Vec::new);
        if keys.contains(&session.session_key) {
            return Err("Session already linked to this node.".into());
        }
        keys.push(session.session_key.clone());
        node.touch(now)
    }
}

impl GraphNode {
    pub(super) fn linked_sessions(&self, sessions: &[SessionSummary]) -> Vec<LinkedSession> {
        self.data
            .session_keys
            .iter()
            .flatten()
            .map(|key| {
                let session = sessions.iter().find(|s| &s.session_key == key);
                LinkedSession {
                    session_key: key.clone(),
                    session_id: session.map(|s| s.id),
                    label: session
                        .map_or_else(|| "Unavailable session".into(), |s| s.label.clone()),
                    role: "contributor".into(),
                    state: match session {
                        Some(s) if s.is_running => LinkedSessionState::Running,
                        Some(_) => LinkedSessionState::Stopped,
                        None => LinkedSessionState::Missing,
                    },
                }
            })
            .collect()
    }
}
