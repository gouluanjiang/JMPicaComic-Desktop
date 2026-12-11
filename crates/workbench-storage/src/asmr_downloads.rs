//! The ASMR download ledger: its own document, so comic downloads and older
//! applications never see it. It holds ids, safe relative paths, sizes and
//! hashes; never media addresses or tokens.
use crate::model::{ValidatedDocument, MAX_SAFE_INTEGER};
use crate::{Document, Result, StoreError, WorkbenchStore};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const FILE: &str = "asmr-downloads.json";
const MAX_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_ASMR_TASKS: usize = 2_000;
pub const MAX_ASMR_TASK_FILES: usize = 10_000;
const MAX_TEXT: usize = 500;
const MAX_COMPONENT: usize = 120;
const MAX_RELATIVE_PATH: usize = 600;
const MAX_DEPTH: usize = 16;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AsmrDownloadPhase {
    Queued,
    Downloading,
    Verifying,
    Saving,
    Paused,
    Error,
    Downloaded,
    Abandoned,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AsmrFileState {
    /// Not yet fully received in staging.
    Pending,
    /// Complete and hashed in staging.
    Staged,
    /// In the ASMR folder: moved there, or an identical file was already there.
    Saved,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AsmrDownloadRoot {
    pub path: String,
    pub file_key: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AsmrDownloadFile {
    pub file_id: u64,
    /// Folder names and file name under the work folder, joined with `/`.
    pub relative_path: String,
    pub size: u64,
    pub received: u64,
    pub sha256: Option<String>,
    pub state: AsmrFileState,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AsmrDownloadTask {
    pub id: String,
    pub revision: u64,
    pub work_id: u64,
    pub code: String,
    pub title: String,
    /// The work's folder directly under the ASMR root.
    pub folder: String,
    /// The root identity this task writes to.
    pub root_key: String,
    pub phase: AsmrDownloadPhase,
    pub error_code: Option<String>,
    pub files: Vec<AsmrDownloadFile>,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AsmrDownloadsDocument {
    pub version: u32,
    pub root: Option<AsmrDownloadRoot>,
    pub tasks: Vec<AsmrDownloadTask>,
}

impl Default for AsmrDownloadsDocument {
    fn default() -> Self {
        Self {
            version: 1,
            root: None,
            tasks: Vec::new(),
        }
    }
}

fn invalid() -> StoreError {
    StoreError::new("VALIDATION_FAILED")
}

fn text_ok(value: &str, limit: usize) -> bool {
    !value.chars().any(char::is_control) && value.chars().count() <= limit
}

/// One Windows-safe path component, as the ASMR naming produces.
pub fn asmr_component_is_safe(value: &str) -> bool {
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let stem = value.split('.').next().unwrap_or_default().trim_end();
    !value.is_empty()
        && value != "."
        && value != ".."
        && value.chars().count() <= MAX_COMPONENT
        && !value.ends_with(['.', ' '])
        && !value.starts_with(' ')
        && !value.chars().any(|c| {
            c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        && !RESERVED.iter().any(|name| stem.eq_ignore_ascii_case(name))
}

fn hex64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn task_id_ok(value: &str) -> bool {
    value.len() == 17
        && value.starts_with('a')
        && value[1..]
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl AsmrDownloadTask {
    fn validate(&self) -> Result<()> {
        let numbers = [
            self.revision,
            self.work_id,
            self.created_at,
            self.updated_at,
        ];
        if !task_id_ok(&self.id)
            || numbers.iter().any(|n| *n > MAX_SAFE_INTEGER)
            || self.work_id == 0
            || !text_ok(&self.code, 32)
            || !text_ok(&self.title, MAX_TEXT)
            || !asmr_component_is_safe(&self.folder)
            || self.folder.starts_with('.')
            || !hex64(&self.root_key)
            || self.files.is_empty()
            || self.files.len() > MAX_ASMR_TASK_FILES
            || self
                .error_code
                .as_deref()
                .is_some_and(|code| code.is_empty() || !text_ok(code, 64))
        {
            return Err(invalid());
        }
        let mut ids = HashSet::new();
        let mut paths = HashSet::new();
        for file in &self.files {
            let parts: Vec<&str> = file.relative_path.split('/').collect();
            if file.file_id == 0
                || file.file_id > MAX_SAFE_INTEGER
                || file.size > MAX_SAFE_INTEGER
                || file.received > file.size
                || file.relative_path.chars().count() > MAX_RELATIVE_PATH
                || parts.len() > MAX_DEPTH
                || !parts.iter().all(|part| asmr_component_is_safe(part))
                || !ids.insert(file.file_id)
                || !paths.insert(file.relative_path.to_lowercase())
                || file.sha256.as_deref().is_some_and(|hash| !hex64(hash))
                || (file.state != AsmrFileState::Pending
                    && (file.sha256.is_none() || file.received != file.size))
            {
                return Err(invalid());
            }
        }
        // A file path must not also be a folder of another file.
        let mut folders = HashSet::new();
        for path in &paths {
            let mut end = 0;
            while let Some(slash) = path[end..].find('/') {
                end += slash;
                folders.insert(&path[..end]);
                end += 1;
            }
        }
        if folders.iter().any(|folder| paths.contains(*folder)) {
            return Err(invalid());
        }
        let done = self.files.iter().all(|f| f.state == AsmrFileState::Saved);
        if (self.phase == AsmrDownloadPhase::Downloaded) != done
            || (self.phase == AsmrDownloadPhase::Error) != self.error_code.is_some()
        {
            return Err(invalid());
        }
        Ok(())
    }
}

impl ValidatedDocument for AsmrDownloadsDocument {
    fn validate(&self) -> Result<()> {
        if self.version != 1 || self.tasks.len() > MAX_ASMR_TASKS {
            return Err(invalid());
        }
        if let Some(root) = &self.root {
            if root.path.is_empty() || !text_ok(&root.path, 2048) || !hex64(&root.file_key) {
                return Err(invalid());
            }
        }
        let mut ids = HashSet::new();
        for task in &self.tasks {
            task.validate()?;
            if !ids.insert(task.id.as_str()) {
                return Err(invalid());
            }
        }
        Ok(())
    }
}

impl WorkbenchStore {
    pub fn read_asmr_downloads(&self) -> Result<Document<AsmrDownloadsDocument>> {
        self.read(FILE, MAX_BYTES)
    }

    pub fn write_asmr_downloads(
        &self,
        expected_revision: u64,
        value: AsmrDownloadsDocument,
    ) -> Result<Document<AsmrDownloadsDocument>> {
        self.write(FILE, MAX_BYTES, expected_revision, value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> AsmrDownloadTask {
        AsmrDownloadTask {
            id: "a0123456789abcdef".into(),
            revision: 1,
            work_id: 243448,
            code: "RJ00243448".into(),
            title: "合成作品".into(),
            folder: "RJ00243448 合成作品".into(),
            root_key: "a".repeat(64),
            phase: AsmrDownloadPhase::Queued,
            error_code: None,
            files: vec![AsmrDownloadFile {
                file_id: 11,
                relative_path: "wav/01.wav".into(),
                size: 10,
                received: 0,
                sha256: None,
                state: AsmrFileState::Pending,
            }],
            created_at: 1,
            updated_at: 1,
        }
    }

    fn document(task: AsmrDownloadTask) -> AsmrDownloadsDocument {
        AsmrDownloadsDocument {
            version: 1,
            root: Some(AsmrDownloadRoot {
                path: "D:\\ASMR下载".into(),
                file_key: "a".repeat(64),
            }),
            tasks: vec![task],
        }
    }

    #[test]
    fn a_ledger_round_trips_and_missing_file_reads_empty() {
        let temp = tempfile::tempdir().unwrap();
        let store = WorkbenchStore::open(temp.path()).unwrap();
        let empty = store.read_asmr_downloads().unwrap();
        assert_eq!(empty.value, AsmrDownloadsDocument::default());
        let written = store
            .write_asmr_downloads(empty.revision, document(task()))
            .unwrap();
        assert_eq!(store.read_asmr_downloads().unwrap(), written);
        // Comic downloads stay untouched.
        assert!(!temp
            .path()
            .join(crate::PRIVATE_DIRECTORY)
            .join("downloads.json")
            .exists());
    }

    #[test]
    fn unsafe_paths_and_inconsistent_states_are_refused() {
        type Break = Box<dyn Fn(&mut AsmrDownloadTask)>;
        let cases: Vec<Break> = vec![
            Box::new(|t| t.files[0].relative_path = "../x.wav".into()),
            Box::new(|t| t.files[0].relative_path = "wav/a:b.wav".into()),
            Box::new(|t| t.files[0].relative_path = "wav/CON.wav".into()),
            Box::new(|t| t.files[0].relative_path = "wav/x.".into()),
            Box::new(|t| t.files[0].relative_path = "/x.wav".into()),
            Box::new(|t| t.folder = ".asmr-staging".into()),
            Box::new(|t| t.files[0].received = 11),
            Box::new(|t| t.files[0].state = AsmrFileState::Staged),
            Box::new(|t| t.phase = AsmrDownloadPhase::Downloaded),
            Box::new(|t| t.phase = AsmrDownloadPhase::Error),
            Box::new(|t| t.id = "b0123456789abcdef".into()),
            Box::new(|t| {
                let mut other = t.files[0].clone();
                other.file_id = 12;
                other.relative_path = "WAV/01.WAV".into();
                t.files.push(other);
            }),
            Box::new(|t| {
                let mut other = t.files[0].clone();
                other.file_id = 12;
                other.relative_path = "wav/01.wav/inner.txt".into();
                t.files.push(other);
            }),
        ];
        for (index, change) in cases.iter().enumerate() {
            let mut task = task();
            change(&mut task);
            assert!(document(task).validate().is_err(), "case {index}");
        }
        assert!(document(task()).validate().is_ok());
    }
}
