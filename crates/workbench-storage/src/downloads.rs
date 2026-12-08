//! Fixed private desktop download ledger. Never stores credentials or source URLs.
use crate::{
    model::{DetachedParts, ValidatedDocument},
    store::{
        check_directory_tree, check_open_regular, check_optional_regular, ensure_directory_tree,
        read_regular_bounded, safe_options,
    },
    Document, LibraryRoot, Result, Source, StoreError, WorkbenchStore, MAX_SAFE_INTEGER,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
};

mod proofs;
pub(crate) use proofs::ProofMemo;
use proofs::{attach_proofs, detach_proofs, reattach_proofs};

pub const MAX_DOWNLOAD_TASKS: usize = 500;
/// Abandoned tasks retain their staging proofs until explicit cleanup succeeds.
pub const MAX_ABANDONED_DOWNLOAD_TASKS: usize = 500;
pub const MAX_DOWNLOAD_BATCH: usize = 50;
/// One reviewed selection may fill the existing queue; transport chunks stay small.
pub const MAX_DOWNLOAD_SELECTION: usize = MAX_DOWNLOAD_TASKS;
pub const MAX_DOWNLOAD_HISTORY_EVIDENCE: usize = 20_000;
// The existing library scanner counts the one root cover toward its 10k limit.
pub const MAX_DOWNLOAD_FILES: usize = 9_999;

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JmDownloadMetadata {
    pub work_id: String,
    pub title: String,
    pub authors: Vec<String>,
    pub tags: Vec<String>,
    pub description: Option<String>,
    /// Immutable source date snapshot. Omission preserves legacy task bindings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_updated_at: Option<String>,
}
impl JmDownloadMetadata {
    pub fn is_valid(&self) -> bool {
        self.is_valid_for(Source::Jm)
    }
    /// The legacy name/API remains usable by JM callers. Pica uses the same
    /// sanitized display fields with its own canonical source identity.
    pub fn is_valid_for(&self, source: Source) -> bool {
        self.validate_for(source).is_ok()
    }
    /// Adapt freshly fetched tags before creating a plan. Saved records keep
    /// strict validation and their original binding bytes; never normalize reads.
    pub fn for_new_download(mut self, source: Source) -> Result<Self> {
        match self.validate_for(source) {
            Ok(()) => return Ok(self),
            Err(error) if error.code != "DOWNLOAD_METADATA_TAG_CONTROL" => return Err(error),
            Err(_) => {}
        }
        let mut changed = Vec::new();
        for (index, tag) in self.tags.iter_mut().enumerate() {
            if tag.chars().any(|c| c.is_control() && c.is_whitespace()) {
                // Preserve character counts until all existing bounds are checked.
                // Non-whitespace controls stay present and are still rejected.
                *tag = tag
                    .chars()
                    .map(|c| {
                        if c.is_control() && c.is_whitespace() {
                            ' '
                        } else {
                            c
                        }
                    })
                    .collect();
                changed.push(index);
            }
        }
        self.validate_for(source)?;
        for index in changed {
            self.tags[index] = self.tags[index]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
        }
        Ok(self)
    }

    /// Explain the existing admission rules without rewriting source metadata.
    /// Only stable codes cross IPC; rejected field values never enter errors.
    pub fn validate_for(&self, source: Source) -> Result<()> {
        let reference = crate::LibraryReference {
            source,
            work_id: self.work_id.clone(),
        };
        if !reference.is_valid()
            || (source == Source::Jm && !self.work_id.parse::<i64>().is_ok_and(|id| id > 0))
        {
            return Err(StoreError::new("DOWNLOAD_METADATA_ID_INVALID"));
        }
        metadata_text(
            &self.title,
            500,
            [
                "DOWNLOAD_METADATA_TITLE_EMPTY",
                "DOWNLOAD_METADATA_TITLE_TOO_LONG",
                "DOWNLOAD_METADATA_TITLE_CONTROL",
            ],
        )?;
        if self.authors.len() > 100 {
            return Err(StoreError::new("DOWNLOAD_METADATA_AUTHORS_TOO_MANY"));
        }
        for author in &self.authors {
            metadata_text(
                author,
                200,
                [
                    "DOWNLOAD_METADATA_AUTHOR_EMPTY",
                    "DOWNLOAD_METADATA_AUTHOR_TOO_LONG",
                    "DOWNLOAD_METADATA_AUTHOR_CONTROL",
                ],
            )?;
        }
        if self.tags.len() > 200 {
            return Err(StoreError::new("DOWNLOAD_METADATA_TAGS_TOO_MANY"));
        }
        for tag in &self.tags {
            metadata_text(
                tag,
                200,
                [
                    "DOWNLOAD_METADATA_TAG_EMPTY",
                    "DOWNLOAD_METADATA_TAG_TOO_LONG",
                    "DOWNLOAD_METADATA_TAG_CONTROL",
                ],
            )?;
        }
        if self
            .version_updated_at
            .as_deref()
            .is_some_and(|date| !crate::work_date_is_valid(date))
        {
            return Err(StoreError::new("DOWNLOAD_METADATA_DATE_INVALID"));
        }
        if let Some(description) = &self.description {
            if description.len() > 32768 {
                return Err(StoreError::new("DOWNLOAD_METADATA_DESCRIPTION_TOO_LONG"));
            }
            if description
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            {
                return Err(StoreError::new("DOWNLOAD_METADATA_DESCRIPTION_CONTROL"));
            }
        }
        Ok(())
    }
}

fn metadata_text(value: &str, maximum: usize, codes: [&'static str; 3]) -> Result<()> {
    if value.trim().is_empty() {
        return Err(StoreError::new(codes[0]));
    }
    if value.chars().count() > maximum {
        return Err(StoreError::new(codes[1]));
    }
    if value.chars().any(char::is_control) {
        return Err(StoreError::new(codes[2]));
    }
    Ok(())
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum DownloadPhase {
    Queued,
    Downloading,
    Verifying,
    Saving,
    Paused,
    Error,
    Downloaded,
    Abandoned,
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DownloadFile {
    pub relative_path: String,
    pub size_bytes: u64,
    pub sha256: String,
}
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DownloadRecord {
    pub id: String,
    /// Records created before Pica support retain their exact JM interpretation.
    #[serde(default = "default_source", skip_serializing_if = "is_jm")]
    pub source: Source,
    pub origin: String,
    pub revision: u64,
    pub approval_revision: u64,
    pub target_hash: String,
    pub root: LibraryRoot,
    pub generation: u64,
    pub metadata: JmDownloadMetadata,
    pub destination: String,
    /// Old saved tasks retain their original WEBP policy and checkpoint hashes.
    #[serde(default)]
    pub jpeg_output: bool,
    /// Missing on old tasks: their directory layout and approval hash stay valid.
    #[serde(default, skip_serializing_if = "is_false")]
    pub zip_output: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_file: Option<DownloadFile>,
    pub phase: DownloadPhase,
    pub files_done: u64,
    pub files_total: Option<u64>,
    pub bytes_done: u64,
    pub error_code: Option<String>,
    pub library_entry_id: Option<String>,
    pub updated_at: u64,
    pub checkpoint_json: Option<String>,
    pub staging_report_json: Option<String>,
    pub output_identity: Option<String>,
    pub output_files: Vec<DownloadFile>,
    pub output_manifest_hash: Option<String>,
    /// Stored form only: the SHA-256 of this task's proof file, which then holds
    /// its checkpointJson, stagingReportJson and outputFiles. Always None in memory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof_file: Option<String>,
}
fn is_false(value: &bool) -> bool {
    !*value
}
const fn default_source() -> Source {
    Source::Jm
}
fn is_jm(source: &Source) -> bool {
    *source == Source::Jm
}
/// Compact identity evidence retained when the user clears completed history.
/// It prevents history housekeeping from removing duplicate/manual-match
/// protection. It contains neither image manifests nor source credentials.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DownloadHistoryEvidence {
    pub source: Source,
    pub work_id: String,
    pub root: LibraryRoot,
    pub destination: String,
    pub library_entry_id: String,
    /// Original output identity from the completed task, never a later scan.
    /// Older compact receipts cannot establish unchanged-file ownership alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_identity: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DownloadsDocument {
    pub version: u32,
    pub tasks: Vec<DownloadRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history_evidence: Vec<DownloadHistoryEvidence>,
}
impl Default for DownloadsDocument {
    fn default() -> Self {
        Self {
            version: 3,
            tasks: Vec::new(),
            history_evidence: Vec::new(),
        }
    }
}
fn hash(v: &str) -> bool {
    crate::library_hash_is_valid(v)
}
fn json(v: &Option<String>, limit: usize) -> bool {
    // Checks syntax only; nothing is built from the text here.
    v.as_ref().is_none_or(|v| {
        v.len() <= limit && serde_json::from_str::<serde::de::IgnoredAny>(v).is_ok()
    })
}
impl ValidatedDocument for DownloadsDocument {
    const VERSION: u32 = 3;
    fn migrate(&mut self) -> Result<()> {
        // Proof files exist only from version three on.
        if self.version < 3 && self.tasks.iter().any(|task| task.proof_file.is_some()) {
            return Err(StoreError::new("DOWNLOAD_DOCUMENT_INVALID"));
        }
        if self.version == 1 {
            // Version one never admitted this new state or more than 500 rows.
            if self.tasks.len() > MAX_DOWNLOAD_TASKS
                || self
                    .tasks
                    .iter()
                    .any(|task| task.phase == DownloadPhase::Abandoned)
            {
                return Err(StoreError::new("DOWNLOAD_DOCUMENT_INVALID"));
            }
            self.version = 2;
        }
        if self.version == 2 {
            // Same rows; the next write moves their proofs into proof files.
            self.version = 3;
        }
        Ok(())
    }
    fn attach_parts(&mut self, store: &WorkbenchStore) -> Result<()> {
        attach_proofs(self, store)
    }
    fn detach_parts(&mut self, store: &WorkbenchStore) -> Result<DetachedParts> {
        detach_proofs(self, store)
    }
    fn reattach_parts(&mut self, store: &WorkbenchStore, parts: DetachedParts, committed: bool) {
        reattach_proofs(self, store, parts, committed);
    }
    fn validate(&self) -> Result<()> {
        let invalid = || StoreError::new("DOWNLOAD_DOCUMENT_INVALID");
        if self.version != 3
            || self
                .tasks
                .iter()
                .filter(|task| task.phase != DownloadPhase::Abandoned)
                .count()
                > MAX_DOWNLOAD_TASKS
            || self
                .tasks
                .iter()
                .filter(|task| task.phase == DownloadPhase::Abandoned)
                .count()
                > MAX_ABANDONED_DOWNLOAD_TASKS
            || self.history_evidence.len() > MAX_DOWNLOAD_HISTORY_EVIDENCE
        {
            return Err(invalid());
        }
        let mut evidence = HashSet::new();
        for old in &self.history_evidence {
            if !(crate::LibraryReference {
                source: old.source,
                work_id: old.work_id.clone(),
            })
            .is_valid()
                || !hash(&old.root.id)
                || !hash(&old.root.file_key)
                || !Path::new(&old.root.path).is_absolute()
                || old.root.path.len() > 32768
                || old.root.path.chars().any(char::is_control)
                || !crate::library_relative_path_is_valid(&old.destination)
                || old.destination.contains('/')
                || old.destination.encode_utf16().count() > 180
                || !hash(&old.library_entry_id)
                || old
                    .output_identity
                    .as_ref()
                    .is_some_and(|identity| !hash(identity))
                || !evidence.insert((
                    old.source,
                    &old.work_id,
                    &old.root.id,
                    &old.root.file_key,
                    &old.destination,
                    &old.library_entry_id,
                    &old.output_identity,
                ))
            {
                return Err(invalid());
            }
        }
        let mut ids = HashSet::new();
        for t in &self.tasks {
            if !hash(&t.id)
                || !ids.insert(&t.id)
                || t.origin != "manual"
                || t.revision == 0
                || t.revision > MAX_SAFE_INTEGER
                || t.approval_revision == 0
                || t.approval_revision > MAX_SAFE_INTEGER
                || !hash(&t.target_hash)
                || !hash(&t.root.id)
                || !hash(&t.root.file_key)
                || !Path::new(&t.root.path).is_absolute()
                || t.root.path.len() > 32768
                || t.root.path.chars().any(char::is_control)
                || t.generation > MAX_SAFE_INTEGER
                || !t.metadata.is_valid_for(t.source)
                || (t.source == Source::Pica && t.jpeg_output)
                || !crate::library_relative_path_is_valid(&t.destination)
                || t.destination.contains('/')
                || t.destination.encode_utf16().count() > 180
                || t.files_done > MAX_DOWNLOAD_FILES as u64
                || t.files_total
                    .is_some_and(|v| v == 0 || v > MAX_DOWNLOAD_FILES as u64 || v < t.files_done)
                || t.bytes_done > MAX_SAFE_INTEGER
                || t.updated_at > MAX_SAFE_INTEGER
                || t.error_code.as_ref().is_some_and(|v| {
                    v.is_empty()
                        || v.len() > 100
                        || !v
                            .bytes()
                            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                })
                || t.library_entry_id.as_ref().is_some_and(|v| !hash(v))
                || t.proof_file.is_some()
                || t.output_identity.as_ref().is_some_and(|v| !hash(v))
                || t.output_manifest_hash.as_ref().is_some_and(|v| !hash(v))
                || (t.zip_output && !t.destination.ends_with(".zip"))
                || (!t.zip_output && t.archive_file.is_some())
                || t.archive_file.as_ref().is_some_and(|file| {
                    file.relative_path != t.destination
                        || file.size_bytes == 0
                        || file.size_bytes > MAX_SAFE_INTEGER
                        || !hash(&file.sha256)
                })
            {
                return Err(invalid());
            }
            if t.phase == DownloadPhase::Abandoned && t.library_entry_id.is_some() {
                return Err(invalid());
            }
            if t.phase == DownloadPhase::Downloaded
                && (t.library_entry_id.is_none()
                    || t.output_manifest_hash.is_none()
                    || (t.zip_output && t.archive_file.is_none()))
            {
                return Err(invalid());
            }
        }
        Ok(())
    }
}

/// Exclusive process-independent worker reservation. It does not hold the
/// documents lock while network requests run, so read/control remain responsive.
pub struct DownloadWorkspace {
    path: PathBuf,
    file: File,
    _directories: Vec<File>,
}
impl DownloadWorkspace {
    pub fn path(&self) -> &Path {
        &self.path
    }
}
impl Drop for DownloadWorkspace {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}
impl WorkbenchStore {
    pub fn read_downloads(&self) -> Result<Document<DownloadsDocument>> {
        self.read("downloads.json", 32 * 1024 * 1024)
    }
    pub fn write_downloads(
        &self,
        expected_revision: u64,
        value: DownloadsDocument,
    ) -> Result<Document<DownloadsDocument>> {
        self.write("downloads.json", 32 * 1024 * 1024, expected_revision, value)
    }
    pub fn open_download_workspace(&self) -> Result<DownloadWorkspace> {
        let _local = self
            .local_lock
            .lock()
            .map_err(|_| StoreError::new("BUSY"))?;
        let _documents = self.acquire_lock()?;
        check_directory_tree(&self.root)?;
        let path = self.root.join("download-staging-v1");
        let mut directories = ensure_directory_tree(&path.join("commands"))?;
        let lock = path.join("worker.lock");
        check_optional_regular(&lock)?;
        let file = safe_options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock)
            .map_err(|_| StoreError::new("DOWNLOAD_STORAGE_UNAVAILABLE"))?;
        check_open_regular(&file)?;
        file.try_lock()
            .map_err(|_| StoreError::new("DOWNLOAD_WORKER_BUSY"))?;
        directories.shrink_to_fit();
        Ok(DownloadWorkspace {
            path,
            file,
            _directories: directories,
        })
    }
}

/// Most recent staging checkpoint of one task, kept in its own small file.
///
/// A running download records two checkpoints per page (the write intent, then the
/// completed file). Writing them into downloads.json rewrote the whole ledger,
/// including every completed task's proof, twice per page. This file carries the same
/// checkpoint with the same durability (atomic replace with sync) at a size that does
/// not depend on history; the ledger copy is refreshed less often by the caller.
/// It is evidence for one task only: the task id, approval revision and target hash
/// it was written for must all match the ledger record before it is used.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DownloadCheckpointRecord {
    pub version: u32,
    pub task_id: String,
    pub approval_revision: u64,
    pub target_hash: String,
    pub checkpoint_json: Option<String>,
}
impl Default for DownloadCheckpointRecord {
    fn default() -> Self {
        Self {
            version: 1,
            task_id: String::new(),
            approval_revision: 0,
            target_hash: String::new(),
            checkpoint_json: None,
        }
    }
}
const MAX_CHECKPOINT_RECORD_BYTES: usize = 9 * 1024 * 1024;
impl ValidatedDocument for DownloadCheckpointRecord {
    fn validate(&self) -> Result<()> {
        let invalid = || StoreError::new("DOWNLOAD_DOCUMENT_INVALID");
        if self.version != 1 {
            return Err(StoreError::new("UNSUPPORTED_SCHEMA"));
        }
        if self.checkpoint_json.is_none() {
            return if *self == Self::default() {
                Ok(())
            } else {
                Err(invalid())
            };
        }
        if !hash(&self.task_id)
            || !hash(&self.target_hash)
            || self.approval_revision == 0
            || self.approval_revision > MAX_SAFE_INTEGER
            || !json(&self.checkpoint_json, 8 * 1024 * 1024)
        {
            return Err(invalid());
        }
        Ok(())
    }
}
fn checkpoint_file(task_id: &str) -> Result<String> {
    if !hash(task_id) {
        return Err(StoreError::new("DOWNLOAD_TASK_NOT_FOUND"));
    }
    Ok(format!("download-checkpoint-{task_id}.json"))
}
impl WorkbenchStore {
    /// The saved checkpoint for `task_id`, if any. Binding checks are the caller's.
    pub fn read_download_checkpoint(
        &self,
        task_id: &str,
    ) -> Result<Option<DownloadCheckpointRecord>> {
        let document = self.read::<DownloadCheckpointRecord>(
            &checkpoint_file(task_id)?,
            MAX_CHECKPOINT_RECORD_BYTES,
        )?;
        Ok(document
            .value
            .checkpoint_json
            .is_some()
            .then_some(document.value))
    }
    /// Durably replaces the task's checkpoint before returning.
    pub fn write_download_checkpoint(&self, value: DownloadCheckpointRecord) -> Result<()> {
        if value.checkpoint_json.is_none() {
            return Err(StoreError::new("DOWNLOAD_DOCUMENT_INVALID"));
        }
        value.validate()?;
        let name = checkpoint_file(&value.task_id)?;
        let _local = self
            .local_lock
            .lock()
            .map_err(|_| StoreError::new("STORE_UNAVAILABLE"))?;
        let _file = self.acquire_lock()?;
        let current: Document<DownloadCheckpointRecord> =
            self.read_unlocked(&name, MAX_CHECKPOINT_RECORD_BYTES)?;
        self.write_unlocked(&name, MAX_CHECKPOINT_RECORD_BYTES, current.revision, value)
            .map(|_| ())
    }
    /// Removes the task's checkpoint file once the ledger holds everything it said.
    /// Only this fixed private file name is ever removed; a missing file is success.
    pub fn remove_download_checkpoint(&self, task_id: &str) -> Result<()> {
        let name = checkpoint_file(task_id)?;
        let _local = self
            .local_lock
            .lock()
            .map_err(|_| StoreError::new("STORE_UNAVAILABLE"))?;
        let _file = self.acquire_lock()?;
        check_directory_tree(&self.root)?;
        let path = self.root.join(&name);
        if check_optional_regular(&path)?.is_none() {
            return Ok(());
        }
        std::fs::remove_file(&path).map_err(|_| StoreError::new("STORE_WRITE_FAILED"))
    }
}

#[cfg(test)]
mod checkpoint_record_tests {
    use super::*;

    fn record(id: char, json: &str) -> DownloadCheckpointRecord {
        DownloadCheckpointRecord {
            version: 1,
            task_id: id.to_string().repeat(64),
            approval_revision: 3,
            target_hash: "c".repeat(64),
            checkpoint_json: Some(json.into()),
        }
    }

    #[test]
    fn checkpoint_record_round_trips_replaces_and_removes_only_its_own_file() {
        let temp = tempfile::tempdir().unwrap();
        let store = WorkbenchStore::open(temp.path()).unwrap();
        let task = "a".repeat(64);
        assert_eq!(store.read_download_checkpoint(&task).unwrap(), None);
        store
            .write_download_checkpoint(record('a', r#"{"n":1}"#))
            .unwrap();
        store
            .write_download_checkpoint(record('a', r#"{"n":2}"#))
            .unwrap();
        store
            .write_download_checkpoint(record('b', r#"{"n":9}"#))
            .unwrap();
        assert_eq!(
            store.read_download_checkpoint(&task).unwrap(),
            Some(record('a', r#"{"n":2}"#))
        );
        store.remove_download_checkpoint(&task).unwrap();
        store.remove_download_checkpoint(&task).unwrap();
        assert_eq!(store.read_download_checkpoint(&task).unwrap(), None);
        assert_eq!(
            store.read_download_checkpoint(&"b".repeat(64)).unwrap(),
            Some(record('b', r#"{"n":9}"#))
        );
        // A later write after removal starts a fresh file.
        store
            .write_download_checkpoint(record('a', r#"{"n":3}"#))
            .unwrap();
        assert_eq!(
            store.read_download_checkpoint(&task).unwrap(),
            Some(record('a', r#"{"n":3}"#))
        );
    }

    #[test]
    fn checkpoint_record_rejects_unbound_or_malformed_values_and_paths() {
        let temp = tempfile::tempdir().unwrap();
        let store = WorkbenchStore::open(temp.path()).unwrap();
        for bad in [
            DownloadCheckpointRecord {
                approval_revision: 0,
                ..record('a', "{}")
            },
            DownloadCheckpointRecord {
                target_hash: "x".into(),
                ..record('a', "{}")
            },
            record('a', "{broken"),
            DownloadCheckpointRecord {
                checkpoint_json: None,
                ..record('a', "{}")
            },
        ] {
            assert!(store.write_download_checkpoint(bad).is_err());
        }
        assert!(store.read_download_checkpoint("../downloads").is_err());
        assert!(store.remove_download_checkpoint("../downloads").is_err());
        assert_eq!(
            store.read_download_checkpoint(&"a".repeat(64)).unwrap(),
            None
        );
    }
}
