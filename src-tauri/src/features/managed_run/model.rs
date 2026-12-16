use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum RunPhase {
    Shape,
    Spec,
    Tickets,
}

impl RunPhase {
    pub(super) const ORDER: [Self; 3] = [Self::Shape, Self::Spec, Self::Tickets];
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Ticket {
    pub id: String,
    pub title: String,
    pub dependencies: Vec<String>,
    pub behavior: String,
    pub acceptance_criteria: Vec<String>,
    pub test_seams: Vec<String>,
    pub verification_guidance: Vec<String>,
    pub context_notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(
    tag = "phase",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum RunArtifact {
    Shape {
        markdown: String,
        conversation_revision: u32,
        documentation_revision: String,
    },
    Spec {
        markdown: String,
    },
    Tickets {
        markdown: String,
        tickets: Vec<Ticket>,
    },
}

impl RunArtifact {
    pub fn phase(&self) -> RunPhase {
        match self {
            Self::Shape { .. } => RunPhase::Shape,
            Self::Spec { .. } => RunPhase::Spec,
            Self::Tickets { .. } => RunPhase::Tickets,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum RunCommand {
    Create {
        initiative_id: String,
        node_id: String,
        title: String,
    },
    Edit {
        run_id: String,
        expected_revision: u32,
        artifact: RunArtifact,
    },
    Approve {
        run_id: String,
        expected_revision: u32,
        phase: RunPhase,
        artifact_revision: u32,
        #[serde(default)]
        test_seams_confirmed: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactRevision {
    pub revision: u32,
    pub upstream: Vec<RunApproval>,
    pub artifact: RunArtifact,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunApproval {
    pub phase: RunPhase,
    pub artifact_revision: u32,
    pub test_seams_confirmed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManagedRun {
    pub id: String,
    pub initiative_id: String,
    pub node_id: String,
    pub title: String,
    pub revision: u32,
    pub artifacts: Vec<ArtifactRevision>,
    pub approvals: Vec<RunApproval>,
}

#[derive(Debug, Serialize, Type)]
#[serde(tag = "code", content = "message", rename_all = "camelCase")]
pub enum RunError {
    Rejected(String),
    Conflict(String),
    Storage(String),
}

impl ManagedRun {
    /// Resolve the exact approved artifacts used to construct execution prompts.
    pub(crate) fn approved_artifact(&self, phase: RunPhase) -> Option<&RunArtifact> {
        let approval = self
            .approvals
            .iter()
            .find(|approval| approval.phase == phase)?;
        self.artifacts
            .iter()
            .find(|entry| {
                entry.revision == approval.artifact_revision && entry.artifact.phase() == phase
            })
            .map(|entry| &entry.artifact)
    }
}
