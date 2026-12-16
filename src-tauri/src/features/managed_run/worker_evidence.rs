use crate::infrastructure::history_protection::HistoryProtection;
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use tempfile::NamedTempFile;

const MAX_OUTPUT: usize = 512 * 1024;
const MAX_MEMORY: usize = 8;
const RETENTION: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const PURPOSE: u32 = 0;

pub(crate) struct WorkerEvidence {
    directory: PathBuf,
    protection: Option<HistoryProtection>,
    memory: VecDeque<(String, Vec<u8>)>,
}

impl WorkerEvidence {
    pub fn open(profile: &Path, enabled: bool) -> io::Result<Self> {
        let directory = profile.canonicalize()?.join("protected-worker-evidence");
        let protection = if enabled {
            fs::create_dir_all(&directory)?;
            if !directory.symlink_metadata()?.is_dir() || directory.canonicalize()? != directory {
                return Err(io::Error::other("Invalid evidence directory"));
            }
            let existing = fs::read_dir(&directory)?.next().is_some();
            HistoryProtection::open(&directory, !existing)
        } else {
            None
        };
        Ok(Self {
            directory,
            protection,
            memory: VecDeque::new(),
        })
    }

    pub fn record(&mut self, run_id: &str, attempt_id: u32, output: &[u8]) -> io::Result<()> {
        let name = artifact_name(run_id, attempt_id)?;
        let output = &output[output.len().saturating_sub(MAX_OUTPUT)..];
        let mut envelope = format!("worker-evidence-v1/{name}\n").into_bytes();
        envelope.extend_from_slice(output);
        self.memory.retain(|(key, _)| *key != name);
        if let Some(ciphertext) = self
            .protection
            .as_ref()
            .and_then(|key| key.protect(PURPOSE, &envelope))
        {
            let persisted = (|| -> io::Result<()> {
                if self.directory.canonicalize()? != self.directory {
                    return Err(io::Error::other("Invalid evidence directory"));
                }
                let mut temporary = NamedTempFile::new_in(&self.directory)?;
                temporary.write_all(&ciphertext)?;
                temporary.as_file().sync_all()?;
                temporary.persist(self.directory.join(&name))?;
                Ok(())
            })();
            if persisted.is_ok() {
                return Ok(());
            }
        }
        self.memory.push_back((name, output.to_vec()));
        if self.memory.len() > MAX_MEMORY {
            self.memory.pop_front();
        }
        Ok(())
    }

    pub fn read(&mut self, run_id: &str, attempt_id: u32) -> io::Result<Option<Vec<u8>>> {
        let name = artifact_name(run_id, attempt_id)?;
        if let Some((_, bytes)) = self.memory.iter().find(|(key, _)| *key == name) {
            return Ok(Some(bytes.clone()));
        }
        let Some(protection) = &self.protection else {
            return Ok(None);
        };
        if self.directory.canonicalize()? != self.directory {
            return Err(io::Error::other("Invalid evidence directory"));
        }
        let path = self.directory.join(&name);
        match path.symlink_metadata() {
            Ok(info) if info.is_file() => (),
            Ok(_) => return Ok(None),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        }
        let limit = MAX_OUTPUT as u64 + 8192;
        let mut bytes = Vec::new();
        File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Ok(None);
        }
        let prefix = format!("worker-evidence-v1/{name}\n");
        Ok(protection
            .unprotect(PURPOSE, &bytes)
            .and_then(|decoded| decoded.strip_prefix(prefix.as_bytes()).map(<[u8]>::to_vec))
            .filter(|output| output.len() <= MAX_OUTPUT))
    }

    pub fn prune(
        &mut self,
        mut eligible: impl FnMut(&str, u32) -> bool,
        now: SystemTime,
    ) -> io::Result<usize> {
        let entries = match fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error),
        };
        if !self.directory.symlink_metadata()?.is_dir()
            || self.directory.canonicalize()? != self.directory
        {
            return Err(io::Error::other("Invalid evidence directory"));
        }
        let mut removed = 0;
        for item in entries {
            let item = item?;
            let name = item.file_name();
            let Some((run_id, attempt)) = name.to_str().and_then(parse_name) else {
                continue;
            };
            let metadata = item.metadata()?;
            if item.file_type()?.is_file()
                && eligible(run_id, attempt)
                && metadata
                    .modified()
                    .ok()
                    .and_then(|modified| now.duration_since(modified).ok())
                    .is_some_and(|age| age >= RETENTION)
            {
                fs::remove_file(item.path())?;
                removed += 1;
            }
        }
        Ok(removed)
    }
}

fn artifact_name(run_id: &str, attempt: u32) -> io::Result<String> {
    if attempt == 0
        || !run_id.strip_prefix("run-").is_some_and(|digits| {
            digits
                .parse::<u32>()
                .ok()
                .is_some_and(|number| number > 0 && number.to_string() == digits)
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid evidence identity",
        ));
    }
    Ok(format!("{run_id}.{attempt}.sealed"))
}

fn parse_name(name: &str) -> Option<(&str, u32)> {
    let (run_id, raw) = name.strip_suffix(".sealed")?.split_once('.')?;
    let attempt = raw.parse().ok()?;
    (artifact_name(run_id, attempt).ok()?.as_str() == name).then_some((run_id, attempt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_storage_keeps_only_bounded_memory() {
        let profile = tempfile::tempdir().unwrap();
        let mut store = WorkerEvidence::open(profile.path(), false).unwrap();
        for attempt in 1..=9 {
            store.record("run-1", attempt, b"private").unwrap();
        }
        assert_eq!(store.read("run-1", 1).unwrap(), None);
        assert_eq!(store.read("run-1", 9).unwrap().unwrap(), b"private");
        assert!(fs::read_dir(profile.path()).unwrap().next().is_none());
        assert!(store.record("../escape", 1, b"private").is_err());
    }

    #[test]
    fn retention_preserves_recent_and_ineligible_records() {
        let profile = tempfile::tempdir().unwrap();
        let mut store = WorkerEvidence::open(profile.path(), false).unwrap();
        fs::create_dir(&store.directory).unwrap();
        for name in ["run-1.1.sealed", "run-1.2.sealed", "unrelated"] {
            fs::write(store.directory.join(name), b"fixture").unwrap();
        }
        let eligible = |run: &str, attempt| run == "run-1" && attempt == 1;
        assert_eq!(store.prune(eligible, SystemTime::now()).unwrap(), 0);
        let future = SystemTime::now() + RETENTION + Duration::from_secs(60);
        assert_eq!(store.prune(eligible, future).unwrap(), 1);
        assert!(store.directory.join("run-1.2.sealed").exists());
        assert!(store.directory.join("unrelated").exists());
    }

    #[test]
    #[cfg_attr(
        target_os = "linux",
        ignore = "requires an unlocked Secret Service keyring"
    )]
    fn native_protection_round_trips_and_binds_identity() {
        let profile = tempfile::tempdir().unwrap();
        let mut store = WorkerEvidence::open(profile.path(), true).unwrap();
        assert!(store.protection.is_some());
        store.record("run-1", 1, b"private").unwrap();
        let original = store.directory.join("run-1.1.sealed");
        assert!(!fs::read(&original)
            .unwrap()
            .windows(7)
            .any(|window| window == b"private"));
        fs::copy(&original, store.directory.join("run-2.1.sealed")).unwrap();
        let mut restored = WorkerEvidence::open(profile.path(), true).unwrap();
        assert_eq!(restored.read("run-1", 1).unwrap().unwrap(), b"private");
        assert_eq!(restored.read("run-2", 1).unwrap(), None);
    }
}
