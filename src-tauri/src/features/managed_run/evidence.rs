use super::RunError;
use crate::features::{git_status, sessions::Session, workspace::Workspace};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Sources {
    root: PathBuf,
    process: Option<u32>,
    conversation: Vec<u8>,
    documentation: git_status::ShapeDocumentation,
}

#[derive(Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ShapeEvidence {
    pub conversation_revision: u32,
    pub documentation_revision: String,
    conversation: String,
    documentation: String,
}

pub(crate) struct Capture {
    pub session_key: String,
    pub workspace_id: u32,
    sources: Sources,
    pub review: ShapeEvidence,
}

impl Capture {
    pub fn read(
        sessions: &Session,
        workspace: &Workspace,
        workspace_id: u32,
        session_key: &str,
    ) -> Result<Sources, RunError> {
        let root = workspace
            .resolve(workspace_id, "")
            .map_err(|_| RunError::Rejected("Select the Shape repository again.".into()))?;
        let (directory, process, conversation) = sessions
            .shape_transcript(session_key)
            .map_err(|_| RunError::Rejected("The linked Shape session is unavailable.".into()))?;
        if !std::fs::canonicalize(directory).is_ok_and(|path| path == root)
            || conversation.is_empty()
        {
            return Err(RunError::Rejected(
                "The linked session must have output and start in the selected repository root."
                    .into(),
            ));
        }
        let documentation = git_status::shape_documentation(&root).ok_or_else(|| {
            RunError::Rejected("Unable to review the repository documentation.".into())
        })?;
        Ok(Sources {
            root,
            process,
            conversation,
            documentation,
        })
    }

    pub fn new(session_key: String, workspace_id: u32, sources: Sources) -> Result<Self, RunError> {
        use sha2::{Digest, Sha256};
        let conversation = Sha256::digest(&sources.conversation);
        let conversation_revision =
            u32::from_le_bytes(conversation[..4].try_into().unwrap()).max(1);
        let mut hash = Sha256::new();
        for part in [
            session_key.as_bytes(),
            sources.root.as_os_str().as_encoded_bytes(),
            conversation.as_slice(),
            &sources.documentation.preview,
        ] {
            hash.update(part.len().to_le_bytes());
            hash.update(part);
        }
        let documentation_revision = hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let review = ShapeEvidence {
            conversation_revision,
            documentation_revision,
            conversation: String::from_utf8_lossy(&sources.conversation).into_owned(),
            documentation: String::from_utf8_lossy(&sources.documentation.preview).into_owned(),
        };
        Ok(Self {
            session_key,
            workspace_id,
            sources,
            review,
        })
    }

    pub fn documentation(&self) -> &git_status::ShapeDocumentation {
        &self.sources.documentation
    }

    pub fn verify(
        &self,
        sessions: &Session,
        workspace: &Workspace,
        conversation_revision: u32,
        documentation_revision: &str,
    ) -> Result<(), RunError> {
        if self.review.conversation_revision != conversation_revision
            || self.review.documentation_revision != documentation_revision
            || Self::read(sessions, workspace, self.workspace_id, &self.session_key)?
                != self.sources
        {
            return Err(RunError::Conflict(
                "Shape evidence changed. Capture and review it again.".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_binds_each_source_and_survives_process_exit() {
        let source = Sources {
            root: PathBuf::from("repository"),
            process: Some(1),
            conversation: b"answer".to_vec(),
            documentation: git_status::ShapeDocumentation::fixture(b"decision"),
        };
        let review = |key: &str, sources| Capture::new(key.into(), 1, sources).unwrap().review;
        let original = review("session", source.clone());
        for changed in [
            Sources {
                conversation: b"edited answer".to_vec(),
                ..source.clone()
            },
            Sources {
                documentation: git_status::ShapeDocumentation::fixture(b"edited decision"),
                ..source.clone()
            },
            Sources {
                root: PathBuf::from("other"),
                ..source.clone()
            },
        ] {
            assert_ne!(
                original.documentation_revision,
                review("session", changed).documentation_revision
            );
        }
        assert_ne!(
            original.documentation_revision,
            review("other", source.clone()).documentation_revision
        );
        assert_eq!(
            original.documentation_revision,
            review(
                "session",
                Sources {
                    process: None,
                    ..source
                }
            )
            .documentation_revision
        );
    }
}
