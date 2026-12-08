//! Content-addressed proof files of download tasks.
//!
//! downloads.json is replaced whole on every change and parsed whole again after
//! every change. A completed task's proof (checkpoint, staging report and output
//! file list) is about 90 KB for a 300-page work and never changes again, so with
//! the proofs inline each write and each fresh read grew with the history, and
//! roughly 250 completed works filled the 32 MB ledger limit, after which every
//! download write failed. Each proof now lives in `download-proof-<sha256>.json`
//! and the ledger row keeps only that hash.
//!
//! The ledger stays the only commit point. A proof file is durable before a ledger
//! naming it replaces the old one, a file is never changed in place, and every file
//! is hash checked when it is loaded. Files are removed only while the store lock is
//! held and only when the committed ledger does not name them. Rows whose proof is
//! still inline (older documents) remain valid and move out a few per write.
use super::*;

const PREFIX: &str = "download-proof-";
const MAX_PROOF_BYTES: usize = 48 * 1024 * 1024;
/// Bounds the extra work of one write while older inline proofs move out.
const MAX_NEW_PROOF_FILES_PER_WRITE: usize = 32;

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredProof {
    version: u32,
    task_id: String,
    checkpoint_json: Option<String>,
    staging_report_json: Option<String>,
    output_files: Vec<DownloadFile>,
}

impl StoredProof {
    fn of(task: &DownloadRecord) -> Self {
        Self {
            version: 1,
            task_id: task.id.clone(),
            checkpoint_json: task.checkpoint_json.clone(),
            staging_report_json: task.staging_report_json.clone(),
            output_files: task.output_files.clone(),
        }
    }
    fn matches(&self, task: &DownloadRecord) -> bool {
        self.task_id == task.id
            && self.checkpoint_json == task.checkpoint_json
            && self.staging_report_json == task.staging_report_json
            && self.output_files == task.output_files
    }
}

/// Proofs this process has hash checked or written, and the file each row of the
/// current ledger names. Shared by the handles of one root and used only under its
/// gate. Losing it costs time, never correctness.
#[derive(Default)]
pub(crate) struct ProofMemo {
    by_hash: HashMap<String, Arc<StoredProof>>,
    by_task: HashMap<String, String>,
    swept: bool,
}

/// The proof fields of one row, held aside while the stored form is serialized.
struct Taken {
    checkpoint_json: Option<String>,
    staging_report_json: Option<String>,
    output_files: Vec<DownloadFile>,
}

struct Detached {
    taken: Vec<Option<Taken>>,
    named: Vec<(String, String)>,
}

fn memo(store: &WorkbenchStore) -> std::sync::MutexGuard<'_, ProofMemo> {
    store.download_proofs.lock().unwrap_or_else(|poisoned| {
        let mut guard = poisoned.into_inner();
        *guard = ProofMemo::default();
        guard
    })
}

fn file_name(hash: &str) -> String {
    format!("{PREFIX}{hash}.json")
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn corrupt() -> StoreError {
    StoreError::new("DOCUMENT_CORRUPT")
}

fn has_proof(task: &DownloadRecord) -> bool {
    task.checkpoint_json.is_some()
        || task.staging_report_json.is_some()
        || !task.output_files.is_empty()
}

/// The per-row checks that used to run inside the ledger validation.
fn validate_proof(
    checkpoint_json: &Option<String>,
    staging_report_json: &Option<String>,
    output_files: &[DownloadFile],
) -> Result<()> {
    let invalid = || StoreError::new("DOWNLOAD_DOCUMENT_INVALID");
    if !json(checkpoint_json, 8 * 1024 * 1024)
        || !json(staging_report_json, 12 * 1024 * 1024)
        || output_files.len() > MAX_DOWNLOAD_FILES + 202
    {
        return Err(invalid());
    }
    let mut paths = HashSet::new();
    for file in output_files {
        if !crate::library_relative_path_is_valid(&file.relative_path)
            || !paths.insert(file.relative_path.to_lowercase())
            || file.size_bytes == 0
            || file.size_bytes > MAX_SAFE_INTEGER
            || !hash(&file.sha256)
        {
            return Err(invalid());
        }
    }
    Ok(())
}

fn load(store: &WorkbenchStore, expected: &str) -> Result<StoredProof> {
    check_directory_tree(&store.root)?;
    let path = store.root.join(file_name(expected));
    if check_optional_regular(&path)?.is_none() {
        return Err(corrupt());
    }
    let bytes = read_regular_bounded(&path, MAX_PROOF_BYTES)?;
    if digest(&bytes) != expected {
        return Err(corrupt());
    }
    let proof: StoredProof = serde_json::from_slice(&bytes).map_err(|_| corrupt())?;
    if proof.version > 1 {
        return Err(StoreError::new("UNSUPPORTED_SCHEMA"));
    }
    if proof.version != 1 {
        return Err(corrupt());
    }
    Ok(proof)
}

/// Writes the file unless an identical one is there. A file at a content address
/// with other bytes is never replaced.
fn store_file(store: &WorkbenchStore, hash: &str, bytes: &[u8]) -> Result<()> {
    check_directory_tree(&store.root)?;
    let name = file_name(hash);
    if check_optional_regular(&store.root.join(&name))?.is_some() {
        return match load(store, hash) {
            Ok(_) => Ok(()),
            Err(_) => Err(corrupt()),
        };
    }
    store.atomic_replace(&name, bytes)
}

pub(super) fn attach_proofs(
    document: &mut DownloadsDocument,
    store: &WorkbenchStore,
) -> Result<()> {
    let mut memo = memo(store);
    let mut named = HashMap::new();
    for task in &mut document.tasks {
        let Some(expected) = task.proof_file.take() else {
            // An inline proof from an older write.
            validate_proof(
                &task.checkpoint_json,
                &task.staging_report_json,
                &task.output_files,
            )
            .map_err(|_| corrupt())?;
            continue;
        };
        if !hash(&expected) || has_proof(task) {
            return Err(corrupt());
        }
        let proof = match memo.by_hash.get(&expected) {
            Some(proof) => Arc::clone(proof),
            None => {
                let loaded = load(store, &expected)?;
                validate_proof(
                    &loaded.checkpoint_json,
                    &loaded.staging_report_json,
                    &loaded.output_files,
                )
                .map_err(|_| corrupt())?;
                let loaded = Arc::new(loaded);
                memo.by_hash.insert(expected.clone(), Arc::clone(&loaded));
                loaded
            }
        };
        if proof.task_id != task.id {
            return Err(corrupt());
        }
        task.checkpoint_json.clone_from(&proof.checkpoint_json);
        task.staging_report_json
            .clone_from(&proof.staging_report_json);
        task.output_files.clone_from(&proof.output_files);
        named.insert(task.id.clone(), expected);
    }
    let current: HashSet<&String> = named.values().collect();
    memo.by_hash.retain(|hash, _| current.contains(hash));
    memo.by_task = named;
    Ok(())
}

pub(super) fn detach_proofs(
    document: &mut DownloadsDocument,
    store: &WorkbenchStore,
) -> Result<DetachedParts> {
    let mut memo = memo(store);
    let mut taken = Vec::with_capacity(document.tasks.len());
    let mut named = Vec::new();
    let mut budget = MAX_NEW_PROOF_FILES_PER_WRITE;
    for task in &mut document.tasks {
        if !has_proof(task) {
            taken.push(None);
            continue;
        }
        let known = memo
            .by_task
            .get(&task.id)
            .filter(|hash| memo.by_hash.get(*hash).is_some_and(|p| p.matches(task)))
            .cloned();
        let file = match known {
            Some(file) => {
                if check_optional_regular(&store.root.join(file_name(&file)))?.is_none() {
                    // Removed behind our back: restore it from the checked copy.
                    let bytes = serde_json::to_vec(&*memo.by_hash[&file])
                        .map_err(|_| StoreError::new("VALIDATION_FAILED"))?;
                    if digest(&bytes) != file {
                        return Err(corrupt());
                    }
                    store.atomic_replace(&file_name(&file), &bytes)?;
                }
                file
            }
            None => {
                validate_proof(
                    &task.checkpoint_json,
                    &task.staging_report_json,
                    &task.output_files,
                )?;
                if budget == 0 {
                    taken.push(None);
                    continue;
                }
                budget -= 1;
                let proof = StoredProof::of(task);
                let bytes =
                    serde_json::to_vec(&proof).map_err(|_| StoreError::new("VALIDATION_FAILED"))?;
                if bytes.len() > MAX_PROOF_BYTES {
                    return Err(StoreError::new("DOCUMENT_TOO_LARGE"));
                }
                let file = digest(&bytes);
                store_file(store, &file, &bytes)?;
                memo.by_hash.insert(file.clone(), Arc::new(proof));
                file
            }
        };
        taken.push(Some(Taken {
            checkpoint_json: task.checkpoint_json.take(),
            staging_report_json: task.staging_report_json.take(),
            output_files: std::mem::take(&mut task.output_files),
        }));
        task.proof_file = Some(file.clone());
        named.push((task.id.clone(), file));
    }
    Ok(Some(Box::new(Detached { taken, named })))
}

pub(super) fn reattach_proofs(
    document: &mut DownloadsDocument,
    store: &WorkbenchStore,
    parts: DetachedParts,
    committed: bool,
) {
    let Some(Ok(parts)) = parts.map(|parts| parts.downcast::<Detached>()) else {
        return;
    };
    let Detached { taken, named } = *parts;
    for (task, taken) in document.tasks.iter_mut().zip(taken) {
        task.proof_file = None;
        if let Some(taken) = taken {
            task.checkpoint_json = taken.checkpoint_json;
            task.staging_report_json = taken.staging_report_json;
            task.output_files = taken.output_files;
        }
    }
    let mut memo = memo(store);
    if !committed {
        // The ledger may or may not have been replaced. Remove nothing now; the
        // next committed write sweeps whatever its ledger does not name.
        memo.swept = false;
        return;
    }
    let current: HashSet<String> = named.iter().map(|(_, file)| file.clone()).collect();
    let mut retired: HashSet<String> = memo
        .by_task
        .values()
        .filter(|file| !current.contains(*file))
        .cloned()
        .collect();
    memo.by_hash.retain(|file, _| current.contains(file));
    memo.by_task = named.into_iter().collect();
    if !memo.swept {
        // Files left by an interrupted write or by another process's history.
        if let Some(found) = list_files(store) {
            retired.extend(found.into_iter().filter(|file| !current.contains(file)));
            memo.swept = true;
        }
    }
    for file in retired {
        let path = store.root.join(file_name(&file));
        if check_directory_tree(&store.root).is_ok()
            && check_optional_regular(&path).is_ok_and(|metadata| metadata.is_some())
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn list_files(store: &WorkbenchStore) -> Option<Vec<String>> {
    check_directory_tree(&store.root).ok()?;
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&store.root).ok()? {
        let name = entry.ok()?.file_name();
        let Some(file) = name
            .to_str()
            .and_then(|name| name.strip_prefix(PREFIX))
            .and_then(|name| name.strip_suffix(".json"))
        else {
            continue;
        };
        if hash(file) {
            found.push(file.to_owned());
        }
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn h(prefix: char, i: usize) -> String {
        format!("{prefix}{i:063x}")
    }

    fn task(i: usize, pages: usize) -> DownloadRecord {
        let files: Vec<_> = (0..pages)
            .map(|p| DownloadFile {
                relative_path: format!("ch0001/{p:05}.jpg"),
                size_bytes: 1000 + p as u64,
                sha256: h('a', p),
            })
            .collect();
        let report = serde_json::to_string(&files).unwrap();
        DownloadRecord {
            id: h('b', i),
            source: Source::Jm,
            origin: "manual".into(),
            revision: 1,
            approval_revision: 1,
            target_hash: h('c', i),
            root: LibraryRoot {
                id: h('1', 0),
                file_key: h('2', 0),
                path: if cfg!(windows) {
                    "C:\\library"
                } else {
                    "/library"
                }
                .into(),
            },
            generation: 1,
            metadata: JmDownloadMetadata {
                work_id: format!("{}", 1000 + i),
                title: format!("work {i}"),
                authors: vec!["author".into()],
                tags: vec!["tag".into()],
                description: None,
                version_updated_at: None,
            },
            destination: format!("work{i}"),
            jpeg_output: true,
            zip_output: false,
            archive_file: None,
            phase: if pages > 0 {
                DownloadPhase::Downloaded
            } else {
                DownloadPhase::Queued
            },
            files_done: pages as u64,
            files_total: Some(pages.max(1) as u64),
            bytes_done: 0,
            error_code: None,
            library_entry_id: (pages > 0).then(|| h('f', i)),
            updated_at: 1,
            checkpoint_json: (pages > 0).then(|| report.clone()),
            staging_report_json: (pages > 0).then_some(report),
            output_identity: (pages > 0).then(|| h('9', i)),
            output_files: files,
            output_manifest_hash: (pages > 0).then(|| h('8', i)),
            proof_file: None,
        }
    }

    fn document(tasks: Vec<DownloadRecord>) -> DownloadsDocument {
        DownloadsDocument {
            tasks,
            ..DownloadsDocument::default()
        }
    }

    fn private(temp: &tempfile::TempDir) -> PathBuf {
        temp.path().join(crate::PRIVATE_DIRECTORY)
    }

    fn proof_files(temp: &tempfile::TempDir) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(private(temp))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.starts_with(PREFIX))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn proofs_leave_the_ledger_and_read_back_identically_in_a_new_process() {
        let temp = tempfile::tempdir().unwrap();
        let store = WorkbenchStore::open(temp.path()).unwrap();
        let tasks = vec![task(0, 300), task(1, 0), task(2, 20)];
        let written = store.write_downloads(0, document(tasks.clone())).unwrap();
        assert_eq!(written.value.tasks, tasks);
        let ledger = fs::read_to_string(private(&temp).join("downloads.json")).unwrap();
        assert!(ledger.len() < 6000, "ledger is {} bytes", ledger.len());
        assert!(!ledger.contains("ch0001/"));
        assert_eq!(proof_files(&temp).len(), 2);
        drop(store);
        let fresh = WorkbenchStore::open(temp.path()).unwrap();
        let read = fresh.read_downloads().unwrap();
        assert_eq!((read.revision, read.value.tasks), (1, tasks));
    }

    #[test]
    fn changed_or_missing_proof_files_fail_closed_and_keep_the_ledger() {
        for damage in ["change", "remove", "other-task"] {
            let temp = tempfile::tempdir().unwrap();
            let store = WorkbenchStore::open(temp.path()).unwrap();
            store
                .write_downloads(0, document(vec![task(0, 5), task(1, 6)]))
                .unwrap();
            let ledger_path = private(&temp).join("downloads.json");
            let names = proof_files(&temp);
            let target = private(&temp).join(&names[0]);
            match damage {
                "change" => {
                    let text = fs::read_to_string(&target).unwrap();
                    fs::write(&target, text.replace("ch0001/00000", "ch0001/00009")).unwrap();
                }
                "remove" => fs::remove_file(&target).unwrap(),
                _ => {
                    // A valid file for another row, named where this row's file was.
                    let other = fs::read(private(&temp).join(&names[1])).unwrap();
                    fs::write(&target, other).unwrap();
                }
            }
            let before = fs::read(&ledger_path).unwrap();
            drop(store);
            let fresh = WorkbenchStore::open(temp.path()).unwrap();
            assert_eq!(fresh.read_downloads().unwrap_err().code, "DOCUMENT_CORRUPT");
            assert!(fresh.write_downloads(1, document(vec![])).is_err());
            assert_eq!(fs::read(&ledger_path).unwrap(), before);
        }
    }

    #[test]
    fn replaced_and_removed_proofs_are_reclaimed_and_strays_swept_once_committed() {
        let temp = tempfile::tempdir().unwrap();
        let store = WorkbenchStore::open(temp.path()).unwrap();
        let first = store
            .write_downloads(0, document(vec![task(0, 3), task(1, 4)]))
            .unwrap();
        let before = proof_files(&temp);
        assert_eq!(before.len(), 2);
        // An interrupted write can leave a file no ledger names.
        let stray = private(&temp).join(file_name(&h('e', 0)));
        fs::write(&stray, b"{}").unwrap();
        drop(store);
        let store = WorkbenchStore::open(temp.path()).unwrap();
        let mut changed = first.value.clone();
        changed.tasks[0].checkpoint_json = Some("{\"n\":1}".into());
        changed.tasks.remove(1);
        let second = store.write_downloads(1, changed.clone()).unwrap();
        assert_eq!(second.value, changed);
        let after = proof_files(&temp);
        assert_eq!(after.len(), 1);
        assert!(!before.contains(&after[0]));
        assert!(!stray.exists());
        // A failed compare-and-swap removes nothing.
        assert!(store.write_downloads(1, document(vec![])).is_err());
        assert_eq!(proof_files(&temp), after);
        store.write_downloads(2, document(vec![])).unwrap();
        assert!(proof_files(&temp).is_empty());
    }

    #[test]
    fn a_proof_file_removed_behind_the_store_is_written_again_from_the_checked_copy() {
        let temp = tempfile::tempdir().unwrap();
        let store = WorkbenchStore::open(temp.path()).unwrap();
        let written = store
            .write_downloads(0, document(vec![task(0, 4)]))
            .unwrap();
        let name = proof_files(&temp).remove(0);
        fs::remove_file(private(&temp).join(&name)).unwrap();
        store.write_downloads(1, written.value.clone()).unwrap();
        assert_eq!(proof_files(&temp), vec![name]);
        drop(store);
        let fresh = WorkbenchStore::open(temp.path()).unwrap();
        assert_eq!(fresh.read_downloads().unwrap().value, written.value);
    }

    #[test]
    fn inline_proofs_from_version_two_read_unchanged_and_move_out_a_few_per_write() {
        let temp = tempfile::tempdir().unwrap();
        let tasks: Vec<_> = (0..MAX_NEW_PROOF_FILES_PER_WRITE + 8)
            .map(|i| task(i, 2))
            .collect();
        let mut old = serde_json::to_value(document(tasks.clone())).unwrap();
        old["version"] = 2.into();
        let bytes =
            serde_json::to_vec(&serde_json::json!({"schemaVersion":1,"revision":4,"value":old}))
                .unwrap();
        fs::create_dir_all(private(&temp)).unwrap();
        let ledger = private(&temp).join("downloads.json");
        fs::write(&ledger, &bytes).unwrap();
        let store = WorkbenchStore::open(temp.path()).unwrap();
        let read = store.read_downloads().unwrap();
        assert_eq!((read.value.version, &read.value.tasks), (3, &tasks));
        assert_eq!(fs::read(&ledger).unwrap(), bytes, "reads never migrate");
        assert!(proof_files(&temp).is_empty());
        let once = store.write_downloads(4, read.value).unwrap();
        assert_eq!(proof_files(&temp).len(), MAX_NEW_PROOF_FILES_PER_WRITE);
        let twice = store.write_downloads(5, once.value).unwrap();
        assert_eq!(proof_files(&temp).len(), tasks.len());
        assert_eq!(twice.value.tasks, tasks);
        drop(store);
        let fresh = WorkbenchStore::open(temp.path()).unwrap();
        assert_eq!(fresh.read_downloads().unwrap().value.tasks, tasks);
        // Proof file references are not valid in an older version.
        let mut stored: serde_json::Value =
            serde_json::from_slice(&fs::read(&ledger).unwrap()).unwrap();
        stored["value"]["version"] = 2.into();
        fs::write(&ledger, serde_json::to_vec(&stored).unwrap()).unwrap();
        assert!(WorkbenchStore::open(temp.path())
            .unwrap()
            .read_downloads()
            .is_err());
    }

    #[test]
    fn rows_never_carry_a_proof_reference_in_memory() {
        let temp = tempfile::tempdir().unwrap();
        let store = WorkbenchStore::open(temp.path()).unwrap();
        let mut row = task(0, 2);
        row.proof_file = Some(h('d', 0));
        assert_eq!(
            store
                .write_downloads(0, document(vec![row]))
                .unwrap_err()
                .code,
            "DOWNLOAD_DOCUMENT_INVALID"
        );
        let mut row = task(0, 2);
        row.output_files[1].relative_path = row.output_files[0].relative_path.clone();
        assert_eq!(
            store
                .write_downloads(0, document(vec![row]))
                .unwrap_err()
                .code,
            "DOWNLOAD_DOCUMENT_INVALID"
        );
        assert!(proof_files(&temp).is_empty());
    }
}
