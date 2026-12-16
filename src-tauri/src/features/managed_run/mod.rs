pub(crate) mod evidence;
mod model;
pub use model::*;

use crate::infrastructure::json_file;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    runs: Vec<ManagedRun>,
}

pub struct ManagedRuns {
    path: PathBuf,
    document: Document,
}

fn rejected(message: &str) -> RunError {
    RunError::Rejected(message.into())
}

impl ManagedRuns {
    pub fn open(profile: &Path) -> Result<Self, RunError> {
        let path = profile.join("managed-runs.json");
        let document = json_file::read::<Document>(&path)
            .map_err(|_| RunError::Storage("Unable to read Managed Runs.".into()))?
            .unwrap_or(Document {
                version: 1,
                runs: Vec::new(),
            });
        if document.version != 1 {
            return Err(RunError::Storage("Unsupported Managed Run version.".into()));
        }
        for (index, run) in document.runs.iter().enumerate() {
            if run.id != format!("run-{}", index + 1) || !run.valid() {
                return Err(RunError::Storage("Invalid Managed Run document.".into()));
            }
        }
        Ok(Self { path, document })
    }

    pub fn list(&self) -> &[ManagedRun] {
        &self.document.runs
    }

    pub fn dispatch(&mut self, command: RunCommand) -> Result<ManagedRun, RunError> {
        let mut candidate = self.document.clone();
        let run = match command {
            RunCommand::Create {
                initiative_id,
                node_id,
                title,
            } => {
                if [&initiative_id, &node_id, &title]
                    .iter()
                    .any(|s| !valid_text(s, 4096))
                {
                    return Err(rejected("Initiative, node, and title are required."));
                }
                if candidate
                    .runs
                    .iter()
                    .any(|run| run.initiative_id == initiative_id && run.node_id == node_id)
                {
                    return Err(rejected("This node already has a Managed Run."));
                }
                let run = ManagedRun {
                    id: format!("run-{}", candidate.runs.len() + 1),
                    initiative_id,
                    node_id,
                    title,
                    revision: 1,
                    artifacts: Vec::new(),
                    approvals: Vec::new(),
                };
                candidate.runs.push(run.clone());
                run
            }
            RunCommand::Edit {
                run_id,
                expected_revision,
                artifact,
            } => {
                let run = candidate.edit(&run_id, expected_revision)?;
                run.edit(artifact)?;
                run.clone()
            }
            RunCommand::Approve {
                run_id,
                expected_revision,
                phase,
                artifact_revision,
                test_seams_confirmed,
            } => {
                let run = candidate.edit(&run_id, expected_revision)?;
                run.approve(phase, artifact_revision, test_seams_confirmed)?;
                run.clone()
            }
        };
        json_file::replace(&self.path, &candidate)
            .map_err(|_| RunError::Storage("Unable to save Managed Runs.".into()))?;
        self.document = candidate;
        Ok(run)
    }
}

impl Document {
    fn edit(&mut self, id: &str, expected: u32) -> Result<&mut ManagedRun, RunError> {
        let run = self
            .runs
            .iter_mut()
            .find(|run| run.id == id)
            .ok_or_else(|| rejected("Managed Run not found."))?;
        if run.revision != expected {
            return Err(RunError::Conflict(
                "Managed Run changed. Refresh before editing.".into(),
            ));
        }
        Ok(run)
    }
}

impl ManagedRun {
    fn upstream(&self, phase: RunPhase) -> Result<&[RunApproval], RunError> {
        let index = RunPhase::ORDER
            .iter()
            .take_while(|item| **item != phase)
            .count();
        self.approvals
            .get(..index)
            .ok_or_else(|| rejected("Approve the preceding phase first."))
    }

    fn edit(&mut self, artifact: RunArtifact) -> Result<(), RunError> {
        let phase = artifact.phase();
        let upstream = self.upstream(phase)?.to_vec();
        if !artifact.valid() {
            return Err(rejected(
                "Artifact is incomplete or contains invalid ticket dependencies.",
            ));
        }
        let revision = self.next_revision()?;
        self.approvals.truncate(upstream.len());
        self.artifacts.push(ArtifactRevision {
            revision,
            upstream,
            artifact,
        });
        self.revision = revision;
        Ok(())
    }

    fn approve(
        &mut self,
        phase: RunPhase,
        artifact_revision: u32,
        test_seams_confirmed: bool,
    ) -> Result<(), RunError> {
        let upstream = self.upstream(phase)?;
        if self.approvals.len() != upstream.len() {
            return Err(rejected("This phase already has an approval."));
        }
        if phase == RunPhase::Spec && !test_seams_confirmed {
            return Err(rejected("Confirm the Spec test seams before approval."));
        }
        let latest = self
            .artifacts
            .iter()
            .rev()
            .find(|item| item.artifact.phase() == phase)
            .ok_or_else(|| rejected("Save an artifact before approval."))?;
        if latest.revision != artifact_revision || latest.upstream != upstream {
            return Err(RunError::Conflict(
                "The artifact or its upstream approval has changed.".into(),
            ));
        }
        self.revision = self.next_revision()?;
        self.approvals.push(RunApproval {
            phase,
            artifact_revision,
            test_seams_confirmed: phase == RunPhase::Spec,
        });
        Ok(())
    }

    fn next_revision(&self) -> Result<u32, RunError> {
        self.revision
            .checked_add(1)
            .ok_or_else(|| rejected("Managed Run revision exhausted."))
    }

    fn valid(&self) -> bool {
        self.revision != 0
            && self.artifacts.iter().all(|item| {
                item.revision > 1 && item.revision <= self.revision && item.artifact.valid()
            })
            && self
                .artifacts
                .windows(2)
                .all(|pair| pair[0].revision < pair[1].revision)
            && self.approvals.len() <= RunPhase::ORDER.len()
            && self.approvals.iter().enumerate().all(|(index, approval)| {
                approval.phase == RunPhase::ORDER[index]
                    && approval.test_seams_confirmed == (approval.phase == RunPhase::Spec)
                    && self
                        .artifacts
                        .iter()
                        .rev()
                        .find(|item| item.artifact.phase() == approval.phase)
                        .is_some_and(|item| {
                            item.revision == approval.artifact_revision
                                && item.upstream == self.approvals[..index]
                        })
            })
    }
}

fn valid_text(value: &str, max_bytes: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max_bytes
}

impl RunArtifact {
    fn valid(&self) -> bool {
        let markdown = match self {
            Self::Shape {
                markdown,
                conversation_revision,
                documentation_revision,
            } => {
                if *conversation_revision == 0 || !valid_text(documentation_revision, 4096) {
                    return false;
                }
                markdown
            }
            Self::Spec { markdown } => markdown,
            Self::Tickets { markdown, tickets } => {
                if !valid_tickets(tickets) {
                    return false;
                }
                markdown
            }
        };
        valid_text(markdown, 1024 * 1024)
    }
}

fn valid_tickets(tickets: &[Ticket]) -> bool {
    if tickets.is_empty() || tickets.len() > 256 {
        return false;
    }
    let mut unresolved = BTreeMap::new();
    for ticket in tickets {
        if ![&ticket.id, &ticket.title, &ticket.behavior]
            .iter()
            .all(|value| valid_text(value, 4096))
            || [
                &ticket.acceptance_criteria,
                &ticket.test_seams,
                &ticket.verification_guidance,
                &ticket.context_notes,
            ]
            .iter()
            .any(|items| {
                items.is_empty()
                    || items.len() > 128
                    || items.iter().any(|item| !valid_text(item, 4096))
            })
            || ticket.dependencies.len() >= tickets.len()
        {
            return false;
        }
        let dependencies: BTreeSet<_> = ticket.dependencies.iter().map(String::as_str).collect();
        if dependencies.len() != ticket.dependencies.len()
            || unresolved
                .insert(ticket.id.as_str(), dependencies)
                .is_some()
        {
            return false;
        }
    }
    let mut resolved = BTreeSet::new();
    while !unresolved.is_empty() {
        let previous_count = unresolved.len();
        unresolved.retain(|id, dependencies| {
            if dependencies.is_subset(&resolved) {
                resolved.insert(*id);
                false
            } else {
                true
            }
        });
        if unresolved.len() == previous_count {
            return false;
        }
    }
    true
}

pub(crate) mod execution;
pub(crate) mod runner;
#[cfg(test)]
mod tests;
mod worker_evidence;
