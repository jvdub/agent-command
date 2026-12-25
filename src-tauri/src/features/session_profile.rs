use super::LaunchRequest;
use crate::features::harnesses::HarnessId;
use crate::infrastructure::history_protection::HistoryProtection;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};

const VERSION: u32 = 1;
const MAX_DOCUMENT_BYTES: u64 = 64 * 1024 * 1024;
pub const HISTORY_BUDGET: usize = 16 * 1024 * 1024;

pub struct Store {
    directory: PathBuf,
    profile_lock: File,
    protection_enabled: bool,
    previous_history: BTreeMap<u32, String>,
}

#[derive(Default)]
pub struct ProfileSnapshot {
    pub preferences: ProfilePreferences,
    pub sessions: Vec<SavedSession>,
}

#[derive(Clone, Default, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ProfilePreferences {
    pub selected_session_id: Option<u32>,
    pub theme: ProfileTheme,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub harness_overrides: BTreeMap<HarnessId, PathBuf>,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ProfileTheme {
    #[default]
    System,
    Light,
    Dark,
}

pub struct SavedSession {
    pub metadata: SessionMetadata,
    pub history: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMetadata {
    pub id: u32,
    pub key: Option<super::SessionKey>,
    pub label: String,
    pub launch: LaunchRequest,
    pub exit_code: Option<u32>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Document {
    schema_version: u32,
    preferences: ProfilePreferences,
    sessions: Vec<ProtectedSession>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProtectedSession {
    #[serde(flatten)]
    metadata: SessionMetadata,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    protected_history: Option<String>,
}

impl Drop for Store {
    fn drop(&mut self) {
        // A concurrent fork can briefly inherit the open file description on Linux.
        let _ = self.profile_lock.unlock();
    }
}

impl Store {
    pub fn open(directory: PathBuf, protection_enabled: bool) -> io::Result<Self> {
        let profile_lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("profile.lock"))?;
        profile_lock.try_lock().map_err(io::Error::other)?;
        Ok(Self {
            directory,
            profile_lock,
            protection_enabled,
            previous_history: BTreeMap::new(),
        })
    }

    pub fn load(&mut self) -> io::Result<ProfileSnapshot> {
        let file = match File::open(self.directory.join("sessions.json")) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(ProfileSnapshot::default());
            }
            Err(error) => return Err(error),
        };
        if file.metadata()?.len() > MAX_DOCUMENT_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Session profile exceeds its size limit",
            ));
        }
        let document: Document =
            serde_json::from_reader(BufReader::new(file).take(MAX_DOCUMENT_BYTES + 1))?;
        if document.schema_version != VERSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Unsupported session profile version",
            ));
        }
        self.previous_history = protected_history(&document.sessions);
        let protection = (self.protection_enabled
            && document
                .sessions
                .iter()
                .any(|record| record.protected_history.is_some()))
        .then(|| HistoryProtection::open(&self.directory, false))
        .flatten();
        let sessions = document
            .sessions
            .into_iter()
            .map(|record| {
                let history = protection
                    .as_ref()
                    .zip(record.protected_history.as_deref())
                    .and_then(|(protector, encrypted)| {
                        protector.unprotect(record.metadata.id, &STANDARD.decode(encrypted).ok()?)
                    })
                    .unwrap_or_default();
                SavedSession {
                    metadata: record.metadata,
                    history,
                }
            })
            .collect();
        Ok(ProfileSnapshot {
            preferences: document.preferences,
            sessions,
        })
    }

    pub fn save(&mut self, snapshot: ProfileSnapshot) -> io::Result<()> {
        let reserved: usize = snapshot
            .sessions
            .iter()
            .filter_map(|record| self.previous_history.get(&record.metadata.id))
            .map(String::len)
            .sum();
        let protection = (self.protection_enabled
            && snapshot
                .sessions
                .iter()
                .any(|record| !record.history.is_empty()))
        // If retained ciphertext exists, a missing key may indicate a temporary keyring change.
        .then(|| HistoryProtection::open(&self.directory, reserved == 0))
        .flatten();
        let mut remaining = HISTORY_BUDGET - reserved;
        let sessions = snapshot
            .sessions
            .into_iter()
            .map(|record| {
                let previous = self.previous_history.get(&record.metadata.id);
                let available = remaining + previous.map_or(0, String::len);
                let protected_history = protection
                    .as_ref()
                    .and_then(|protector| {
                        if record.history.is_empty() {
                            return None;
                        }
                        let protected = protector.protect(record.metadata.id, &record.history)?;
                        Some(STANDARD.encode(protected))
                    })
                    .filter(|ciphertext| ciphertext.len() <= available)
                    .or_else(|| previous.cloned());
                remaining = available - protected_history.as_ref().map_or(0, String::len);
                ProtectedSession {
                    metadata: record.metadata,
                    protected_history,
                }
            })
            .collect();
        let document = Document {
            schema_version: VERSION,
            preferences: snapshot.preferences,
            sessions,
        };
        replace_profile(&self.directory, |file| {
            serde_json::to_writer(file, &document).map_err(io::Error::from)
        })?;
        self.previous_history = protected_history(&document.sessions);
        Ok(())
    }
}

fn protected_history(sessions: &[ProtectedSession]) -> BTreeMap<u32, String> {
    let mut remaining = HISTORY_BUDGET;
    sessions
        .iter()
        .filter_map(|record| {
            let history = record.protected_history.as_ref()?;
            if history.len() > remaining {
                return None;
            }
            remaining -= history.len();
            Some((record.metadata.id, history.clone()))
        })
        .collect()
}

fn replace_profile(
    directory: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    write(temporary.as_file_mut())?;
    if temporary.as_file().metadata()?.len() > MAX_DOCUMENT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Session profile exceeds its size limit",
        ));
    }
    temporary.as_file().sync_all()?;
    temporary.persist(directory.join("sessions.json"))?;
    #[cfg(target_os = "linux")]
    File::open(directory)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    const MARKER: &[u8] = b"private-terminal-output-marker";

    fn snapshot() -> ProfileSnapshot {
        ProfileSnapshot {
            preferences: ProfilePreferences {
                selected_session_id: Some(7),
                theme: ProfileTheme::Dark,
                ..ProfilePreferences::default()
            },
            sessions: vec![SavedSession {
                metadata: SessionMetadata {
                    id: 7,
                    key: Some([7; 16]),
                    label: "Project shell".into(),
                    launch: LaunchRequest {
                        model: None,
                        gateway: None,
                        harness: None,
                        agent: true,
                        program: "shell".into(),
                        args: vec!["-i".into()],
                        directory: std::env::temp_dir().to_string_lossy().into(),
                        cols: 80,
                        rows: 24,
                    },
                    exit_code: Some(19),
                },
                history: MARKER.into(),
            }],
        }
    }

    #[test]
    fn assigns_legacy_identity_once_and_rejects_ambiguous_keys() {
        use super::super::Session;

        let dir = tempfile::tempdir().unwrap();
        let mut legacy = snapshot();
        legacy.sessions[0].metadata.key = None;
        Store::open(dir.path().into(), false)
            .unwrap()
            .save(legacy)
            .unwrap();
        let sessions = Session::default();
        sessions.open_profile(dir.path().into(), false).unwrap();
        let key = sessions.named_sessions().unwrap()[0].session_key.clone();
        sessions.persist_profile().unwrap();
        drop(sessions);

        let restored = Session::default();
        restored.open_profile(dir.path().into(), false).unwrap();
        assert_eq!(restored.named_sessions().unwrap()[0].session_key, key);
        drop(restored);

        let mut ambiguous = snapshot();
        let mut second = snapshot().sessions.remove(0);
        second.metadata.id = 8;
        ambiguous.sessions.push(second);
        Store::open(dir.path().into(), false)
            .unwrap()
            .save(ambiguous)
            .unwrap();
        assert!(Session::default()
            .open_profile(dir.path().into(), false)
            .is_err());
    }

    #[test]
    fn unavailable_protection_omits_history_but_keeps_metadata() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(directory.path().into(), false).unwrap();
        assert!(Store::open(directory.path().into(), false).is_err());
        store.save(snapshot()).unwrap();
        let text = fs::read_to_string(directory.path().join("sessions.json")).unwrap();
        assert!(!text.contains("protectedHistory"));
        assert!(!text.contains(std::str::from_utf8(MARKER).unwrap()));
        let restored = store.load().unwrap();
        assert_eq!(restored.preferences.selected_session_id, Some(7));
        assert!(matches!(restored.preferences.theme, ProfileTheme::Dark));
        assert_eq!(restored.sessions[0].metadata.exit_code, Some(19));
        assert!(restored.sessions[0].history.is_empty());
        let launch = &restored.sessions[0].metadata.launch;
        assert!(launch.agent);
        let mut legacy = serde_json::to_value(launch).unwrap();
        legacy.as_object_mut().unwrap().remove("agent");
        assert!(
            !serde_json::from_value::<LaunchRequest>(legacy)
                .unwrap()
                .agent
        );
    }

    #[test]
    fn interrupted_write_keeps_previous_complete_document() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(directory.path().into(), false).unwrap();
        store.save(snapshot()).unwrap();
        let interrupted = replace_profile(directory.path(), |file| {
            file.write_all(b"{\"truncated\":")?;
            Err(io::Error::other("simulated interruption"))
        });
        assert!(interrupted.is_err());
        assert_eq!(
            store.load().unwrap().preferences.selected_session_id,
            Some(7)
        );
    }

    #[test]
    #[cfg_attr(
        target_os = "linux",
        ignore = "requires an unlocked Secret Service keyring"
    )]
    fn native_protection_restores_ciphertext_and_rejects_tampering() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(directory.path().into(), true).unwrap();
        store.save(snapshot()).unwrap();
        let target = directory.path().join("sessions.json");
        let text = fs::read_to_string(&target).unwrap();
        assert!(!text.contains(std::str::from_utf8(MARKER).unwrap()));
        let mut document: Document = serde_json::from_str(&text).unwrap();
        let ciphertext = document.sessions[0]
            .protected_history
            .as_ref()
            .expect("protected history");
        assert_eq!(store.load().unwrap().sessions[0].history, MARKER);
        let mut invalid = STANDARD.decode(ciphertext).unwrap();
        invalid[0] ^= 1;
        document.sessions[0].protected_history = Some(STANDARD.encode(invalid));
        fs::write(target, serde_json::to_vec(&document).unwrap()).unwrap();
        assert!(store.load().unwrap().sessions[0].history.is_empty());
    }

    #[test]
    #[cfg_attr(
        target_os = "linux",
        ignore = "requires an unlocked Secret Service keyring"
    )]
    fn unavailable_save_retains_old_ciphertext_and_never_adds_plaintext() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("sessions.json");
        let mut available = Store::open(directory.path().into(), true).unwrap();
        available.save(snapshot()).unwrap();
        drop(available);

        let mut unavailable = Store::open(directory.path().into(), false).unwrap();
        let mut restored = unavailable.load().unwrap();
        assert!(restored.sessions[0].history.is_empty());
        restored.preferences.theme = ProfileTheme::Light;
        restored.sessions[0].history = b"unprotected-replacement".to_vec();
        unavailable.save(restored).unwrap();
        assert!(!fs::read_to_string(target)
            .unwrap()
            .contains("unprotected-replacement"));
        drop(unavailable);

        let restored = Store::open(directory.path().into(), true)
            .unwrap()
            .load()
            .unwrap();
        assert!(matches!(restored.preferences.theme, ProfileTheme::Light));
        assert_eq!(restored.sessions[0].history, MARKER);
    }

    #[test]
    fn prior_envelopes_cannot_exceed_the_shared_history_budget() {
        let mut first = snapshot().sessions.remove(0).metadata;
        let mut second = snapshot().sessions.remove(0).metadata;
        first.id = 1;
        second.id = 2;
        let entries = [
            ProtectedSession {
                metadata: first,
                protected_history: Some("x".repeat(HISTORY_BUDGET)),
            },
            ProtectedSession {
                metadata: second,
                protected_history: Some("tail".into()),
            },
        ];
        let cached = protected_history(&entries);
        assert_eq!(cached.len(), 1);
        assert_eq!(cached[&1].len(), HISTORY_BUDGET);
    }

    #[test]
    #[cfg_attr(
        target_os = "linux",
        ignore = "requires an unlocked Secret Service keyring"
    )]
    fn closing_after_immediate_shell_exit_preserves_the_final_profile_marker() {
        use super::super::Session;
        use std::time::{Duration, Instant};

        let directory = tempfile::tempdir().unwrap();
        let session = Session::default();
        session.open_profile(directory.path().into(), true).unwrap();
        let (program, args) = if cfg!(windows) {
            (
                "powershell.exe",
                [
                    "-NoProfile",
                    "-Command",
                    "[Console]::WriteLine('last-' + 'profile-marker'); exit 7",
                ]
                .as_slice(),
            )
        } else {
            (
                "/bin/sh",
                ["-c", "printf '%s%s\\n' last- profile-marker; exit 7"].as_slice(),
            )
        };
        let id = session
            .start(LaunchRequest {
                model: None,
                gateway: None,
                harness: None,
                agent: false,
                program: program.into(),
                args: args.iter().map(|arg| (*arg).into()).collect(),
                directory: directory.path().to_string_lossy().into(),
                cols: 80,
                rows: 24,
            })
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while session.list().unwrap()[0].is_running {
            assert!(Instant::now() < deadline, "fixture shell did not exit");
            std::thread::sleep(Duration::from_millis(10));
        }
        session.stop_for_shutdown().unwrap();
        session.persist_profile().unwrap();
        drop(session);

        let restored = Session::default();
        restored
            .open_profile(directory.path().into(), true)
            .unwrap();
        let summary = restored.list().unwrap().remove(0);
        assert_eq!(summary.process_id, None);
        assert_eq!(summary.exit_code, Some(7));
        assert!(
            String::from_utf8_lossy(&restored.restored_history(id).unwrap())
                .contains("last-profile-marker")
        );
    }
}
