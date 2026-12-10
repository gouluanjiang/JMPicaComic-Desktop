mod accounts;
mod asmr;
mod asmr_downloads;
mod asmr_lyrics;
mod browsing_markers;
mod discovery;
mod downloads;
mod history;
mod library;
mod library_recycle;
mod reader;
mod reader_windows;
mod updater;

use accounts::DesktopAccounts;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tauri::{AppHandle, Builder, Manager, Runtime, State, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;
use workbench_storage::{
    background_from_path, BackgroundSelection, Booklists, Document, StoreError,
    WorkbenchPreferences, WorkbenchStore,
};

struct DesktopStore {
    root: Result<PathBuf, StoreError>,
    cached: Mutex<Option<Arc<WorkbenchStore>>>,
}

impl DesktopStore {
    fn new(root: Result<PathBuf, StoreError>) -> Self {
        Self {
            root,
            cached: Mutex::new(None),
        }
    }

    // Only called from a blocking worker. Failed opens remain retryable.
    fn open(&self) -> Result<Arc<WorkbenchStore>, StoreError> {
        let root = self.root.as_ref().map_err(|error| *error)?;
        let mut cached = self.cached.lock().map_err(|_| StoreError {
            code: "STORE_UNAVAILABLE",
        })?;
        if let Some(store) = cached.as_ref() {
            return Ok(Arc::clone(store));
        }
        let store = Arc::new(WorkbenchStore::open(root)?);
        // Keep the cache mutex until cleanup has finished, then publish this
        // same instance to both document readers. Account startup must not race
        // an independent cleanup instance against their first file-lock read.
        // Failed cleanup preserves legacy data but never blocks document access
        // or repeats automatically after this successful store initialization.
        let _cleanup = store.cleanup_legacy_cover_cache();
        *cached = Some(Arc::clone(&store));
        Ok(store)
    }
}

async fn with_store<T, F>(state: Arc<DesktopStore>, operation: F) -> Result<T, StoreError>
where
    T: Send + 'static,
    F: FnOnce(&WorkbenchStore) -> Result<T, StoreError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        // Own both Arcs until the operation has actually finished, even if its
        // waiting IPC future is dropped when a window closes.
        let store = state.open()?;
        operation(&store)
    })
    .await
    .map_err(|_| StoreError {
        code: "STORE_UNAVAILABLE",
    })?
}

fn require_main(label: &str) -> Result<(), StoreError> {
    if label == "main" {
        Ok(())
    } else {
        Err(StoreError { code: "FORBIDDEN" })
    }
}

#[tauri::command]
async fn read_preferences<R: Runtime>(
    window: WebviewWindow<R>,
    store: State<'_, Arc<DesktopStore>>,
) -> Result<Document<WorkbenchPreferences>, StoreError> {
    require_main(window.label())?;
    with_store(Arc::clone(store.inner()), WorkbenchStore::read_preferences).await
}

#[tauri::command]
async fn write_preferences<R: Runtime>(
    window: WebviewWindow<R>,
    store: State<'_, Arc<DesktopStore>>,
    expected_revision: u64,
    value: WorkbenchPreferences,
) -> Result<Document<WorkbenchPreferences>, StoreError> {
    require_main(window.label())?;
    with_store(Arc::clone(store.inner()), move |store| {
        store.write_preferences(expected_revision, value)
    })
    .await
}

#[tauri::command]
async fn read_booklists<R: Runtime>(
    window: WebviewWindow<R>,
    store: State<'_, Arc<DesktopStore>>,
) -> Result<Document<Booklists>, StoreError> {
    require_main(window.label())?;
    with_store(Arc::clone(store.inner()), WorkbenchStore::read_booklists).await
}

#[tauri::command]
async fn write_booklists<R: Runtime>(
    window: WebviewWindow<R>,
    store: State<'_, Arc<DesktopStore>>,
    expected_revision: u64,
    value: Booklists,
) -> Result<Document<Booklists>, StoreError> {
    require_main(window.label())?;
    with_store(Arc::clone(store.inner()), move |store| {
        store.write_booklists(expected_revision, value)
    })
    .await
}

#[tauri::command]
async fn choose_background<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
) -> Result<Option<BackgroundSelection>, StoreError> {
    require_main(window.label())?;
    // The blocking OS dialog runs off the UI thread; JS never supplies a path.
    tauri::async_runtime::spawn_blocking(move || {
        let selection = app
            .dialog()
            .file()
            .set_title("选择工作台背景")
            .add_filter("背景图片", &["png", "jpg", "jpeg", "webp"])
            .set_parent(&window)
            .blocking_pick_file();
        selection
            .map(|file| {
                let path = file.into_path().map_err(|_| StoreError {
                    code: "BACKGROUND_PATH_INVALID",
                })?;
                background_from_path(&path)
            })
            .transpose()
    })
    .await
    .map_err(|_| StoreError {
        code: "BACKGROUND_PICKER_FAILED",
    })?
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkbenchInfo {
    version: &'static str,
    revision: Option<&'static str>,
    platform: &'static str,
}

#[tauri::command]
fn workbench_info<R: Runtime>(window: WebviewWindow<R>) -> Result<WorkbenchInfo, StoreError> {
    require_main(window.label())?;
    Ok(WorkbenchInfo {
        version: env!("CARGO_PKG_VERSION"),
        revision: option_env!("MANGAMONITOR_BUILD_REVISION")
            .filter(|value| value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit())),
        platform: std::env::consts::OS,
    })
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceHostHealth {
    host: String,
    last_success_ms: Option<u64>,
    last_failure_ms: Option<u64>,
    last_failure_code: Option<String>,
    consecutive_failures: u64,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceNetworkHealth {
    preferred_jm_host: &'static str,
    hosts: Vec<SourceHostHealth>,
}

/// Hostnames and closed error codes only, from this run.
#[tauri::command]
fn source_network_health<R: Runtime>(
    window: WebviewWindow<R>,
) -> Result<SourceNetworkHealth, StoreError> {
    require_main(window.label())?;
    Ok(SourceNetworkHealth {
        preferred_jm_host: source_network::preferred_jm_api_host(),
        hosts: source_network::host_health()
            .into_iter()
            .map(|(host, health)| SourceHostHealth {
                host,
                last_success_ms: health.last_success_ms,
                last_failure_ms: health.last_failure_ms,
                last_failure_code: health.last_failure_code,
                consecutive_failures: health.consecutive_failures,
            })
            .collect(),
    })
}

fn app_builder<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder
        .manage(Arc::new(library::DesktopLibrary::default()))
        .manage(Arc::new(downloads::DesktopDownloads::default()))
        .manage(Arc::new(reader_windows::ReaderWindows::default()))
        .manage(Arc::new(updater::DesktopUpdater::default()))
        .manage(Arc::new(asmr::DesktopAsmr::default()))
        .manage(Arc::new(asmr_downloads::DesktopAsmrDownloads::default()))
        .manage(Arc::new(asmr_lyrics::DesktopLyrics::default()))
        .on_window_event(|window, event| {
            // The subtitle window is not a reader window.
            if window.label() == asmr_lyrics::LYRICS_LABEL {
                asmr_lyrics::window_event(window, event);
            } else {
                reader_windows::window_event(window, event);
            }
        })
        .register_asynchronous_uri_scheme_protocol(asmr::MEDIA_SCHEME, asmr::media_protocol)
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            browsing_markers::browsing_markers_read,
            browsing_markers::browsing_markers_write,
            library_recycle::library_recycle,
            history::history_read,
            history::history_record,
            history::history_clear,
            history::history_set_enabled,
            read_preferences,
            write_preferences,
            read_booklists,
            write_booklists,
            choose_background,
            workbench_info,
            source_network_health,
            updater::workbench_update_check,
            updater::workbench_update_install,
            asmr::asmr_works,
            asmr::asmr_popular,
            asmr::asmr_search,
            asmr::asmr_related,
            asmr::asmr_index,
            asmr::asmr_work,
            asmr::asmr_cover,
            asmr::asmr_subtitle,
            asmr::asmr_account,
            asmr::asmr_login,
            asmr::asmr_logout,
            asmr::asmr_reviews,
            asmr::asmr_playlists,
            asmr::asmr_playlist_works,
            asmr::asmr_review_set,
            asmr::asmr_review_delete,
            asmr::asmr_work_playlists,
            asmr::asmr_playlist_change,
            asmr::asmr_playlist_create,
            asmr::asmr_playlist_edit,
            asmr::asmr_playlist_delete,
            asmr_downloads::asmr_downloads_read,
            asmr_downloads::asmr_download_work,
            asmr_downloads::asmr_download_root_suggested,
            asmr_downloads::asmr_download_root_choose,
            asmr_downloads::asmr_download_start,
            asmr_downloads::asmr_download_control,
            asmr_lyrics::asmr_lyrics_open,
            asmr_lyrics::asmr_lyrics_hide,
            asmr_lyrics::asmr_lyrics_close,
            asmr_lyrics::asmr_lyrics_line,
            asmr_lyrics::asmr_lyrics_current,
            reader::reader_open,
            reader::reader_cancel_open,
            reader::reader_chapter,
            reader::reader_page,
            reader::reader_save_position,
            reader::reader_close,
            reader::reader_fullscreen,
            reader_windows::reader_window_open,
            reader_windows::reader_window_context,
            reader_windows::reader_window_pin,
            reader_windows::reader_window_show_main,
            reader_windows::reader_window_download,
            reader_windows::reader_window_close,
            reader_windows::reader_main_ready,
            reader_windows::reader_main_close,
            discovery::discovery_read,
            discovery::discovery_progress,
            discovery::discovery_start,
            discovery::special_read,
            discovery::special_set,
            discovery::special_mark_read,
            discovery::special_progress,
            discovery::special_start,
            discovery::special_cancel,
            discovery::discovery_start_unfinished,
            discovery::discovery_cancel,
            discovery::recent_check_start,
            discovery::recent_check_progress,
            discovery::recent_check_cancel,
            downloads::jm_download_prepare,
            downloads::jm_download_confirm,
            downloads::jm_download_read,
            downloads::download_inventory_read,
            downloads::jm_download_control,
            downloads::jm_download_batch_prepare,
            downloads::jm_download_batch_confirm,
            downloads::jm_download_selection_confirm,
            downloads::jm_download_batch_cancel,
            downloads::jm_download_pause_all,
            downloads::jm_download_resume_many,
            downloads::jm_download_history_remove,
            downloads::jm_download_root_verify,
            library::library_read,
            library::library_choose,
            library::library_import_paths,
            library::library_scan,
            library::library_cover,
            library::library_reveal,
            accounts::source_accounts,
            accounts::source_login,
            accounts::source_logout,
            accounts::source_query,
            accounts::source_rank_options,
            accounts::source_catalog,
            accounts::source_favorite,
            accounts::source_cover,
            accounts::source_following,
            accounts::source_author_policy,
            accounts::source_recent_history,
            accounts::source_author_known_works,
            accounts::source_follow,
        ])
}

fn trusted_navigation(url: &tauri::Url, development: bool) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let bundled = match url.scheme() {
        "tauri" => url.host_str() == Some("localhost") && url.port().is_none(),
        "http" | "https" => url.host_str() == Some("tauri.localhost") && url.port().is_none(),
        _ => false,
    };
    bundled
        || (development
            && url.scheme() == "http"
            && url.host_str() == Some("127.0.0.1")
            && url.port() == Some(4173))
}

pub fn run() {
    app_builder(Builder::default())
        .setup(|app| {
            // Keep the window available when storage is inaccessible. The first
            // IPC read initializes it on a worker and returns a sanitized error.
            let root = app.path().app_data_dir().map_err(|_| StoreError {
                code: "APP_DATA_UNAVAILABLE",
            });
            if let Ok(root) = &root {
                source_network::set_health_log(root.join("diagnostics").join("source-health.log"));
            }
            app.manage(Arc::new(DesktopStore::new(root.clone())));
            app.manage(Arc::new(DesktopAccounts::new(root)));
            let window_config = app
                .config()
                .app
                .windows
                .iter()
                .find(|window| window.label == "main")
                .ok_or_else(|| std::io::Error::other("MAIN_WINDOW_MISSING"))?;
            WebviewWindowBuilder::from_config(app, window_config)?
                .on_navigation(|url| trusted_navigation(url, cfg!(dev)))
                .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
                .on_download(|_, _| false)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to run the development workbench");
}

#[cfg(test)]
mod tests;
