use super::*;
use std::sync::atomic::{AtomicU32, AtomicUsize};
use workbench_storage::AsmrDownloadRoot;

const WORK: u64 = 7;

#[derive(Clone)]
struct FakeFile {
    id: u64,
    folders: Vec<&'static str>,
    title: &'static str,
    bytes: Vec<u8>,
}

/// An in-memory site. Media is `(file id, address generation)`; an address
/// from an older generation is refused, like an expired stream address.
struct Fake {
    files: Mutex<Vec<FakeFile>>,
    generation: AtomicU32,
    /// Codes returned by the next opens, before any bytes are served.
    failures: Mutex<Vec<&'static str>>,
    /// Bytes served per open and per chunk.
    window: usize,
    piece: usize,
    delay: Duration,
    opens: AtomicUsize,
    listings: AtomicUsize,
}

impl Fake {
    fn new(files: Vec<FakeFile>) -> Arc<Self> {
        Arc::new(Self {
            files: Mutex::new(files),
            generation: AtomicU32::new(1),
            failures: Mutex::new(Vec::new()),
            window: 10,
            piece: 4,
            delay: Duration::ZERO,
            opens: AtomicUsize::new(0),
            listings: AtomicUsize::new(0),
        })
    }

    fn slow(files: Vec<FakeFile>) -> Arc<Self> {
        let mut fake = Arc::into_inner(Self::new(files)).unwrap();
        fake.window = 64;
        fake.piece = 1;
        fake.delay = Duration::from_millis(5);
        Arc::new(fake)
    }

    fn fail_next(&self, codes: &[&'static str]) {
        let mut failures = self.failures.lock().unwrap();
        failures.extend(codes.iter().rev());
    }
}

struct FakeBody {
    total: u64,
    bytes: Vec<u8>,
    piece: usize,
    delay: Duration,
}

impl Body for FakeBody {
    fn total(&self) -> u64 {
        self.total
    }
    async fn chunk(&mut self) -> Result<Option<Vec<u8>>, StoreError> {
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        if self.bytes.is_empty() {
            return Ok(None);
        }
        let take = self.piece.min(self.bytes.len());
        Ok(Some(self.bytes.drain(..take).collect()))
    }
}

impl Fetch for Fake {
    type Media = (u64, u32);
    type Body = FakeBody;
    async fn listing(&self, work_id: u64) -> Result<Remote<(u64, u32)>, StoreError> {
        assert_eq!(work_id, WORK);
        self.listings.fetch_add(1, Ordering::SeqCst);
        let generation = self.generation.load(Ordering::SeqCst);
        Ok(Remote {
            code: "RJ01234567".into(),
            title: "Synthetic: work".into(),
            files: self
                .files
                .lock()
                .unwrap()
                .iter()
                .map(|file| RemoteFile {
                    file_id: Some(file.id),
                    folders: file.folders.iter().map(|f| f.to_string()).collect(),
                    title: file.title.into(),
                    size: Some(file.bytes.len() as u64),
                    media: Some((file.id, generation)),
                })
                .collect(),
        })
    }
    async fn open(&self, media: &(u64, u32), start: u64) -> Result<FakeBody, StoreError> {
        self.opens.fetch_add(1, Ordering::SeqCst);
        if let Some(code) = self.failures.lock().unwrap().pop() {
            return Err(fail(code));
        }
        if media.1 != self.generation.load(Ordering::SeqCst) {
            return Err(fail("ASMR_REFUSED"));
        }
        let files = self.files.lock().unwrap();
        let file = files.iter().find(|f| f.id == media.0).unwrap();
        let start = start as usize;
        let end = (start + self.window).min(file.bytes.len());
        Ok(FakeBody {
            total: file.bytes.len() as u64,
            bytes: file.bytes[start..end].to_vec(),
            piece: self.piece,
            delay: self.delay,
        })
    }
}

struct Setup {
    _temp: tempfile::TempDir,
    root: PathBuf,
    store: Arc<WorkbenchStore>,
    downloads: Arc<DesktopAsmrDownloads>,
}

fn setup() -> Setup {
    let temp = tempfile::tempdir().unwrap();
    let store = Arc::new(WorkbenchStore::open(temp.path().join("private")).unwrap());
    let root = temp.path().join("ASMR");
    tauri::async_runtime::block_on(set_root(&store, root.clone(), true)).unwrap();
    let downloads = Arc::new(DesktopAsmrDownloads::default());
    set_patience(
        &downloads,
        Patience {
            backoff: vec![Duration::from_millis(1); 3],
        },
    );
    Setup {
        _temp: temp,
        root,
        store,
        downloads,
    }
}

fn files() -> Vec<FakeFile> {
    vec![
        FakeFile {
            id: 1,
            folders: vec!["wav"],
            title: "01.wav",
            bytes: (0..37u8).collect(),
        },
        FakeFile {
            id: 2,
            folders: vec!["WAV"],
            title: "01.wav",
            bytes: b"second file".to_vec(),
        },
        FakeFile {
            id: 3,
            folders: vec![],
            title: "readme?.txt",
            bytes: Vec::new(),
        },
    ]
}

impl Setup {
    fn start(&self, fetch: &Arc<Fake>, ids: &[u64]) -> Result<String, StoreError> {
        tauri::async_runtime::block_on(start(
            &self.downloads,
            &self.store,
            Arc::clone(fetch),
            WORK,
            ids.to_vec(),
        ))
    }

    fn control(&self, fetch: &Arc<Fake>, id: &str, action: &str) -> Result<(), StoreError> {
        tauri::async_runtime::block_on(control(
            &self.downloads,
            &self.store,
            Arc::clone(fetch),
            id,
            action,
        ))
    }

    fn task(&self, id: &str) -> Option<AsmrDownloadTask> {
        let document = self.store.read_asmr_downloads().unwrap().value;
        document.tasks.into_iter().find(|task| task.id == id)
    }

    /// Waits until the task reaches `phase` and the worker has let go of it.
    fn wait(&self, id: &str, phase: Phase) -> AsmrDownloadTask {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let task = self.task(id).unwrap();
            if task.phase == phase && current_task(&self.downloads).as_deref() != Some(id) {
                return task;
            }
            assert!(
                Instant::now() < until,
                "stuck in {:?} ({:?})",
                task.phase,
                task.error_code
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn idle(&self) {
        let until = Instant::now() + Duration::from_secs(20);
        while is_running(&self.downloads) {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn saved(&self, task: &AsmrDownloadTask, relative: &str) -> Vec<u8> {
        std::fs::read(self.root.join(&task.folder).join(relative)).unwrap()
    }

    fn staging(&self, task_id: &str) -> PathBuf {
        self.root.join(".asmr-staging").join(task_id)
    }
}

#[test]
fn downloads_ticked_files_verifies_and_saves_them_in_the_work_folder() {
    let s = setup();
    let fetch = Fake::new(files());
    let id = s.start(&fetch, &[1, 2, 3]).unwrap();
    let task = s.wait(&id, Phase::Downloaded);
    s.idle();
    assert_eq!(task.folder, "RJ01234567 Synthetic： work");
    let paths: Vec<&str> = task
        .files
        .iter()
        .map(|f| f.relative_path.as_str())
        .collect();
    assert_eq!(paths, ["wav/01.wav", "wav/01 (2).wav", "readme？.txt"]);
    assert_eq!(s.saved(&task, "wav/01.wav"), (0..37u8).collect::<Vec<_>>());
    assert_eq!(s.saved(&task, "wav/01 (2).wav"), b"second file");
    assert!(s.saved(&task, "readme？.txt").is_empty());
    assert!(task
        .files
        .iter()
        .all(|f| f.state == AsmrFileState::Saved && f.sha256.is_some()));
    // Staging is gone once everything is saved.
    assert!(!s.root.join(".asmr-staging").exists());
    // 37 bytes in windows of 10 bytes: four requests for the first file.
    assert_eq!(fetch.opens.load(Ordering::SeqCst), 4 + 2);
    assert_eq!(fetch.listings.load(Ordering::SeqCst), 2);

    // The same files again are refused; another file of the work is added
    // to the same folder.
    assert_eq!(
        s.start(&fetch, &[1, 2]).unwrap_err().code,
        "ASMR_ALREADY_DOWNLOADED"
    );
    fetch.files.lock().unwrap().push(FakeFile {
        id: 4,
        folders: vec!["mp3"],
        title: "01.mp3",
        bytes: b"mp3".to_vec(),
    });
    let more = s.start(&fetch, &[1, 4]).unwrap();
    let more = s.wait(&more, Phase::Downloaded);
    assert_eq!(more.folder, task.folder);
    assert_eq!(more.files.len(), 1);
    assert_eq!(s.saved(&more, "mp3/01.mp3"), b"mp3");
    s.idle();
}

#[test]
fn an_existing_different_file_is_never_replaced() {
    let s = setup();
    let fetch = Fake::new(files());
    let folder = s.root.join("RJ01234567 Synthetic： work").join("wav");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("01.wav"), b"mine").unwrap();
    let id = s.start(&fetch, &[1]).unwrap();
    let task = s.wait(&id, Phase::Error);
    assert_eq!(task.error_code.as_deref(), Some("ASMR_TARGET_EXISTS"));
    assert_eq!(std::fs::read(folder.join("01.wav")).unwrap(), b"mine");
    // The verified copy stays in staging.
    assert_eq!(
        std::fs::read(s.staging(&id).join("f1")).unwrap(),
        (0..37u8).collect::<Vec<_>>()
    );
    // An identical file already in place counts as saved.
    std::fs::write(folder.join("01.wav"), (0..37u8).collect::<Vec<_>>()).unwrap();
    s.control(&fetch, &id, "retry").unwrap();
    s.wait(&id, Phase::Downloaded);
    assert!(!s.staging(&id).exists());
    s.idle();
}

#[test]
fn pause_keeps_the_partial_file_and_resume_continues_it() {
    let s = setup();
    let mut bytes = files();
    bytes[0].bytes = (0..=255u8).cycle().take(600).collect();
    let fetch = Fake::slow(bytes);
    let id = s.start(&fetch, &[1]).unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    while s.downloads.live_bytes(&id, 1).unwrap_or(0) == 0 {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    s.control(&fetch, &id, "pause").unwrap();
    let paused = s.wait(&id, Phase::Paused);
    let received = paused.files[0].received;
    assert!(received > 0 && received < 600, "{received}");
    let part = std::fs::metadata(s.staging(&id).join("f1.part"))
        .unwrap()
        .len();
    assert!(part >= received);
    s.idle();
    assert_eq!(
        s.control(&fetch, &id, "pause").unwrap_err().code,
        "ASMR_ACTION_UNAVAILABLE"
    );
    let opens = fetch.opens.load(Ordering::SeqCst);
    s.control(&fetch, &id, "resume").unwrap();
    let task = s.wait(&id, Phase::Downloaded);
    assert_eq!(
        s.saved(&task, "wav/01.wav"),
        (0..=255u8).cycle().take(600).collect::<Vec<_>>()
    );
    // Resuming asks only for the rest.
    let resumed = fetch.opens.load(Ordering::SeqCst) - opens;
    assert!(
        resumed <= (600 - part as usize).div_ceil(64) + 1,
        "{resumed}"
    );
    s.idle();
}

#[test]
fn network_failures_wait_and_retry_then_stop_as_an_error() {
    let s = setup();
    let fetch = Fake::new(files());
    fetch.fail_next(&["ASMR_NETWORK", "ASMR_RATE_LIMITED"]);
    let id = s.start(&fetch, &[2]).unwrap();
    s.wait(&id, Phase::Downloaded);
    s.idle();

    let s = setup();
    let fetch = Fake::new(files());
    fetch.fail_next(&["ASMR_NETWORK"; 4]);
    let id = s.start(&fetch, &[2]).unwrap();
    let task = s.wait(&id, Phase::Error);
    assert_eq!(task.error_code.as_deref(), Some("ASMR_NETWORK"));
    s.idle();
    s.control(&fetch, &id, "retry").unwrap();
    s.wait(&id, Phase::Downloaded);
    s.idle();
}

#[test]
fn an_expired_address_is_read_again_and_a_changed_file_stops() {
    let s = setup();
    let fetch = Fake::new(files());
    let id = s.start(&fetch, &[1]).unwrap();
    s.wait(&id, Phase::Downloaded);
    s.idle();

    // The listing from `start` is stale by the time the worker opens a file.
    let s = setup();
    let fetch = Fake::new(files());
    fetch.fail_next(&["ASMR_REFUSED"]);
    let id = s.start(&fetch, &[1]).unwrap();
    s.wait(&id, Phase::Downloaded);
    assert_eq!(fetch.listings.load(Ordering::SeqCst), 3);
    s.idle();

    // A file whose size changed on the site is not mixed with the old bytes.
    let s = setup();
    let fetch = Fake::new(files());
    fetch.fail_next(&["ASMR_NETWORK"]);
    set_patience(
        &s.downloads,
        Patience {
            backoff: vec![Duration::from_millis(300)],
        },
    );
    let id = s.start(&fetch, &[2]).unwrap();
    fetch.files.lock().unwrap()[1].bytes = b"a longer second file".to_vec();
    let task = s.wait(&id, Phase::Error);
    assert_eq!(task.error_code.as_deref(), Some("ASMR_SOURCE_CHANGED"));
    s.idle();

    // A refused file that stays refused after a fresh listing is an error.
    let s = setup();
    let fetch = Fake::new(files());
    fetch.fail_next(&["ASMR_REFUSED", "ASMR_REFUSED"]);
    let id = s.start(&fetch, &[2]).unwrap();
    let task = s.wait(&id, Phase::Error);
    assert_eq!(task.error_code.as_deref(), Some("ASMR_REFUSED"));
    s.idle();
}

#[test]
fn a_restart_pauses_interrupted_tasks_and_abandoned_staging_is_cleaned_only_on_request() {
    let s = setup();
    let fetch = Fake::new(files());
    let remote = tauri::async_runtime::block_on(fetch.listing(WORK)).unwrap();
    let mut document = s.store.read_asmr_downloads().unwrap();
    let mut task = plan_task(&document.value, WORK, &[1, 2], &remote).unwrap();
    task.phase = Phase::Downloading;
    let id = task.id.clone();
    document.value.tasks.push(task);
    s.store
        .write_asmr_downloads(document.revision, document.value)
        .unwrap();
    let root = s.store.read_asmr_downloads().unwrap().value.root.unwrap();
    let staging = asmr_open_root(&root).unwrap().staging(&id).unwrap();
    let AsmrPart::Partial(mut part, 0) = staging.open(1, 37).unwrap() else {
        panic!("expected an empty part");
    };
    asmr_write(&mut part, b"partial").unwrap();
    drop((part, staging));
    std::fs::write(s.staging(&id).join("unrelated"), b"x").unwrap();

    // A fresh process: nothing downloads until the user resumes.
    tauri::async_runtime::block_on(s.downloads.recover(&s.store)).unwrap();
    assert_eq!(s.task(&id).unwrap().phase, Phase::Paused);
    assert!(!is_running(&s.downloads));
    assert_eq!(fetch.opens.load(Ordering::SeqCst), 0);

    // Another task of the same work waits for this one.
    assert_eq!(s.start(&fetch, &[3]).unwrap_err().code, "ASMR_TASK_EXISTS");
    assert_eq!(
        s.control(&fetch, &id, "cleanup").unwrap_err().code,
        "ASMR_ACTION_UNAVAILABLE"
    );
    s.control(&fetch, &id, "abandon").unwrap();
    assert_eq!(s.task(&id).unwrap().phase, Phase::Abandoned);
    assert!(s.staging(&id).join("f1.part").exists());
    s.control(&fetch, &id, "cleanup").unwrap();
    assert!(s.task(&id).is_none());
    // Only the task's own files are removed.
    assert!(!s.staging(&id).join("f1.part").exists());
    assert!(s.staging(&id).join("unrelated").exists());
}

fn task_for(root: &AsmrDownloadRoot, id: &str, phase: Phase, files: &[u64]) -> AsmrDownloadTask {
    AsmrDownloadTask {
        id: id.into(),
        revision: 1,
        work_id: WORK,
        code: "RJ01234567".into(),
        title: "Synthetic".into(),
        folder: "Earlier folder".into(),
        root_key: root.file_key.clone(),
        phase,
        error_code: None,
        files: files
            .iter()
            .map(|file_id| AsmrDownloadFile {
                file_id: *file_id,
                relative_path: format!("f{file_id}"),
                size: 1,
                received: 1,
                sha256: Some("0".repeat(64)),
                state: AsmrFileState::Saved,
            })
            .collect(),
        created_at: 1,
        updated_at: 1,
    }
}

#[test]
fn planning_checks_the_ticked_files_against_the_site() {
    let remote = Remote {
        code: "RJ01234567".into(),
        title: "Synthetic".into(),
        files: vec![
            RemoteFile {
                file_id: Some(1),
                folders: vec!["wav".into()],
                title: "01.wav".into(),
                size: Some(5),
                media: Some(()),
            },
            RemoteFile {
                file_id: Some(2),
                folders: vec![],
                title: "cover.jpg".into(),
                size: None,
                media: Some(()),
            },
            RemoteFile {
                file_id: None,
                folders: vec![],
                title: "missing.mp3".into(),
                size: Some(3),
                media: None,
            },
        ],
    };
    let mut document = AsmrDownloadsDocument {
        version: 1,
        root: None,
        tasks: Vec::new(),
    };
    assert_eq!(
        plan_task(&document, WORK, &[1], &remote).unwrap_err().code,
        "ASMR_ROOT_REQUIRED"
    );
    let root = AsmrDownloadRoot {
        path: "C:\\ASMR".into(),
        file_key: "a".repeat(64),
    };
    document.root = Some(root.clone());
    for ids in [&[][..], &[2], &[9], &[1, 9]] {
        assert_eq!(
            plan_task(&document, WORK, ids, &remote).unwrap_err().code,
            "ASMR_INVALID_INPUT",
            "{ids:?}"
        );
    }
    let task = plan_task(&document, WORK, &[1], &remote).unwrap();
    assert_eq!(task.folder, "RJ01234567 Synthetic");
    assert_eq!(task.files[0].relative_path, "wav/01.wav");
    assert_eq!(task.phase, Phase::Queued);
    assert!(task.id.starts_with('a') && task.id.len() == 17);

    document.tasks = vec![task_for(&root, &"a".repeat(17), Phase::Downloaded, &[1])];
    assert_eq!(
        plan_task(&document, WORK, &[1], &remote).unwrap_err().code,
        "ASMR_ALREADY_DOWNLOADED"
    );
    // A download into a different folder does not count.
    document.tasks[0].root_key = "b".repeat(64);
    assert_eq!(
        plan_task(&document, WORK, &[1], &remote)
            .unwrap()
            .files
            .len(),
        1
    );
    document.tasks[0].phase = Phase::Paused;
    document.tasks[0].files[0].state = AsmrFileState::Pending;
    document.tasks[0].files[0].sha256 = None;
    document.tasks[0].files[0].received = 0;
    assert_eq!(
        plan_task(&document, WORK, &[1], &remote).unwrap_err().code,
        "ASMR_TASK_EXISTS"
    );
    assert!(plan_task(&document, WORK + 1, &[1], &remote).is_ok());
}

#[test]
fn the_view_reports_progress_and_the_actions_each_phase_allows() {
    let s = setup();
    let fetch = Fake::new(files());
    let id = s.start(&fetch, &[1, 2]).unwrap();
    s.wait(&id, Phase::Downloaded);
    s.idle();
    let view = tauri::async_runtime::block_on(view_of(&s.downloads, &s.store)).unwrap();
    let value = serde_json::to_value(&view).unwrap();
    assert_eq!(value["root"], s.root.to_string_lossy().as_ref());
    assert!(value["suggestedRoot"].is_null());
    let task = &value["tasks"][0];
    assert_eq!(task["phase"], "downloaded");
    assert_eq!(task["filesDone"], 2);
    assert_eq!(task["bytesDone"], 48);
    assert_eq!(task["bytesTotal"], 48);
    assert_eq!(task["actions"], serde_json::json!(["reveal"]));
    // Nothing in the view names a media address or a staging path.
    let text = value.to_string();
    assert!(!text.contains("http") && !text.contains(".asmr-staging"));
}
