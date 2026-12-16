use super::{ManagedRun, RunArtifact, RunError, RunPhase, Ticket};
use crate::infrastructure::json_file;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Interrupted,
}

#[derive(Clone, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input_tokens: u32,
    pub output_tokens: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WorkerRole {
    Implement,
    Verify,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionConfig {
    pub repository: String,
    pub worktree: String,
    pub base_revision: String,
    pub provider: String,
}

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    pub id: u32,
    pub ticket_id: String,
    pub role: WorkerRole,
    pub status: Status,
    pub usage: Usage,
}

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Execution {
    pub run_id: String,
    pub approved_revision: u32,
    pub config: ExecutionConfig,
    pub status: Status,
    pub tickets: Vec<Ticket>,
    pub attempts: Vec<Attempt>,
    pub usage: Usage,
}

pub struct WorkItem {
    pub attempt_id: u32,
    pub role: WorkerRole,
    pub ticket: Ticket,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    version: u32,
    executions: Vec<Execution>,
}

pub struct ExecutionStore {
    path: PathBuf,
    executions: Vec<Execution>,
}

fn reject(message: &str) -> RunError {
    RunError::Rejected(message.into())
}

impl ExecutionStore {
    pub fn open(profile: &Path) -> Result<Self, RunError> {
        let path = profile.join("managed-executions.json");
        let journal: Option<Journal> = json_file::read(&path)
            .map_err(|_| RunError::Storage("Unable to read execution journal.".into()))?;
        let mut executions = match journal {
            Some(Journal {
                version: 1,
                executions,
            }) => executions,
            Some(_) => {
                return Err(RunError::Storage(
                    "Unsupported execution journal version.".into(),
                ))
            }
            None => Vec::new(),
        };
        let mut changed = false;
        for execution in &mut executions {
            if matches!(execution.status, Status::Queued | Status::Running) {
                execution.status = Status::Interrupted;
                for attempt in &mut execution.attempts {
                    if attempt.status == Status::Running {
                        attempt.status = Status::Interrupted;
                    }
                }
                changed = true;
            }
        }
        let mut store = Self {
            path,
            executions: Vec::new(),
        };
        if changed {
            store.commit(executions)?;
        } else {
            store.executions = executions;
        }
        Ok(store)
    }

    pub fn list(&self) -> &[Execution] {
        &self.executions
    }

    pub fn queue(
        &mut self,
        run: &ManagedRun,
        revision: u32,
        config: ExecutionConfig,
    ) -> Result<Execution, RunError> {
        if self.executions.iter().any(|item| item.run_id == run.id) {
            return Err(reject("This run already has an execution."));
        }
        let Some(approval) = run.approvals.last().filter(|approval| {
            approval.phase == RunPhase::Tickets && approval.artifact_revision == revision
        }) else {
            return Err(reject(
                "Approve the exact Tickets revision before execution.",
            ));
        };
        let tickets = run
            .artifacts
            .iter()
            .find_map(|entry| match &entry.artifact {
                RunArtifact::Tickets { tickets, .. }
                    if entry.revision == approval.artifact_revision =>
                {
                    Some(tickets)
                }
                _ => None,
            })
            .ok_or_else(|| reject("Approved tickets unavailable."))?;
        let execution = Execution {
            run_id: run.id.clone(),
            approved_revision: revision,
            config,
            status: Status::Queued,
            tickets: tickets.clone(),
            attempts: Vec::new(),
            usage: Usage::default(),
        };
        let mut candidate = self.executions.clone();
        candidate.push(execution.clone());
        self.commit(candidate)?;
        Ok(execution)
    }

    pub fn next(&mut self, run_id: &str) -> Result<Option<WorkItem>, RunError> {
        if self
            .executions
            .iter()
            .any(|item| item.status == Status::Running)
        {
            return Ok(None);
        }
        let mut candidate = self.executions.clone();
        let execution = item(&mut candidate, run_id)?;
        if execution.status != Status::Queued {
            return Ok(None);
        }
        let complete = |id: &str| {
            execution.attempts.iter().any(|attempt| {
                attempt.ticket_id == id
                    && attempt.role == WorkerRole::Verify
                    && attempt.status == Status::Succeeded
            })
        };
        let ticket = execution
            .tickets
            .iter()
            .find(|ticket| {
                !complete(&ticket.id)
                    && ticket
                        .dependencies
                        .iter()
                        .all(|dependency| complete(dependency))
            })
            .cloned()
            .ok_or_else(|| reject("No executable ticket."))?;
        let attempt_id = u32::try_from(execution.attempts.len())
            .ok()
            .and_then(|count| count.checked_add(1))
            .ok_or_else(|| reject("Attempt limit reached."))?;
        let latest = execution
            .attempts
            .iter()
            .rev()
            .find(|attempt| attempt.ticket_id == ticket.id);
        let role = match latest {
            Some(attempt)
                if (attempt.role == WorkerRole::Implement
                    && attempt.status == Status::Succeeded)
                    || (attempt.role == WorkerRole::Verify
                        && matches!(attempt.status, Status::Interrupted | Status::Cancelled)) =>
            {
                WorkerRole::Verify
            }
            _ => WorkerRole::Implement,
        };
        execution.attempts.push(Attempt {
            role,
            id: attempt_id,
            ticket_id: ticket.id.clone(),
            status: Status::Running,
            usage: Usage::default(),
        });
        execution.status = Status::Running;
        self.commit(candidate)?;
        Ok(Some(WorkItem {
            attempt_id,
            role,
            ticket,
        }))
    }

    pub fn finish(
        &mut self,
        run_id: &str,
        attempt_id: u32,
        status: Status,
        usage: Usage,
    ) -> Result<Execution, RunError> {
        if !matches!(
            status,
            Status::Succeeded | Status::Failed | Status::Cancelled | Status::Interrupted
        ) {
            return Err(reject("Invalid worker outcome."));
        }
        self.update(run_id, |execution| {
            let attempt = execution
                .attempts
                .last_mut()
                .filter(|attempt| attempt.id == attempt_id && attempt.status == Status::Running)
                .ok_or_else(|| reject("Worker attempt is no longer active."))?;
            attempt.status = status;
            execution.usage.input_tokens = execution
                .usage
                .input_tokens
                .saturating_add(usage.input_tokens);
            execution.usage.output_tokens = execution
                .usage
                .output_tokens
                .saturating_add(usage.output_tokens);
            attempt.usage = usage;
            execution.status = if status == Status::Succeeded
                && !execution.tickets.iter().all(|ticket| {
                    execution.attempts.iter().any(|attempt| {
                        attempt.ticket_id == ticket.id
                            && attempt.role == WorkerRole::Verify
                            && attempt.status == Status::Succeeded
                    })
                }) {
                Status::Queued
            } else {
                status
            };
            Ok(())
        })
    }

    // Running attempts become cancelled only after the worker scope exits.
    pub fn cancel(&mut self, run_id: &str) -> Result<Execution, RunError> {
        self.update(run_id, |item| {
            if item.status != Status::Queued {
                return Err(reject("Only a queued execution can be directly cancelled."));
            }
            item.status = Status::Cancelled;
            Ok(())
        })
    }

    pub fn retry(&mut self, run_id: &str, approved_revision: u32) -> Result<Execution, RunError> {
        self.update(run_id, |item| {
            if approved_revision != item.approved_revision
                || !matches!(
                    item.status,
                    Status::Failed | Status::Cancelled | Status::Interrupted
                )
            {
                return Err(reject(
                    "Only an incomplete execution with unchanged approvals can be retried.",
                ));
            }
            item.status = Status::Queued;
            Ok(())
        })
    }

    fn update(
        &mut self,
        run_id: &str,
        change: impl FnOnce(&mut Execution) -> Result<(), RunError>,
    ) -> Result<Execution, RunError> {
        let mut candidate = self.executions.clone();
        let execution = item(&mut candidate, run_id)?;
        change(execution)?;
        let result = execution.clone();
        self.commit(candidate)?;
        Ok(result)
    }

    fn commit(&mut self, candidate: Vec<Execution>) -> Result<(), RunError> {
        #[derive(Serialize)]
        struct Snapshot<'a> {
            version: u32,
            executions: &'a [Execution],
        }
        json_file::replace(
            &self.path,
            &Snapshot {
                version: 1,
                executions: &candidate,
            },
        )
        .map_err(|_| RunError::Storage("Unable to save execution journal.".into()))?;
        self.executions = candidate;
        Ok(())
    }
}

fn item<'a>(executions: &'a mut [Execution], id: &str) -> Result<&'a mut Execution, RunError> {
    executions
        .iter_mut()
        .find(|entry| entry.run_id == id)
        .ok_or_else(|| reject("Execution not found."))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::features::managed_run::{ArtifactRevision, RunApproval};

    pub(in super::super) fn run() -> ManagedRun {
        let ticket = |id: &str, dependencies: Vec<String>| Ticket {
            id: id.into(),
            title: id.into(),
            dependencies,
            behavior: "Implement".into(),
            acceptance_criteria: vec![],
            test_seams: vec![],
            verification_guidance: vec![],
            context_notes: vec![],
        };
        ManagedRun {
            id: "run-1".into(),
            initiative_id: "initiative".into(),
            node_id: "node".into(),
            title: "Run".into(),
            revision: 8,
            artifacts: vec![ArtifactRevision {
                revision: 7,
                upstream: vec![],
                artifact: RunArtifact::Tickets {
                    markdown: "Tickets".into(),
                    tickets: vec![
                        ticket("dependent", vec!["first".into()]),
                        ticket("first", vec![]),
                    ],
                },
            }],
            approvals: vec![RunApproval {
                phase: RunPhase::Tickets,
                artifact_revision: 7,
                test_seams_confirmed: false,
            }],
        }
    }

    #[test]
    fn verifies_dependencies_and_recovers_without_restarting_attempts() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ExecutionStore::open(dir.path()).unwrap();
        let config = ExecutionConfig {
            repository: "repo".into(),
            worktree: "owned".into(),
            base_revision: "base".into(),
            provider: "fixture".into(),
        };
        assert!(store.queue(&run(), 6, config.clone()).is_err());
        store.queue(&run(), 7, config).unwrap();
        let task = store.next("run-1").unwrap().unwrap();
        assert!(task.role == WorkerRole::Implement);
        assert_eq!(task.ticket.id, "first");
        assert!(store.next("run-1").unwrap().is_none());
        store
            .finish(
                "run-1",
                task.attempt_id,
                Status::Succeeded,
                Usage {
                    input_tokens: 12,
                    output_tokens: 2,
                },
            )
            .unwrap();
        let task = store.next("run-1").unwrap().unwrap();
        assert!(task.role == WorkerRole::Verify);
        drop(store);

        let mut store = ExecutionStore::open(dir.path()).unwrap();
        assert!(store.list()[0].status == Status::Interrupted);
        assert!(store.list()[0].attempts[1].status == Status::Interrupted);
        assert!(store.next("run-1").unwrap().is_none());
        assert!(store.retry("run-1", 6).is_err());
        store.retry("run-1", 7).unwrap();
        let retry = store.next("run-1").unwrap().unwrap();
        assert!(retry.role == WorkerRole::Verify);
        assert_ne!(retry.attempt_id, task.attempt_id);
        assert!(store
            .finish(
                "run-1",
                task.attempt_id,
                Status::Succeeded,
                Usage::default()
            )
            .is_err());
        store
            .finish(
                "run-1",
                retry.attempt_id,
                Status::Succeeded,
                Usage::default(),
            )
            .unwrap();
        let dependent = store.next("run-1").unwrap().unwrap();
        assert_eq!(dependent.ticket.id, "dependent");
        assert_eq!(store.list()[0].usage.input_tokens, 12);
    }
}
