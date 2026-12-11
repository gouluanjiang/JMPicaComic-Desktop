//! ASMR downloads (gate review 2026-12-10). Clicking "开始下载" authorizes
//! exactly the ticked files of one work. A single worker downloads queued tasks
//! one at a time into staging inside the chosen ASMR folder, checks each file's
//! length against the size the site lists, hashes it, and moves it into the
//! work folder without replacing anything. Nothing resumes on its own after a
//! restart: interrupted tasks come back paused. Media addresses are read
//! fresh for every run and never stored.

use crate::{asmr::DesktopAsmr, require_main, DesktopStore};
use asmr_source::{AsmrDownload, AsmrMedia, AsmrTrack, AsmrWorkDetail};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, Runtime, State, WebviewWindow};
use workbench_downloads::asmr::{
    asmr_flush, asmr_open_root, asmr_prepare_root, asmr_relative_paths, asmr_work_folder,
    asmr_write, AsmrPart, AsmrStaging,
};
use workbench_storage::{
    AsmrDownloadFile, AsmrDownloadPhase as Phase, AsmrDownloadTask, AsmrDownloadsDocument,
    AsmrFileState, StoreError, WorkbenchStore, MAX_ASMR_TASKS, MAX_ASMR_TASK_FILES,
};

/// The folder suggested beside the comic library.
pub(crate) const SUGGESTED_NAME: &str = "ASMR下载";
const WRITE_BATCH: usize = 1024 * 1024;
const CHECKPOINT_EVERY: Duration = Duration::from_secs(2);
const RUN: u8 = 0;
const PAUSE: u8 = 1;
const ABANDON: u8 = 2;

fn fail(code: &'static str) -> StoreError {
    StoreError { code }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// The site side, behind a trait so the worker can be tested without a network.

/// One file in a work's tree, as listed now.
#[derive(Clone)]
pub(crate) struct RemoteFile<M> {
    pub file_id: Option<u64>,
    pub folders: Vec<String>,
    pub title: String,
    pub size: Option<u64>,
    pub media: Option<M>,
}

#[derive(Clone)]
pub(crate) struct Remote<M> {
    pub code: String,
    pub title: String,
    pub files: Vec<RemoteFile<M>>,
}

impl<M> Remote<M> {
    /// Relative paths for every file of the work, so a file keeps its path
    /// whichever files are ticked.
    fn paths(&self) -> Vec<String> {
        asmr_relative_paths(
            &self
                .files
                .iter()
                .map(|file| (file.folders.clone(), file.title.clone()))
                .collect::<Vec<_>>(),
        )
    }
}

pub(crate) trait Body: Send {
    fn total(&self) -> u64;
    fn chunk(&mut self) -> impl Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send;
}

pub(crate) trait Fetch: Send + Sync + 'static {
    type Media: Clone + Send + Sync + 'static;
    type Body: Body;
    fn listing(
        &self,
        work_id: u64,
    ) -> impl Future<Output = Result<Remote<Self::Media>, StoreError>> + Send;
    fn open(
        &self,
        media: &Self::Media,
        start: u64,
    ) -> impl Future<Output = Result<Self::Body, StoreError>> + Send;
}

fn walk(tracks: &[AsmrTrack], folders: &mut Vec<String>, out: &mut Vec<RemoteFile<u64>>) {
    for track in tracks {
        match track {
            AsmrTrack::Folder { title, children } => {
                folders.push(title.clone());
                walk(children, folders, out);
                folders.pop();
            }
            AsmrTrack::File {
                file_id,
                title,
                size,
                ..
            } => out.push(RemoteFile {
                file_id: *file_id,
                folders: folders.clone(),
                title: title.clone(),
                size: *size,
                media: *file_id,
            }),
        }
    }
}

pub(crate) fn remote_of(detail: &AsmrWorkDetail) -> Remote<AsmrMedia> {
    let mut files = Vec::new();
    walk(&detail.tracks, &mut Vec::new(), &mut files);
    let media: HashMap<u64, &AsmrMedia> = detail
        .media
        .iter()
        .map(|entry| (entry.file_id, entry))
        .collect();
    Remote {
        code: detail.work.code.clone(),
        title: detail.work.title.clone(),
        files: files
            .into_iter()
            .map(|file| RemoteFile {
                media: file
                    .media
                    .and_then(|id| media.get(&id).map(|m| (*m).clone())),
                file_id: file.file_id,
                folders: file.folders,
                title: file.title,
                size: file.size,
            })
            .collect(),
    }
}

pub(crate) struct SiteFetch {
    asmr: Arc<DesktopAsmr>,
}

pub(crate) struct SiteBody(AsmrDownload);

impl Body for SiteBody {
    fn total(&self) -> u64 {
        self.0.total
    }
    async fn chunk(&mut self) -> Result<Option<Vec<u8>>, StoreError> {
        self.0.chunk().await.map_err(|error| fail(error.code))
    }
}

impl Fetch for SiteFetch {
    type Media = AsmrMedia;
    type Body = SiteBody;
    async fn listing(&self, work_id: u64) -> Result<Remote<AsmrMedia>, StoreError> {
        let source = self.asmr.source().map_err(|error| fail(error.code))?;
        let detail = self
            .asmr
            .settle(source.work(work_id).await)
            .map_err(|error| fail(error.code))?;
        Ok(remote_of(&detail))
    }
    async fn open(&self, media: &AsmrMedia, start: u64) -> Result<SiteBody, StoreError> {
        let source = self.asmr.source().map_err(|error| fail(error.code))?;
        source
            .download(media, start)
            .await
            .map(SiteBody)
            .map_err(|error| fail(error.code))
    }
}

// ---------------------------------------------------------------------------
// Ledger access.

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, StoreError> + Send + 'static,
) -> Result<T, StoreError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|_| fail("STORE_UNAVAILABLE"))?
}

async fn read_ledger(store: &Arc<WorkbenchStore>) -> Result<AsmrDownloadsDocument, StoreError> {
    let store = Arc::clone(store);
    blocking(move || Ok(store.read_asmr_downloads()?.value)).await
}

/// Reads, changes and writes the ledger, again from a fresh read when another
/// writer got there first.
async fn change<T: Send + 'static>(
    store: &Arc<WorkbenchStore>,
    edit: impl FnMut(&mut AsmrDownloadsDocument) -> Result<T, StoreError> + Send + 'static,
) -> Result<T, StoreError> {
    let store = Arc::clone(store);
    blocking(move || {
        let mut edit = edit;
        for _ in 0..5 {
            let document = store.read_asmr_downloads()?;
            let mut value = document.value;
            let result = edit(&mut value)?;
            match store.write_asmr_downloads(document.revision, value) {
                Ok(_) => return Ok(result),
                Err(error) if error.code == "REVISION_CONFLICT" => continue,
                Err(error) => return Err(error),
            }
        }
        Err(fail("REVISION_CONFLICT"))
    })
    .await
}

fn task_mut<'a>(
    document: &'a mut AsmrDownloadsDocument,
    id: &str,
) -> Result<&'a mut AsmrDownloadTask, StoreError> {
    document
        .tasks
        .iter_mut()
        .find(|task| task.id == id)
        .ok_or(fail("ASMR_TASK_MISSING"))
}

fn touch(task: &mut AsmrDownloadTask) {
    task.revision += 1;
    task.updated_at = now().max(task.updated_at);
}

fn set_phase(task: &mut AsmrDownloadTask, phase: Phase, error: Option<&'static str>) {
    task.phase = phase;
    task.error_code = error.map(str::to_owned);
    touch(task);
}

// ---------------------------------------------------------------------------
// Worker.

/// How long to wait after the n-th failure in a row; the run stops after the last.
#[derive(Clone)]
pub(crate) struct Patience {
    pub backoff: Vec<Duration>,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            backoff: [2, 5, 10, 20, 30, 60]
                .into_iter()
                .map(Duration::from_secs)
                .collect(),
        }
    }
}

fn transient(code: &str) -> bool {
    matches!(
        code,
        "ASMR_NETWORK" | "ASMR_REQUEST_FAILED" | "ASMR_RATE_LIMITED" | "ASMR_RESPONSE_INVALID"
    )
}

enum Outcome {
    Done,
    Paused,
    Abandoned,
    /// The task was no longer queued when the worker reached it.
    Skipped,
}

struct Current {
    task_id: String,
    stop: Arc<AtomicU8>,
}

#[derive(Default)]
pub(crate) struct DesktopAsmrDownloads {
    recovered: tokio::sync::OnceCell<()>,
    running: Mutex<bool>,
    current: Mutex<Option<Current>>,
    /// Bytes written in staging per task and file, ahead of the ledger.
    live: Mutex<HashMap<(String, u64), u64>>,
    patience: Mutex<Option<Patience>>,
}

impl DesktopAsmrDownloads {
    /// Tasks that were running or queued when the last process ended come
    /// back paused: nothing downloads after a restart without a click.
    async fn recover(&self, store: &Arc<WorkbenchStore>) -> Result<(), StoreError> {
        self.recovered
            .get_or_try_init(|| async {
                let document = read_ledger(store).await?;
                let interrupted = document.tasks.iter().any(|task| {
                    matches!(
                        task.phase,
                        Phase::Queued | Phase::Downloading | Phase::Verifying | Phase::Saving
                    )
                });
                if interrupted {
                    change(store, |document| {
                        for task in &mut document.tasks {
                            if matches!(
                                task.phase,
                                Phase::Queued
                                    | Phase::Downloading
                                    | Phase::Verifying
                                    | Phase::Saving
                            ) {
                                set_phase(task, Phase::Paused, None);
                            }
                        }
                        Ok(())
                    })
                    .await?;
                }
                Ok(())
            })
            .await
            .map(|_| ())
    }

    fn stop_signal(&self, task_id: &str, signal: u8) -> bool {
        let current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        match current.as_ref() {
            Some(current) if current.task_id == task_id => {
                current.stop.store(signal, Ordering::SeqCst);
                true
            }
            _ => false,
        }
    }

    fn live_bytes(&self, task_id: &str, file_id: u64) -> Option<u64> {
        self.live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(task_id.to_owned(), file_id))
            .copied()
    }

    fn set_live(&self, task_id: &str, file_id: u64, bytes: u64) {
        self.live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert((task_id.to_owned(), file_id), bytes);
    }

    fn clear_live(&self, task_id: &str) {
        self.live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(id, _), _| id != task_id);
    }

    /// Starts the worker unless it is already running.
    pub(crate) fn kick<F: Fetch>(self: &Arc<Self>, store: Arc<WorkbenchStore>, fetch: Arc<F>) {
        {
            let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
            if *running {
                return;
            }
            *running = true;
        }
        let this = Arc::clone(self);
        tauri::async_runtime::spawn(async move { this.work(store, fetch).await });
    }

    async fn next_queued(store: &Arc<WorkbenchStore>) -> Option<String> {
        read_ledger(store).await.ok().and_then(|document| {
            document
                .tasks
                .iter()
                .filter(|task| task.phase == Phase::Queued)
                .min_by_key(|task| (task.updated_at, task.created_at))
                .map(|task| task.id.clone())
        })
    }

    async fn work<F: Fetch>(self: Arc<Self>, store: Arc<WorkbenchStore>, fetch: Arc<F>) {
        loop {
            let Some(task_id) = Self::next_queued(&store).await else {
                *self.running.lock().unwrap_or_else(|e| e.into_inner()) = false;
                // A task queued while this worker was stopping is picked up.
                if Self::next_queued(&store).await.is_some() {
                    let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
                    if !*running {
                        *running = true;
                        continue;
                    }
                }
                return;
            };
            if !self.run(&store, fetch.as_ref(), &task_id).await {
                *self.running.lock().unwrap_or_else(|e| e.into_inner()) = false;
                return;
            }
        }
    }

    /// False when the outcome could not be recorded, so the worker stops
    /// rather than pick the same queued task again.
    async fn run<F: Fetch>(&self, store: &Arc<WorkbenchStore>, fetch: &F, task_id: &str) -> bool {
        let stop = Arc::new(AtomicU8::new(RUN));
        *self.current.lock().unwrap_or_else(|e| e.into_inner()) = Some(Current {
            task_id: task_id.to_owned(),
            stop: Arc::clone(&stop),
        });
        let result = self.run_task(store, fetch, task_id, &stop).await;
        let id = task_id.to_owned();
        let recorded = change(store, move |document| {
            let task = task_mut(document, &id)?;
            match &result {
                Ok(Outcome::Done | Outcome::Skipped) => {}
                Ok(Outcome::Paused) => set_phase(task, Phase::Paused, None),
                Ok(Outcome::Abandoned) => set_phase(task, Phase::Abandoned, None),
                Err(error) if task.phase != Phase::Downloaded => {
                    set_phase(task, Phase::Error, Some(error.code))
                }
                Err(_) => {}
            }
            Ok(())
        })
        .await;
        *self.current.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.clear_live(task_id);
        recorded.is_ok()
    }

    fn patience(&self) -> Patience {
        self.patience
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or_default()
    }

    async fn run_task<F: Fetch>(
        &self,
        store: &Arc<WorkbenchStore>,
        fetch: &F,
        task_id: &str,
        stop: &AtomicU8,
    ) -> Result<Outcome, StoreError> {
        let id = task_id.to_owned();
        let started = change(store, move |document| {
            let root = document.root.clone();
            let task = task_mut(document, &id)?;
            if task.phase != Phase::Queued {
                return Ok(None);
            }
            let root = root
                .filter(|root| root.file_key == task.root_key)
                .ok_or(fail("ASMR_ROOT_CHANGED"))?;
            set_phase(task, Phase::Downloading, None);
            Ok(Some((root, task.clone())))
        })
        .await?;
        let Some((root, task)) = started else {
            return Ok(Outcome::Skipped);
        };
        let root = Arc::new(blocking(move || asmr_open_root(&root)).await?);
        let mut remote = fetch.listing(task.work_id).await?;
        let mut media = check_remote(&task, &remote)?;
        let staging = {
            let (root, id) = (Arc::clone(&root), task.id.clone());
            Arc::new(blocking(move || root.staging(&id)).await?)
        };
        let patience = self.patience();
        for file in task
            .files
            .iter()
            .filter(|f| f.state == AsmrFileState::Pending)
        {
            let outcome = self
                .fetch_file(
                    store,
                    fetch,
                    &task,
                    file,
                    &staging,
                    &mut remote,
                    &mut media,
                    stop,
                    &patience,
                )
                .await?;
            if let Some(outcome) = outcome {
                return Ok(outcome);
            }
        }
        let id = task.id.clone();
        change(store, move |document| {
            set_phase(task_mut(document, &id)?, Phase::Saving, None);
            Ok(())
        })
        .await?;
        let current = read_ledger(store).await?;
        let staged: Vec<AsmrDownloadFile> = current
            .tasks
            .iter()
            .find(|t| t.id == task.id)
            .map(|t| t.files.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|file| file.state == AsmrFileState::Staged)
            .collect();
        drop(staging);
        for file in staged {
            let (root, id, folder) = (Arc::clone(&root), task.id.clone(), task.folder.clone());
            let target = file.clone();
            blocking(move || {
                root.promote(
                    &id,
                    &folder,
                    &target.relative_path,
                    target.file_id,
                    target.size,
                    target.sha256.as_deref().unwrap_or_default(),
                )
            })
            .await?;
            let id = task.id.clone();
            change(store, move |document| {
                let task = task_mut(document, &id)?;
                if let Some(entry) = task.files.iter_mut().find(|f| f.file_id == file.file_id) {
                    entry.state = AsmrFileState::Saved;
                }
                // The ledger allows "every file saved" only on a finished task.
                if task.files.iter().all(|f| f.state == AsmrFileState::Saved) {
                    set_phase(task, Phase::Downloaded, None);
                } else {
                    touch(task);
                }
                Ok(())
            })
            .await?;
        }
        let (root_for_finish, id) = (Arc::clone(&root), task.id.clone());
        // Best effort: leftover empty folders do not make the download wrong.
        let _ = blocking(move || root_for_finish.finish(&id)).await;
        let id = task.id.clone();
        change(store, move |document| {
            let task = task_mut(document, &id)?;
            if task.phase == Phase::Downloaded {
                Ok(())
            } else if task.files.iter().all(|f| f.state == AsmrFileState::Saved) {
                set_phase(task, Phase::Downloaded, None);
                Ok(())
            } else {
                Err(fail("ASMR_STAGING_MISSING"))
            }
        })
        .await?;
        Ok(Outcome::Done)
    }

    /// Downloads one file into staging. `Some` when a pause or abandon stopped it.
    #[allow(clippy::too_many_arguments)]
    async fn fetch_file<F: Fetch>(
        &self,
        store: &Arc<WorkbenchStore>,
        fetch: &F,
        task: &AsmrDownloadTask,
        file: &AsmrDownloadFile,
        staging: &Arc<AsmrStaging>,
        remote: &mut Remote<F::Media>,
        media: &mut HashMap<u64, F::Media>,
        stop: &AtomicU8,
        patience: &Patience,
    ) -> Result<Option<Outcome>, StoreError> {
        let (size, file_id) = (file.size, file.file_id);
        let part = {
            let staging = Arc::clone(staging);
            blocking(move || staging.open(file_id, size)).await?
        };
        let (mut handle, mut offset) = match part {
            AsmrPart::Complete(sha256) => {
                record_staged(store, &task.id, file_id, size, sha256).await?;
                return Ok(None);
            }
            AsmrPart::Partial(handle, offset) => (handle, offset),
        };
        let mut failures = 0_usize;
        let mut refreshed = false;
        let mut checkpoint = Instant::now();
        let mut buffer: Vec<u8> = Vec::with_capacity(WRITE_BATCH);
        self.set_live(&task.id, file_id, offset);
        while offset < size {
            match stop.load(Ordering::SeqCst) {
                PAUSE => {
                    save_progress(store, &task.id, file_id, handle, offset).await?;
                    return Ok(Some(Outcome::Paused));
                }
                ABANDON => return Ok(Some(Outcome::Abandoned)),
                _ => {}
            }
            let source = media.get(&file_id).cloned().ok_or(fail("ASMR_FILE_GONE"))?;
            let mut body = match fetch.open(&source, offset).await {
                Ok(body) => body,
                Err(error)
                    if matches!(error.code, "ASMR_REFUSED" | "ASMR_NOT_FOUND") && !refreshed =>
                {
                    // Stream addresses expire; read the work's tracks again once.
                    refreshed = true;
                    *remote = fetch.listing(task.work_id).await?;
                    *media = check_remote(task, remote)?;
                    continue;
                }
                Err(error) if transient(error.code) => {
                    failures += 1;
                    wait(patience, failures, stop, error).await?;
                    continue;
                }
                Err(error) => return Err(error),
            };
            if body.total() != size {
                return Err(fail("ASMR_SOURCE_CHANGED"));
            }
            let mut broken = None;
            loop {
                match body.chunk().await {
                    Ok(Some(bytes)) => {
                        if offset + (buffer.len() + bytes.len()) as u64 > size {
                            return Err(fail("ASMR_SOURCE_CHANGED"));
                        }
                        buffer.extend_from_slice(&bytes);
                        if buffer.len() >= WRITE_BATCH {
                            (handle, buffer) = write(handle, buffer).await?;
                            offset = self.after_write(&task.id, file_id, offset, &mut buffer);
                            failures = 0;
                        }
                        if stop.load(Ordering::SeqCst) != RUN {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        broken = Some(error);
                        break;
                    }
                }
            }
            if !buffer.is_empty() {
                (handle, buffer) = write(handle, buffer).await?;
                offset = self.after_write(&task.id, file_id, offset, &mut buffer);
                failures = 0;
            }
            if checkpoint.elapsed() >= CHECKPOINT_EVERY && offset < size {
                handle = save_progress_keep(store, &task.id, file_id, handle, offset).await?;
                checkpoint = Instant::now();
            }
            if let Some(error) = broken {
                if !transient(error.code) {
                    return Err(error);
                }
                failures += 1;
                wait(patience, failures, stop, error).await?;
            }
        }
        drop(handle);
        let sha256 = {
            let staging = Arc::clone(staging);
            blocking(move || staging.complete(file_id, size)).await?
        };
        record_staged(store, &task.id, file_id, size, sha256).await?;
        Ok(None)
    }

    fn after_write(&self, task_id: &str, file_id: u64, offset: u64, buffer: &mut Vec<u8>) -> u64 {
        let next = offset + buffer.len() as u64;
        buffer.clear();
        self.set_live(task_id, file_id, next);
        next
    }
}

async fn wait(
    patience: &Patience,
    failures: usize,
    stop: &AtomicU8,
    error: StoreError,
) -> Result<(), StoreError> {
    let Some(delay) = patience.backoff.get(failures - 1).copied() else {
        return Err(error);
    };
    let until = Instant::now() + delay;
    while Instant::now() < until {
        if stop.load(Ordering::SeqCst) != RUN {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50).min(delay)).await;
    }
    Ok(())
}

async fn write(
    mut handle: std::fs::File,
    buffer: Vec<u8>,
) -> Result<(std::fs::File, Vec<u8>), StoreError> {
    blocking(move || {
        asmr_write(&mut handle, &buffer)?;
        Ok((handle, buffer))
    })
    .await
}

/// Makes the bytes durable, then records them; returns the handle.
async fn save_progress_keep(
    store: &Arc<WorkbenchStore>,
    task_id: &str,
    file_id: u64,
    handle: std::fs::File,
    offset: u64,
) -> Result<std::fs::File, StoreError> {
    let mut handle = handle;
    handle = blocking(move || {
        asmr_flush(&mut handle)?;
        Ok(handle)
    })
    .await?;
    let id = task_id.to_owned();
    change(store, move |document| {
        let task = task_mut(document, &id)?;
        if let Some(entry) = task.files.iter_mut().find(|f| f.file_id == file_id) {
            entry.received = offset.min(entry.size);
        }
        task.updated_at = now().max(task.updated_at);
        Ok(())
    })
    .await?;
    Ok(handle)
}

async fn save_progress(
    store: &Arc<WorkbenchStore>,
    task_id: &str,
    file_id: u64,
    handle: std::fs::File,
    offset: u64,
) -> Result<(), StoreError> {
    save_progress_keep(store, task_id, file_id, handle, offset)
        .await
        .map(drop)
}

async fn record_staged(
    store: &Arc<WorkbenchStore>,
    task_id: &str,
    file_id: u64,
    size: u64,
    sha256: String,
) -> Result<(), StoreError> {
    let id = task_id.to_owned();
    change(store, move |document| {
        let task = task_mut(document, &id)?;
        let entry = task
            .files
            .iter_mut()
            .find(|f| f.file_id == file_id)
            .ok_or(fail("ASMR_TASK_MISSING"))?;
        entry.received = size;
        entry.sha256 = Some(sha256.clone());
        entry.state = AsmrFileState::Staged;
        touch(task);
        Ok(())
    })
    .await
}

/// Media for every unfinished file, after checking that the site still lists
/// each with the same size.
fn check_remote<M: Clone>(
    task: &AsmrDownloadTask,
    remote: &Remote<M>,
) -> Result<HashMap<u64, M>, StoreError> {
    let listed: HashMap<u64, &RemoteFile<M>> = remote
        .files
        .iter()
        .filter_map(|file| file.file_id.map(|id| (id, file)))
        .collect();
    let mut media = HashMap::new();
    for file in task
        .files
        .iter()
        .filter(|f| f.state == AsmrFileState::Pending)
    {
        let entry = listed.get(&file.file_id).ok_or(fail("ASMR_FILE_GONE"))?;
        if entry.size != Some(file.size) {
            return Err(fail("ASMR_SOURCE_CHANGED"));
        }
        if file.size > 0 {
            media.insert(
                file.file_id,
                entry.media.clone().ok_or(fail("ASMR_FILE_GONE"))?,
            );
        }
    }
    Ok(media)
}

// ---------------------------------------------------------------------------
// Planning and views.

fn new_task_id(work_id: u64) -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(work_id);
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0),
    );
    format!("a{:016x}", hasher.finish())
}

/// A new task for the ticked files, leaving out files an earlier download of
/// the same work already saved.
pub(crate) fn plan_task<M>(
    document: &AsmrDownloadsDocument,
    work_id: u64,
    file_ids: &[u64],
    remote: &Remote<M>,
) -> Result<AsmrDownloadTask, StoreError> {
    let root = document.root.as_ref().ok_or(fail("ASMR_ROOT_REQUIRED"))?;
    if work_id == 0 || file_ids.is_empty() || file_ids.len() > MAX_ASMR_TASK_FILES {
        return Err(fail("ASMR_INVALID_INPUT"));
    }
    let earlier: Vec<&AsmrDownloadTask> = document
        .tasks
        .iter()
        .filter(|task| task.work_id == work_id)
        .collect();
    if earlier
        .iter()
        .any(|task| !matches!(task.phase, Phase::Downloaded | Phase::Abandoned))
    {
        return Err(fail("ASMR_TASK_EXISTS"));
    }
    if document.tasks.len() >= MAX_ASMR_TASKS {
        return Err(fail("ASMR_QUEUE_FULL"));
    }
    let saved: HashSet<u64> = earlier
        .iter()
        .filter(|task| task.phase == Phase::Downloaded && task.root_key == root.file_key)
        .flat_map(|task| task.files.iter().map(|file| file.file_id))
        .collect();
    let paths = remote.paths();
    let wanted: HashSet<u64> = file_ids.iter().copied().collect();
    let mut files = Vec::new();
    for (file, path) in remote.files.iter().zip(paths) {
        let Some(id) = file.file_id.filter(|id| wanted.contains(id)) else {
            continue;
        };
        if saved.contains(&id) {
            continue;
        }
        files.push(AsmrDownloadFile {
            file_id: id,
            relative_path: path,
            size: file.size.ok_or(fail("ASMR_INVALID_INPUT"))?,
            received: 0,
            sha256: None,
            state: AsmrFileState::Pending,
        });
    }
    let known: HashSet<u64> = remote.files.iter().filter_map(|f| f.file_id).collect();
    if !wanted.iter().all(|id| known.contains(id)) {
        return Err(fail("ASMR_INVALID_INPUT"));
    }
    if files.is_empty() {
        return Err(fail("ASMR_ALREADY_DOWNLOADED"));
    }
    let folder = earlier
        .iter()
        .find(|task| task.root_key == root.file_key)
        .map(|task| task.folder.clone())
        .unwrap_or_else(|| asmr_work_folder(&remote.code, &remote.title));
    let at = now();
    Ok(AsmrDownloadTask {
        id: new_task_id(work_id),
        revision: 1,
        work_id,
        code: remote.code.chars().take(32).collect(),
        title: remote.title.chars().take(500).collect(),
        folder,
        root_key: root.file_key.clone(),
        phase: Phase::Queued,
        error_code: None,
        files,
        created_at: at,
        updated_at: at,
    })
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AsmrTaskView {
    id: String,
    work_id: u64,
    code: String,
    title: String,
    folder: String,
    phase: Phase,
    error_code: Option<String>,
    files_done: usize,
    files_total: usize,
    bytes_done: u64,
    bytes_total: u64,
    created_at: u64,
    updated_at: u64,
    actions: Vec<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AsmrDownloadsView {
    root: Option<String>,
    suggested_root: Option<String>,
    tasks: Vec<AsmrTaskView>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AsmrWorkDownloads {
    saved_file_ids: Vec<u64>,
    /// Files of an unfinished task of this work.
    queued_file_ids: Vec<u64>,
    root: Option<String>,
}

fn actions(phase: Phase) -> Vec<&'static str> {
    match phase {
        Phase::Queued | Phase::Downloading | Phase::Verifying | Phase::Saving => {
            vec!["pause", "abandon"]
        }
        Phase::Paused => vec!["resume", "abandon"],
        Phase::Error => vec!["retry", "abandon"],
        Phase::Abandoned => vec!["cleanup"],
        Phase::Downloaded => vec!["reveal"],
    }
}

fn display(path: &str) -> String {
    path.strip_prefix(r"\\?\").unwrap_or(path).to_owned()
}

impl DesktopAsmrDownloads {
    fn view(
        &self,
        document: &AsmrDownloadsDocument,
        suggested_root: Option<String>,
    ) -> AsmrDownloadsView {
        let mut tasks: Vec<AsmrTaskView> = document
            .tasks
            .iter()
            .map(|task| {
                let bytes_done = task
                    .files
                    .iter()
                    .map(|file| match file.state {
                        AsmrFileState::Pending => self
                            .live_bytes(&task.id, file.file_id)
                            .unwrap_or(file.received)
                            .max(file.received)
                            .min(file.size),
                        _ => file.size,
                    })
                    .sum();
                AsmrTaskView {
                    id: task.id.clone(),
                    work_id: task.work_id,
                    code: task.code.clone(),
                    title: task.title.clone(),
                    folder: task.folder.clone(),
                    phase: task.phase,
                    error_code: task.error_code.clone(),
                    files_done: task
                        .files
                        .iter()
                        .filter(|file| file.state != AsmrFileState::Pending)
                        .count(),
                    files_total: task.files.len(),
                    bytes_done,
                    bytes_total: task.files.iter().map(|file| file.size).sum(),
                    created_at: task.created_at,
                    updated_at: task.updated_at,
                    actions: actions(task.phase),
                }
            })
            .collect();
        tasks.sort_by_key(|task| std::cmp::Reverse(task.created_at));
        AsmrDownloadsView {
            root: document.root.as_ref().map(|root| display(&root.path)),
            suggested_root: if document.root.is_none() {
                suggested_root
            } else {
                None
            },
            tasks,
        }
    }
}

/// `ASMR下载` beside the comic library, when one is chosen.
fn suggestion(store: &WorkbenchStore) -> Option<PathBuf> {
    let library = store.read_library().ok()?.value.root?;
    let path = PathBuf::from(display(&library.path));
    Some(path.parent()?.join(SUGGESTED_NAME))
}

// ---------------------------------------------------------------------------
// Commands.

async fn open_store(state: &Arc<DesktopStore>) -> Result<Arc<WorkbenchStore>, StoreError> {
    let state = Arc::clone(state);
    blocking(move || state.open()).await
}

async fn prepared(
    downloads: &Arc<DesktopAsmrDownloads>,
    store: &State<'_, Arc<DesktopStore>>,
) -> Result<Arc<WorkbenchStore>, StoreError> {
    let store = open_store(store.inner()).await?;
    downloads.recover(&store).await?;
    Ok(store)
}

async fn view_of(
    downloads: &DesktopAsmrDownloads,
    store: &Arc<WorkbenchStore>,
) -> Result<AsmrDownloadsView, StoreError> {
    let reader = Arc::clone(store);
    let (document, suggested) = blocking(move || {
        Ok((
            reader.read_asmr_downloads()?.value,
            suggestion(&reader).map(|path| path.to_string_lossy().into_owned()),
        ))
    })
    .await?;
    Ok(downloads.view(&document, suggested))
}

fn site<R: Runtime>(app: &AppHandle<R>) -> Arc<SiteFetch> {
    Arc::new(SiteFetch {
        asmr: Arc::clone(app.state::<Arc<DesktopAsmr>>().inner()),
    })
}

#[tauri::command]
pub(crate) async fn asmr_downloads_read<R: Runtime>(
    window: WebviewWindow<R>,
    downloads: State<'_, Arc<DesktopAsmrDownloads>>,
    store: State<'_, Arc<DesktopStore>>,
) -> Result<AsmrDownloadsView, StoreError> {
    require_main(window.label())?;
    let store = prepared(downloads.inner(), &store).await?;
    view_of(downloads.inner(), &store).await
}

#[tauri::command]
pub(crate) async fn asmr_download_work<R: Runtime>(
    window: WebviewWindow<R>,
    downloads: State<'_, Arc<DesktopAsmrDownloads>>,
    store: State<'_, Arc<DesktopStore>>,
    work_id: u64,
) -> Result<AsmrWorkDownloads, StoreError> {
    require_main(window.label())?;
    let store = prepared(downloads.inner(), &store).await?;
    let document = read_ledger(&store).await?;
    let mut saved = Vec::new();
    let mut queued = Vec::new();
    for task in document.tasks.iter().filter(|task| task.work_id == work_id) {
        match task.phase {
            Phase::Downloaded => saved.extend(task.files.iter().map(|f| f.file_id)),
            Phase::Abandoned => {}
            _ => queued.extend(task.files.iter().map(|f| f.file_id)),
        }
    }
    Ok(AsmrWorkDownloads {
        saved_file_ids: saved,
        queued_file_ids: queued,
        root: document.root.as_ref().map(|root| display(&root.path)),
    })
}

async fn set_root(
    store: &Arc<WorkbenchStore>,
    path: PathBuf,
    create: bool,
) -> Result<(), StoreError> {
    let root = blocking(move || asmr_prepare_root(&path, create)).await?;
    change(store, move |document| {
        let unfinished = document
            .tasks
            .iter()
            .any(|task| !matches!(task.phase, Phase::Downloaded | Phase::Abandoned));
        if unfinished && document.root.as_ref() != Some(&root) {
            return Err(fail("ASMR_ROOT_BUSY"));
        }
        document.root = Some(root.clone());
        Ok(())
    })
    .await
}

/// Uses (and creates) `ASMR下载` beside the comic library.
#[tauri::command]
pub(crate) async fn asmr_download_root_suggested<R: Runtime>(
    window: WebviewWindow<R>,
    downloads: State<'_, Arc<DesktopAsmrDownloads>>,
    store: State<'_, Arc<DesktopStore>>,
) -> Result<AsmrDownloadsView, StoreError> {
    require_main(window.label())?;
    let store = prepared(downloads.inner(), &store).await?;
    let reader = Arc::clone(&store);
    let path = blocking(move || suggestion(&reader).ok_or(fail("ASMR_ROOT_REQUIRED"))).await?;
    set_root(&store, path, true).await?;
    view_of(downloads.inner(), &store).await
}

#[tauri::command]
pub(crate) async fn asmr_download_root_choose<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    downloads: State<'_, Arc<DesktopAsmrDownloads>>,
    store: State<'_, Arc<DesktopStore>>,
) -> Result<Option<AsmrDownloadsView>, StoreError> {
    use tauri_plugin_dialog::DialogExt;
    require_main(window.label())?;
    let store = prepared(downloads.inner(), &store).await?;
    let picker = window.clone();
    let selected = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("选择 ASMR 下载文件夹")
            .set_parent(&picker)
            .blocking_pick_folder()
            .map(|selected| selected.into_path().map_err(|_| fail("ASMR_ROOT_INVALID")))
            .transpose()
    })
    .await
    .map_err(|_| fail("ASMR_ROOT_INVALID"))??;
    let Some(path) = selected else {
        return Ok(None);
    };
    set_root(&store, path, false).await?;
    view_of(downloads.inner(), &store).await.map(Some)
}

#[tauri::command]
pub(crate) async fn asmr_download_start<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    downloads: State<'_, Arc<DesktopAsmrDownloads>>,
    store: State<'_, Arc<DesktopStore>>,
    work_id: u64,
    file_ids: Vec<u64>,
) -> Result<AsmrDownloadsView, StoreError> {
    require_main(window.label())?;
    let store = prepared(downloads.inner(), &store).await?;
    let fetch = site(&app);
    start(downloads.inner(), &store, fetch, work_id, file_ids).await?;
    view_of(downloads.inner(), &store).await
}

pub(crate) async fn start<F: Fetch>(
    downloads: &Arc<DesktopAsmrDownloads>,
    store: &Arc<WorkbenchStore>,
    fetch: Arc<F>,
    work_id: u64,
    file_ids: Vec<u64>,
) -> Result<String, StoreError> {
    if read_ledger(store).await?.root.is_none() {
        return Err(fail("ASMR_ROOT_REQUIRED"));
    }
    let remote = fetch.listing(work_id).await?;
    let id = change(store, move |document| {
        let task = plan_task(document, work_id, &file_ids, &remote)?;
        let id = task.id.clone();
        document.tasks.push(task);
        Ok(id)
    })
    .await?;
    downloads.kick(Arc::clone(store), fetch);
    Ok(id)
}

#[tauri::command]
pub(crate) async fn asmr_download_control<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    downloads: State<'_, Arc<DesktopAsmrDownloads>>,
    store: State<'_, Arc<DesktopStore>>,
    task_id: String,
    action: String,
) -> Result<AsmrDownloadsView, StoreError> {
    require_main(window.label())?;
    let store = prepared(downloads.inner(), &store).await?;
    if action == "reveal" {
        reveal(&store, &task_id).await?;
    } else {
        control(downloads.inner(), &store, site(&app), &task_id, &action).await?;
    }
    view_of(downloads.inner(), &store).await
}

pub(crate) async fn control<F: Fetch>(
    downloads: &Arc<DesktopAsmrDownloads>,
    store: &Arc<WorkbenchStore>,
    fetch: Arc<F>,
    task_id: &str,
    action: &str,
) -> Result<(), StoreError> {
    let document = read_ledger(store).await?;
    let task = document
        .tasks
        .iter()
        .find(|task| task.id == task_id)
        .ok_or(fail("ASMR_TASK_MISSING"))?;
    if !actions(task.phase).contains(&action) {
        return Err(fail("ASMR_ACTION_UNAVAILABLE"));
    }
    let id = task_id.to_owned();
    match action {
        "pause" | "abandon" => {
            let abandon = action == "abandon";
            let signal = if abandon { ABANDON } else { PAUSE };
            // A running task stops itself at its next step and records the phase.
            if !downloads.stop_signal(task_id, signal) {
                let phase = if abandon {
                    Phase::Abandoned
                } else {
                    Phase::Paused
                };
                change(store, move |document| {
                    let task = task_mut(document, &id)?;
                    if task.phase == Phase::Queued || abandon {
                        set_phase(task, phase, None);
                    }
                    Ok(())
                })
                .await?;
            }
        }
        "resume" | "retry" => {
            change(store, move |document| {
                set_phase(task_mut(document, &id)?, Phase::Queued, None);
                Ok(())
            })
            .await?;
            downloads.kick(Arc::clone(store), fetch);
        }
        "cleanup" => {
            let root = document.root.clone().ok_or(fail("ASMR_ROOT_REQUIRED"))?;
            if root.file_key != task.root_key {
                return Err(fail("ASMR_ROOT_CHANGED"));
            }
            let ids: Vec<u64> = task.files.iter().map(|file| file.file_id).collect();
            let staging_id = task.id.clone();
            blocking(move || asmr_open_root(&root)?.cleanup(&staging_id, &ids)).await?;
            change(store, move |document| {
                document
                    .tasks
                    .retain(|task| !(task.id == id && task.phase == Phase::Abandoned));
                Ok(())
            })
            .await?;
        }
        _ => return Err(fail("ASMR_ACTION_UNAVAILABLE")),
    }
    Ok(())
}

async fn reveal(store: &Arc<WorkbenchStore>, task_id: &str) -> Result<(), StoreError> {
    let document = read_ledger(store).await?;
    let root = document.root.clone().ok_or(fail("ASMR_ROOT_REQUIRED"))?;
    let task = document
        .tasks
        .iter()
        .find(|task| task.id == task_id)
        .ok_or(fail("ASMR_TASK_MISSING"))?;
    if task.phase != Phase::Downloaded {
        return Err(fail("ASMR_ACTION_UNAVAILABLE"));
    }
    if root.file_key != task.root_key {
        return Err(fail("ASMR_ROOT_CHANGED"));
    }
    let folder = task.folder.clone();
    blocking(move || {
        // Confirms the bound root before handing a path to the shell.
        drop(asmr_open_root(&root)?);
        crate::library::reveal_location(&Path::new(&root.path).join(folder))
    })
    .await
}

/// For tests: shorter waits after failures.
#[cfg(test)]
pub(crate) fn set_patience(downloads: &DesktopAsmrDownloads, patience: Patience) {
    *downloads.patience.lock().unwrap() = Some(patience);
}

#[cfg(test)]
pub(crate) fn current_task(downloads: &DesktopAsmrDownloads) -> Option<String> {
    downloads
        .current
        .lock()
        .unwrap()
        .as_ref()
        .map(|current| current.task_id.clone())
}

#[cfg(test)]
pub(crate) fn is_running(downloads: &DesktopAsmrDownloads) -> bool {
    *downloads.running.lock().unwrap()
}

#[cfg(test)]
#[path = "asmr_downloads_tests.rs"]
mod tests;
