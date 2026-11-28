use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use fontdb::Source;
use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use tauri::{Manager, ipc::Channel};
use tauri_plugin_updater::UpdaterExt;

use crate::catalogue::{self, CatalogueInspectionError, FontCatalogueStore};
use crate::dto::{
    AppUpdateEvent, AppUpdateInfo, CommandError, FontCatalogue, FontFaceInspection,
    FontGlyphOutline, FontGlyphOutlineRequest, FontParserJsonEvent, FontParserJsonRequest,
    FontRemovalReport, GoogleFontFamilyDetails, GoogleFontInstallResult, GoogleFontPage,
    GoogleFontPageRequest, GoogleFontPreview, GoogleFontUninstallResult, InstallGoogleFontRequest,
    ManagedFontInventory, ManagedFontSummary, ManagedStorageStatus, QuarantinedFontSummary,
    RefusedFontRemoval, UninstallGoogleFontRequest, ValidatedLocalFont,
};
use crate::font_identity::{IdentityKind, is_well_formed};
use crate::font_inspection::{self, CancelToken, FontInspectionError, ParserJsonSnapshot};
use crate::font_platform;
use crate::google_fonts::{self, GoogleFontsError};
use crate::local_fonts::{self, LocalFontError};
use crate::local_import::{self, ImportOutcome, ImportPlan};
use crate::managed_installations::ManagedInstallationRepository;
use crate::managed_ownership;
use crate::managed_storage::ManagedStorage;
use crate::managed_uninstall;
use crate::preferences::{self, LoadedPreferences, Preferences};
use crate::release_notes::{self, ReleaseNotesError};

const MAX_GLYPH_VARIATIONS: usize = 64;
/// Longest caller-generated export ID accepted for a parser snapshot.
const MAX_EXPORT_ID_LENGTH: usize = 64;
/// Bytes per streamed parser-snapshot chunk. A snapshot crosses IPC in pieces this size
/// rather than as one string, so a large document never becomes one oversized payload.
const PARSER_JSON_CHUNK_BYTES: usize = 256 * 1024;
/// Most parser exports allowed to run at once.
const MAX_ACTIVE_PARSER_EXPORTS: usize = 8;

#[derive(Default)]
pub struct CatalogueState {
    store: Mutex<Option<FontCatalogueStore>>,
}

/// The one catalogue scan allowed to run at a time.
pub type CatalogueScans = SingleFlight<Result<FontCatalogue, CommandError>>;

/// A run in progress, which every request that joins it awaits and gets a copy of.
type SharedRun<T> = Shared<BoxFuture<'static, T>>;

/// Runs one piece of work at a time and hands its result to everyone who asked while it ran.
///
/// A scan walks every font folder and parses every face, and a rescan is easy to ask for twice:
/// the shortcut, the rescan after an install, a mod's request and a reloaded window can all land
/// while one is still going. Each of those now gets the running scan's result instead of starting
/// another beside it. A request made after a run finished starts a new one.
pub struct SingleFlight<T> {
    running: Arc<Mutex<Option<SharedRun<T>>>>,
}

impl<T> Default for SingleFlight<T> {
    fn default() -> Self {
        Self {
            running: Arc::new(Mutex::new(None)),
        }
    }
}

impl<T: Clone + Send + Sync + 'static> SingleFlight<T> {
    /// Joins the run in progress, or starts one from `start` when nothing is running. `start` is
    /// called only to begin a run, so a request that joins one costs nothing but the wait.
    fn run<F>(&self, start: impl FnOnce() -> F) -> SharedRun<T>
    where
        F: Future<Output = T> + Send + 'static,
    {
        let mut running = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(run) = running.as_ref() {
            return run.clone();
        }

        let work = start();
        let slot = Arc::clone(&self.running);
        let run = async move {
            let output = work.await;
            // Emptied before the result is handed out, so a request from here on starts a run of
            // its own rather than joining one that has already ended.
            *slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            output
        }
        .boxed()
        .shared();
        *running = Some(run.clone());
        run
    }
}

impl CatalogueState {
    fn replace(&self, store: FontCatalogueStore) -> Result<(), CommandError> {
        let mut current = self
            .store
            .lock()
            .map_err(|_| CommandError::catalogue_unavailable())?;
        *current = Some(store);
        Ok(())
    }

    fn inspect_face(&self, face_id: &str) -> Result<FontFaceInspection, CommandError> {
        let current = self
            .store
            .lock()
            .map_err(|_| CommandError::catalogue_unavailable())?;
        let store = current
            .as_ref()
            .ok_or_else(CommandError::catalogue_unavailable)?;
        store
            .inspect_face(face_id)
            .map_err(|error| map_catalogue_inspection_error(&error))
    }

    /// Resolves a face to its source without keeping the catalogue locked for the parse.
    ///
    /// Cloning a `Source` is a path clone or a reference-count bump, so this guard is held
    /// for a lookup rather than for the length of an export.
    fn face_source(&self, face_id: &str) -> Result<(Source, u32), CommandError> {
        let current = self
            .store
            .lock()
            .map_err(|_| CommandError::catalogue_unavailable())?;
        let store = current
            .as_ref()
            .ok_or_else(CommandError::catalogue_unavailable)?;
        store
            .face_source(face_id)
            .map_err(|error| map_catalogue_inspection_error(&error))
    }

    fn face_file_path(&self, face_id: &str) -> Result<std::path::PathBuf, CommandError> {
        let current = self
            .store
            .lock()
            .map_err(|_| CommandError::catalogue_unavailable())?;
        let store = current
            .as_ref()
            .ok_or_else(CommandError::catalogue_unavailable)?;
        store
            .face_file_path(face_id)
            .map_err(|error| map_catalogue_inspection_error(&error))
    }

    fn inspect_glyph_outline(
        &self,
        request: &FontGlyphOutlineRequest,
    ) -> Result<FontGlyphOutline, CommandError> {
        let current = self
            .store
            .lock()
            .map_err(|_| CommandError::catalogue_unavailable())?;
        let store = current
            .as_ref()
            .ok_or_else(CommandError::catalogue_unavailable)?;
        store
            .inspect_glyph_outline(&request.face_id, request.codepoint, &request.variations)
            .map_err(|error| map_catalogue_inspection_error(&error))
    }
}

#[tauri::command]
pub async fn scan_installed_fonts(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<FontCatalogue, CommandError> {
    ensure_trusted_window(&window)?;
    // A request that lands while a scan is running gets that scan's result; see `SingleFlight`.
    let scan = app
        .state::<CatalogueScans>()
        .run(|| scan_and_publish(app.clone()));
    scan.await
}

/// Scans the installed fonts and makes the result the catalogue every other command reads.
async fn scan_and_publish(app: tauri::AppHandle) -> Result<FontCatalogue, CommandError> {
    // The ledger is what makes a font's ID outlive the scan that found it. A session in read-only
    // recovery must not write to it, and scans without it: the IDs are the same ones the ledger
    // would have stored, they just are not recorded for the next launch.
    let ledger = app
        .state::<ManagedStorage>()
        .ensure_writable()
        .ok()
        .and_then(|()| app.path().app_data_dir().ok())
        .map(|app_data_dir| ManagedInstallationRepository::in_app_data_dir(&app_data_dir));

    let scanned = tauri::async_runtime::spawn_blocking(move || {
        catalogue::scan_installed_fonts(ledger.as_ref())
    })
    .await
    .map_err(|_| CommandError::catalogue_unavailable())?;
    app.state::<CatalogueState>().replace(scanned.store)?;
    // Mods read the catalogue as summaries; hand them this scan's.
    app.state::<crate::mod_host::ModHost>()
        .set_catalogue(&scanned.catalogue);
    Ok(scanned.catalogue)
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn inspect_font_face(
    face_id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<FontFaceInspection, CommandError> {
    ensure_trusted_window(&window)?;
    validate_face_id(&face_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<CatalogueState>().inspect_face(&face_id)
    })
    .await
    .map_err(|_| CommandError::font_parser_unavailable())?
}

/// Cancellation tokens for the parser exports that are still running.
///
/// An export can walk tens of thousands of glyphs, so the user has to be able to abandon
/// one: the frontend names each export and calls `cancel_font_face_parser_export` when it
/// closes the panel or moves to another face.
#[derive(Default, Clone)]
pub struct ParserExports {
    active: Arc<Mutex<HashMap<String, CancelToken>>>,
}

impl ParserExports {
    fn begin(&self, export_id: &str) -> Result<CancelToken, CommandError> {
        let mut active = self
            .active
            .lock()
            .map_err(|_| CommandError::font_parser_unavailable())?;
        if active.contains_key(export_id) {
            return Err(CommandError::invalid_parser_export_request());
        }
        if active.len() >= MAX_ACTIVE_PARSER_EXPORTS {
            return Err(CommandError::too_many_parser_exports());
        }
        let token = CancelToken::default();
        active.insert(export_id.to_owned(), token.clone());
        Ok(token)
    }

    fn finish(&self, export_id: &str) {
        if let Ok(mut active) = self.active.lock() {
            active.remove(export_id);
        }
    }

    fn cancel(&self, export_id: &str) {
        if let Ok(active) = self.active.lock() {
            if let Some(token) = active.get(export_id) {
                token.cancel();
            }
        }
    }
}

/// Keeps an export cancellable until its last chunk has been sent, then deregisters it.
struct ActiveExport {
    exports: ParserExports,
    export_id: String,
    token: CancelToken,
}

impl Drop for ActiveExport {
    fn drop(&mut self) {
        self.exports.finish(&self.export_id);
    }
}

enum ParserExportFailure {
    Cancelled,
    Failed(CommandError),
}

/// Streams a bounded parser snapshot for one face.
///
/// The snapshot is built off the command thread with the catalogue lock released, capped
/// section by section, and delivered as ordered chunks: `started`, then `chunk` messages,
/// then `finished`. A cancelled export ends with `cancelled` and no further chunks.
#[tauri::command]
pub async fn export_font_face_parser_json(
    request: FontParserJsonRequest,
    on_event: Channel<FontParserJsonEvent>,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<(), CommandError> {
    ensure_trusted_window(&window)?;
    validate_face_id(&request.face_id)?;
    validate_export_id(&request.export_id)?;

    let exports = (*app.state::<ParserExports>()).clone();
    let token = exports.begin(&request.export_id)?;
    let active = ActiveExport {
        exports,
        export_id: request.export_id.clone(),
        token,
    };

    let face_id = request.face_id.clone();
    let snapshot = {
        let app = app.clone();
        let token = active.token.clone();
        tauri::async_runtime::spawn_blocking(move || build_parser_snapshot(&app, &face_id, &token))
            .await
            .map_err(|_| CommandError::font_parser_unavailable())?
    };

    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(ParserExportFailure::Cancelled) => {
            let _ = on_event.send(FontParserJsonEvent::Cancelled);
            return Ok(());
        }
        Err(ParserExportFailure::Failed(error)) => return Err(error),
    };

    let chunks = split_on_char_boundaries(&snapshot.json, PARSER_JSON_CHUNK_BYTES);
    on_event
        .send(FontParserJsonEvent::Started {
            face_id: request.face_id,
            parser_name: font_inspection::PARSER_NAME,
            parser_version: font_inspection::PARSER_VERSION,
            total_bytes: u32::try_from(snapshot.json.len()).unwrap_or(u32::MAX),
            chunk_count: u32::try_from(chunks.len()).unwrap_or(u32::MAX),
            truncated: snapshot.truncated,
            unicode_mappings: snapshot.unicode_mappings,
            glyphs: snapshot.glyphs,
        })
        .map_err(|_| CommandError::font_parser_unavailable())?;

    for (index, chunk) in chunks.into_iter().enumerate() {
        if active.token.is_cancelled() {
            let _ = on_event.send(FontParserJsonEvent::Cancelled);
            return Ok(());
        }
        on_event
            .send(FontParserJsonEvent::Chunk {
                index: u32::try_from(index).unwrap_or(u32::MAX),
                text: chunk.to_owned(),
            })
            .map_err(|_| CommandError::font_parser_unavailable())?;
    }

    on_event
        .send(FontParserJsonEvent::Finished)
        .map_err(|_| CommandError::font_parser_unavailable())
}

/// Abandons a running parser export. Unknown IDs are ignored: an export that already
/// finished has nothing left to cancel.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub fn cancel_font_face_parser_export(
    export_id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<(), CommandError> {
    ensure_trusted_window(&window)?;
    validate_export_id(&export_id)?;
    app.state::<ParserExports>().cancel(&export_id);
    Ok(())
}

fn build_parser_snapshot(
    app: &tauri::AppHandle,
    face_id: &str,
    cancel: &CancelToken,
) -> Result<ParserJsonSnapshot, ParserExportFailure> {
    let (source, face_index) = app
        .state::<CatalogueState>()
        .face_source(face_id)
        .map_err(ParserExportFailure::Failed)?;
    let bytes = catalogue::read_face_bytes(&source)
        .map_err(|error| ParserExportFailure::Failed(map_catalogue_inspection_error(&error)))?;
    font_inspection::export_face_json(bytes.as_slice(), face_index, cancel).map_err(|error| {
        match error {
            FontInspectionError::Cancelled => ParserExportFailure::Cancelled,
            other => ParserExportFailure::Failed(map_catalogue_inspection_error(
                &CatalogueInspectionError::Parser(other),
            )),
        }
    })
}

/// Splits `text` into pieces of at most `chunk_bytes`, never inside a character. Snapshot
/// text carries the characters a font maps, so a naive byte split would cut them apart.
fn split_on_char_boundaries(text: &str, chunk_bytes: usize) -> Vec<&str> {
    debug_assert!(chunk_bytes >= 4, "a chunk must fit the longest character");
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let mut end = start.saturating_add(chunk_bytes).min(text.len());
        while end > start && !text.is_char_boundary(end) {
            end -= 1;
        }
        chunks.push(&text[start..end]);
        start = end;
    }
    chunks
}

#[tauri::command]
pub async fn inspect_font_glyph_outline(
    request: FontGlyphOutlineRequest,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<FontGlyphOutline, CommandError> {
    ensure_trusted_window(&window)?;
    validate_glyph_outline_request(&request)?;
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<CatalogueState>()
            .inspect_glyph_outline(&request)
    })
    .await
    .map_err(|_| CommandError::font_parser_unavailable())?
}

/// Returns the on-disk path a scanned face came from.
///
/// Catalogue summaries deliberately carry only a sanitized file name, so this is the one
/// place a real path crosses into the web view. It is reached from an explicit "Copy file
/// path" action, never as part of a routine scan.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn font_face_file_path(
    face_id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<String, CommandError> {
    ensure_trusted_window(&window)?;
    validate_face_id(&face_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<CatalogueState>()
            .face_file_path(&face_id)
            .map(|path| path.to_string_lossy().into_owned())
    })
    .await
    .map_err(|_| CommandError::font_file_unavailable())?
}

/// Opens the platform file manager with the scanned face's file selected.
///
/// The path is resolved from the opaque face ID inside the backend and never leaves it.
/// Returns `true` when the file itself could be highlighted; system fonts live in a shell
/// namespace folder whose files are not selectable, so those open the folder and return
/// `false` for the caller to explain.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn reveal_font_face_file(
    face_id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<bool, CommandError> {
    ensure_trusted_window(&window)?;
    validate_face_id(&face_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let path = app.state::<CatalogueState>().face_file_path(&face_id)?;
        font_platform::reveal_in_file_manager(&path)
            .map(|outcome| outcome == font_platform::RevealOutcome::Selected)
            .map_err(|error| {
                log::error!("Revealing a font file in the file manager failed: {error}");
                CommandError::font_file_reveal_failed()
            })
    })
    .await
    .map_err(|_| CommandError::font_file_reveal_failed())?
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn validate_font_file(
    path: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<ValidatedLocalFont, CommandError> {
    ensure_trusted_window(&window)?;

    let file_name = std::path::Path::new(&path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("font")
        .to_owned();
    // Clone an owned handle to the shared registry so the read + parse can run on a
    // blocking worker without borrowing app state across the await.
    let store = (*app.state::<local_fonts::PreviewStore>()).clone();

    tauri::async_runtime::spawn_blocking(move || {
        let bytes = read_capped_font(&path)?;
        local_fonts::validate_and_register(&store, bytes, &file_name)
            .map_err(|error| map_local_font_error(&error))
    })
    .await
    .map_err(|_| CommandError::local_font_unreadable())?
}

/// Registers the exact bytes of one scanned face for preview and returns its handle.
///
/// This is the preview authority for everything in the installed catalogue. The web view
/// asks by opaque face ID and never sees a path; the face is lifted out of its collection
/// so the web view cannot quietly render face zero in its place, and the bytes are
/// revalidated before they are registered. A specimen drawn through the returned family
/// name is then that face and nothing else: no family-name lookup for the OS to resolve
/// against a duplicate, and no system fallback standing in for a character the face does
/// not actually have.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn preview_font_face(
    face_id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<ValidatedLocalFont, CommandError> {
    ensure_trusted_window(&window)?;
    validate_face_id(&face_id)?;
    // Clone an owned handle to the shared registry so the read, extract, and parse can run
    // on a blocking worker without borrowing app state across the await.
    let store = (*app.state::<local_fonts::PreviewStore>()).clone();

    tauri::async_runtime::spawn_blocking(move || {
        let (source, face_index) = app.state::<CatalogueState>().face_source(&face_id)?;
        // Display only. The frontend already shows this name beside the face; it is never
        // handed back as something to open.
        let file_name = match &source {
            Source::File(path) => path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("font")
                .to_owned(),
            _ => "font".to_owned(),
        };
        let bytes = catalogue::read_face_bytes(&source)
            .map_err(|error| map_catalogue_inspection_error(&error))?;
        let face = local_fonts::extract_face_sfnt(bytes.as_slice(), face_index)
            .map_err(|error| map_local_font_error(&error))?;
        drop(bytes);
        local_fonts::validate_and_register(&store, face, &file_name)
            .map_err(|error| map_local_font_error(&error))
    })
    .await
    .map_err(|_| CommandError::local_font_unreadable())?
}

#[tauri::command]
pub async fn list_google_fonts(
    request: GoogleFontPageRequest,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<GoogleFontPage, CommandError> {
    ensure_trusted_window(&window)?;
    if !google_fonts::is_valid_page_request(&request) {
        return Err(CommandError::invalid_google_font_request());
    }
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| CommandError::managed_storage_unavailable())?;
    tauri::async_runtime::spawn_blocking(move || google_fonts::list_fonts(&request, &app_data_dir))
        .await
        .map_err(|_| CommandError::online_catalogue_unavailable())?
        .map_err(map_google_fonts_error)
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn get_google_font_details(
    family_id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<GoogleFontFamilyDetails, CommandError> {
    ensure_trusted_window(&window)?;
    if !google_fonts::is_safe_id(&family_id) {
        return Err(CommandError::invalid_google_font_request());
    }
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| CommandError::managed_storage_unavailable())?;
    tauri::async_runtime::spawn_blocking(move || {
        google_fonts::font_details(&family_id, &app_data_dir)
    })
    .await
    .map_err(|_| CommandError::online_catalogue_unavailable())?
    .map_err(map_google_fonts_error)
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn prepare_google_font_preview(
    artifact_id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<GoogleFontPreview, CommandError> {
    ensure_trusted_window(&window)?;
    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|_| CommandError::font_download_failed())?;
    let store = (*app.state::<local_fonts::PreviewStore>()).clone();
    google_fonts::prepare_preview(&artifact_id, &cache_dir, &store)
        .await
        .map_err(map_google_fonts_error)
}

/// Reads the settings this application owns.
///
/// Fails only for a window that is not `FontNest`'s own. Unreadable settings are recovered from
/// rather than reported as an error, because an interface that cannot start because of a stored
/// preference is worse than one that starts with the defaults and says so.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub fn load_preferences(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<LoadedPreferences, CommandError> {
    ensure_trusted_window(&window)?;
    let Ok(app_data_dir) = app.path().app_data_dir() else {
        return Ok(LoadedPreferences {
            preferences: Preferences::default(),
            recovery: None,
        });
    };
    Ok(preferences::load(&app_data_dir))
}

/// Writes the settings this application owns.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub fn save_preferences(
    preferences: Preferences,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<(), CommandError> {
    ensure_trusted_window(&window)?;
    // The typed fields are bounded on the way to disk; the session is carried as the object it
    // is, so its size is the one thing to check here.
    if !preferences::session_is_within_bounds(&preferences) {
        return Err(CommandError::preferences_unavailable());
    }
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| CommandError::preferences_unavailable())?;
    preferences::save(&app_data_dir, &preferences).map_err(|error| match error {
        preferences::SaveError::NewerVersion => CommandError::preferences_from_newer_version(),
        preferences::SaveError::Io(error) => {
            log::warn!("FontNest could not write its settings: {error}");
            CommandError::preferences_unavailable()
        }
    })
}

/// Everything `FontNest` is looking after: the fonts it has installed, and the ones it has set
/// aside after a removal.
///
/// Reading the ledger only. A font listed here is a claim the ledger makes, not a proof: removing
/// one still has to prove ownership from the file itself first.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn managed_font_inventory(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<ManagedFontInventory, CommandError> {
    ensure_trusted_window(&window)?;
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| CommandError::managed_storage_unavailable())?;

    tauri::async_runtime::spawn_blocking(move || {
        let repository = ManagedInstallationRepository::in_app_data_dir(&app_data_dir);
        let installed = repository
            .all_installations()
            .map_err(|_| CommandError::managed_inventory_unavailable())?
            .into_iter()
            .map(|record| ManagedFontSummary {
                id: record.id,
                imported: record.provider == local_import::LOCAL_PROVIDER,
                provider: record.provider,
                family_name: record.family_name,
                display_name: record.display_name,
            })
            .collect();
        let quarantined = repository
            .quarantined_fonts()
            .map_err(|_| CommandError::managed_inventory_unavailable())?
            .into_iter()
            .map(|font| QuarantinedFontSummary {
                id: font.id,
                imported: font.provider == local_import::LOCAL_PROVIDER,
                provider: font.provider,
                family_name: font.family_name,
                display_name: font.display_name,
                removed_at: font.removed_at,
                // Measured from the file rather than remembered, so the figure describes what is
                // on the disk now rather than what was set aside then.
                size_bytes: std::fs::metadata(&font.quarantine_path)
                    .ok()
                    .and_then(|metadata| u32::try_from(metadata.len()).ok())
                    .unwrap_or_default(),
            })
            .collect();
        Ok(ManagedFontInventory {
            installed,
            quarantined,
        })
    })
    .await
    .map_err(|_| CommandError::managed_inventory_unavailable())?
}

/// Takes one font back off this computer, whatever source put it there.
///
/// The identifier names a ledger row, and the ledger is a claim rather than a proof: the removal
/// still derives everything from the file itself before it touches anything.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn remove_managed_font(
    id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<FontRemovalReport, CommandError> {
    ensure_trusted_window(&window)?;
    // Fail closed: a ledger FontNest cannot read or trust cannot prove what it owns, so it must
    // not take anything off this computer.
    app.state::<ManagedStorage>()
        .ensure_writable()
        .map_err(CommandError::managed_storage_recovery)?;
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| CommandError::managed_storage_unavailable())?;

    tauri::async_runtime::spawn_blocking(move || {
        let repository = ManagedInstallationRepository::in_app_data_dir(&app_data_dir);
        let record = repository
            .all_installations()
            .map_err(|_| CommandError::managed_inventory_unavailable())?
            .into_iter()
            .find(|record| record.id == id)
            .ok_or_else(CommandError::managed_inventory_unavailable)?;

        managed_uninstall::uninstall_family(
            &repository,
            &app_data_dir,
            &record.provider,
            &record.family_id,
            std::slice::from_ref(&record.artifact_id),
            &managed_ownership::SystemEnvironment,
        )
        .map(|outcome| FontRemovalReport {
            removed: !outcome.removed.is_empty(),
            refused: outcome
                .refused
                .into_iter()
                .next()
                .map(|refused| RefusedFontRemoval {
                    artifact_id: refused.artifact_id,
                    display_name: refused.display_name,
                    reason: google_fonts::refusal_summary(refused.reason),
                }),
        })
        .map_err(|_| CommandError::font_uninstall_failed())
    })
    .await
    .map_err(|_| CommandError::font_uninstall_failed())?
}

/// Puts a font a removal set aside back into service.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn restore_managed_font(
    id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<(), CommandError> {
    ensure_trusted_window(&window)?;
    app.state::<ManagedStorage>()
        .ensure_writable()
        .map_err(CommandError::managed_storage_recovery)?;
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| CommandError::managed_storage_unavailable())?;

    tauri::async_runtime::spawn_blocking(move || {
        let repository = ManagedInstallationRepository::in_app_data_dir(&app_data_dir);
        let font = repository
            .quarantined_font(&id)
            .map_err(|_| CommandError::managed_inventory_unavailable())?
            .ok_or_else(CommandError::font_restore_failed)?;

        managed_uninstall::restore_quarantined_font(
            &repository,
            &font,
            &app_data_dir,
            &managed_ownership::SystemEnvironment,
        )
        .map_err(|refusal| {
            log::warn!(
                "FontNest will not put {name} back: {refusal}",
                name = font.display_name
            );
            match refusal {
                managed_uninstall::RestoreRefusal::RegistryConflict => {
                    CommandError::font_restore_conflict()
                }
                _ => CommandError::font_restore_failed(),
            }
        })
    })
    .await
    .map_err(|_| CommandError::font_restore_failed())?
}

/// Deletes a font that was set aside, for good.
///
/// The one thing in `FontNest` that does not keep what it takes, so it is the one the interface
/// has to ask about before calling. What it frees is reported back, because the space is the
/// reason anybody would.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn discard_managed_font(
    id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<u32, CommandError> {
    ensure_trusted_window(&window)?;
    app.state::<ManagedStorage>()
        .ensure_writable()
        .map_err(CommandError::managed_storage_recovery)?;
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| CommandError::managed_storage_unavailable())?;

    tauri::async_runtime::spawn_blocking(move || {
        let repository = ManagedInstallationRepository::in_app_data_dir(&app_data_dir);
        let font = repository
            .quarantined_font(&id)
            .map_err(|_| CommandError::managed_inventory_unavailable())?
            .ok_or_else(CommandError::font_discard_failed)?;

        managed_uninstall::discard_quarantined_font(&repository, &font, &app_data_dir)
            .map(|freed| u32::try_from(freed).unwrap_or(u32::MAX))
            .map_err(|refusal| {
                log::warn!(
                    "FontNest will not delete {name}: {refusal}",
                    name = font.display_name
                );
                CommandError::font_discard_failed()
            })
    })
    .await
    .map_err(|_| CommandError::font_discard_failed())?
}

/// Reviews font files the person chose, without changing anything.
///
/// Reviewing is deliberately separate from importing. Installing a font changes the computer, and
/// nobody should have to find out what a selection contained by letting it happen: this answers
/// the question first, and every verdict in it is derived from the files themselves.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn preflight_font_import(
    paths: Vec<String>,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<ImportPlan, CommandError> {
    ensure_trusted_window(&window)?;
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| CommandError::managed_storage_unavailable())?;

    tauri::async_runtime::spawn_blocking(move || {
        let already_installed = ManagedInstallationRepository::in_app_data_dir(&app_data_dir)
            .installed_source_hashes(local_import::LOCAL_PROVIDER)
            .unwrap_or_default();
        let chosen = paths.into_iter().map(PathBuf::from).collect::<Vec<_>>();
        local_import::review(&chosen, &already_installed)
    })
    .await
    .map_err(|_| CommandError::import_failed())
}

/// Imports the font files the person chose.
///
/// Everything the review decided is decided again here from the files themselves, because a file
/// can change between being looked at and being imported. Each file stands on its own: the result
/// says what happened to every one of them.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn import_font_files(
    paths: Vec<String>,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<Vec<ImportOutcome>, CommandError> {
    ensure_trusted_window(&window)?;
    // Fail closed: a ledger FontNest cannot read or trust means it cannot prove what it owns, so
    // it must not put anything new on the computer.
    app.state::<ManagedStorage>()
        .ensure_writable()
        .map_err(CommandError::managed_storage_recovery)?;
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| CommandError::managed_storage_unavailable())?;

    tauri::async_runtime::spawn_blocking(move || {
        let repository = ManagedInstallationRepository::in_app_data_dir(&app_data_dir);
        let chosen = paths.into_iter().map(PathBuf::from).collect::<Vec<_>>();
        local_import::import(&chosen, &repository)
    })
    .await
    .map_err(|_| CommandError::import_failed())?
    .map_err(|error| {
        log::warn!("FontNest could not import the chosen fonts: {error}");
        CommandError::import_failed()
    })
}

/// Reports whether managed font operations are available in this session, so the interface can
/// explain a read-only recovery mode instead of offering actions that will be refused.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub fn managed_storage_status(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<ManagedStorageStatus, CommandError> {
    ensure_trusted_window(&window)?;
    Ok(app.state::<ManagedStorage>().status())
}

#[tauri::command]
pub async fn install_google_font(
    request: InstallGoogleFontRequest,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<GoogleFontInstallResult, CommandError> {
    ensure_trusted_window(&window)?;
    // Fail closed: a ledger FontNest cannot read or trust means it cannot prove what it owns, so
    // it must not register anything new with the operating system.
    app.state::<ManagedStorage>()
        .ensure_writable()
        .map_err(CommandError::managed_storage_recovery)?;
    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|_| CommandError::font_download_failed())?;
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| CommandError::managed_storage_unavailable())?;
    google_fonts::install_fonts(&request, &cache_dir, &app_data_dir)
        .await
        .map_err(map_google_fonts_error)
}

/// Takes back fonts `FontNest` installed from the online catalogue.
///
/// Every font is proven against the computer before anything is removed, and a font that cannot be
/// proven is reported in the result rather than removed anyway, so the interface can say which
/// ones were left alone and why.
#[tauri::command]
pub async fn uninstall_google_font(
    request: UninstallGoogleFontRequest,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<GoogleFontUninstallResult, CommandError> {
    ensure_trusted_window(&window)?;
    // Fail closed: a ledger FontNest cannot read or trust cannot prove what it owns, so it must
    // not take anything off this computer.
    app.state::<ManagedStorage>()
        .ensure_writable()
        .map_err(CommandError::managed_storage_recovery)?;
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| CommandError::managed_storage_unavailable())?;
    tauri::async_runtime::spawn_blocking(move || {
        google_fonts::uninstall_fonts(&request, &app_data_dir)
    })
    .await
    .map_err(|_| CommandError::font_uninstall_failed())?
    .map_err(map_google_fonts_error)
}

#[tauri::command]
pub async fn fetch_remote_changelog(window: tauri::WebviewWindow) -> Result<String, CommandError> {
    ensure_trusted_window(&window)?;
    release_notes::fetch_changelog()
        .await
        .map_err(|error| map_release_notes_error(&error))
}

#[tauri::command]
pub async fn check_for_app_update(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<Option<AppUpdateInfo>, CommandError> {
    ensure_trusted_window(&window)?;
    let updater = app.updater().map_err(|error| {
        log::error!("Application updater could not be initialized: {error}");
        CommandError::update_check_failed()
    })?;
    let update = updater.check().await.map_err(|error| {
        log::error!("Application update check failed: {error}");
        CommandError::update_check_failed()
    })?;

    Ok(update.map(|update| AppUpdateInfo {
        current_version: update.current_version,
        version: update.version,
        notes: update.body.unwrap_or_default(),
        published_at: update.date.map(|date| date.to_string()),
    }))
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn install_app_update(
    expected_version: String,
    on_event: Channel<AppUpdateEvent>,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<(), CommandError> {
    ensure_trusted_window(&window)?;
    let updater = app.updater().map_err(|error| {
        log::error!("Application updater could not be initialized: {error}");
        CommandError::update_install_failed()
    })?;
    let update = updater
        .check()
        .await
        .map_err(|error| {
            log::error!("Application update re-check failed: {error}");
            CommandError::update_install_failed()
        })?
        .ok_or_else(CommandError::update_unavailable)?;

    if !update_version_matches(&expected_version, &update.version) {
        return Err(CommandError::update_changed());
    }

    let progress_events = on_event.clone();
    let installing_events = on_event;
    let mut downloaded = 0_u64;
    let mut started = false;

    update
        .download_and_install(
            move |chunk_length, content_length| {
                if !started {
                    started = true;
                    let _ = progress_events.send(AppUpdateEvent::DownloadStarted {
                        total: content_length.map(saturating_u32),
                    });
                }
                downloaded =
                    downloaded.saturating_add(u64::try_from(chunk_length).unwrap_or(u64::MAX));
                let _ = progress_events.send(AppUpdateEvent::DownloadProgress {
                    downloaded: saturating_u32(downloaded),
                    total: content_length.map(saturating_u32),
                });
            },
            move || {
                let _ = installing_events.send(AppUpdateEvent::Installing);
            },
        )
        .await
        .map_err(|error| {
            log::error!("Application update installation failed: {error}");
            CommandError::update_install_failed()
        })
}

fn update_version_matches(expected: &str, announced: &str) -> bool {
    !expected.trim().is_empty() && expected == announced
}

fn saturating_u32(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn ensure_trusted_window(window: &tauri::WebviewWindow) -> Result<(), CommandError> {
    let url = window.url().map_err(|_| CommandError::untrusted_origin())?;
    if is_trusted_app_origin(&url, development_origin_for(window.app_handle())) {
        Ok(())
    } else {
        Err(CommandError::untrusted_origin())
    }
}

/// The origin the development server is serving this window from, when there is one.
///
/// Read from the configuration this process was started with rather than assumed, because the
/// port is not knowable when the binary is compiled: `pnpm desktop` picks the first free one, so
/// a second project holding the usual port moves `FontNest` to another. Hard-coding it meant that
/// on any other port the application refused its own web view, and every command behind this
/// check, which is most of them, stopped working.
///
/// Release builds never consult it. The configuration still carries a development URL in a
/// packaged application, and trusting a local server there would be a grant nobody asked for.
pub(crate) fn development_origin_for<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Option<&tauri::Url> {
    if !cfg!(debug_assertions) {
        return None;
    }
    app.config().build.dev_url.as_ref()
}

/// True when an `Origin` header names the app's own web view. The internal preview
/// protocol grants cross-origin read access to that origin and nothing else.
pub(crate) fn is_trusted_origin_header(value: &str, development: Option<&tauri::Url>) -> bool {
    tauri::Url::parse(value).is_ok_and(|url| is_trusted_app_origin(&url, development))
}

pub(crate) fn is_trusted_app_origin(url: &tauri::Url, development: Option<&tauri::Url>) -> bool {
    let scheme = url.scheme();
    let host = url.host_str().unwrap_or_default();
    if scheme == "tauri" && host == "localhost" {
        return true;
    }
    if matches!(scheme, "http" | "https") && host == "tauri.localhost" {
        return true;
    }
    // Compared as origins, so scheme, host and port all have to agree: another server on another
    // port of the same host is somebody else.
    development.is_some_and(|development| development.origin() == url.origin())
}

fn validate_face_id(face_id: &str) -> Result<(), CommandError> {
    if is_well_formed(IdentityKind::Face, face_id) {
        Ok(())
    } else {
        Err(CommandError::font_face_unavailable())
    }
}

/// Export IDs come from the frontend, so they are kept to a short opaque shape: they are
/// map keys and nothing else, and never reach the filesystem or a query.
fn validate_export_id(export_id: &str) -> Result<(), CommandError> {
    if export_id.is_empty()
        || export_id.len() > MAX_EXPORT_ID_LENGTH
        || !export_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(CommandError::invalid_parser_export_request());
    }
    Ok(())
}

fn validate_glyph_outline_request(request: &FontGlyphOutlineRequest) -> Result<(), CommandError> {
    validate_face_id(&request.face_id)?;
    if char::from_u32(request.codepoint).is_none()
        || request.variations.len() > MAX_GLYPH_VARIATIONS
        || request.variations.iter().any(|variation| {
            variation.tag.len() != 4
                || !variation
                    .tag
                    .bytes()
                    .all(|byte| byte.is_ascii_graphic() || byte == b' ')
                || !variation.value.is_finite()
        })
    {
        return Err(CommandError::invalid_glyph_request());
    }
    Ok(())
}

fn map_catalogue_inspection_error(error: &CatalogueInspectionError) -> CommandError {
    log::error!("Font face inspection failed: {error}");
    match error {
        CatalogueInspectionError::UnknownFace | CatalogueInspectionError::DataUnavailable => {
            CommandError::font_face_unavailable()
        }
        CatalogueInspectionError::NotFileBacked => CommandError::font_file_unavailable(),
        CatalogueInspectionError::Parser(
            FontInspectionError::InvalidCodepoint | FontInspectionError::MissingGlyph,
        ) => CommandError::font_glyph_unavailable(),
        CatalogueInspectionError::Parser(_) => CommandError::font_parser_unavailable(),
    }
}

fn read_capped_font(path: &str) -> Result<Vec<u8>, CommandError> {
    let metadata = std::fs::metadata(path).map_err(|_| CommandError::local_font_unreadable())?;
    if !metadata.is_file() {
        return Err(CommandError::local_font_unreadable());
    }
    if metadata.len() > local_fonts::MAX_LOCAL_FONT_BYTES {
        return Err(CommandError::local_font_too_large());
    }
    std::fs::read(path).map_err(|_| CommandError::local_font_unreadable())
}

fn map_local_font_error(error: &LocalFontError) -> CommandError {
    log::error!("Local font validation failed: {error}");
    match error {
        LocalFontError::TooLarge => CommandError::local_font_too_large(),
        LocalFontError::InvalidFont
        | LocalFontError::InvalidMetadata
        | LocalFontError::TooManyFaces => CommandError::local_font_invalid(),
    }
}

fn map_release_notes_error(error: &ReleaseNotesError) -> CommandError {
    log::error!("Release notes fetch failed: {error}");
    CommandError::release_notes_unavailable()
}

fn map_google_fonts_error(error: GoogleFontsError) -> CommandError {
    log::error!("Google Fonts operation failed: {error}");
    match error {
        GoogleFontsError::Manifest => CommandError::online_catalogue_unavailable(),
        GoogleFontsError::InvalidRequest => CommandError::invalid_google_font_request(),
        GoogleFontsError::Download => CommandError::font_download_failed(),
        GoogleFontsError::Integrity | GoogleFontsError::FontValidation => {
            CommandError::font_validation_failed()
        }
        GoogleFontsError::Database => CommandError::managed_storage_unavailable(),
        GoogleFontsError::Platform => CommandError::font_install_failed(),
        #[cfg(not(windows))]
        GoogleFontsError::UnsupportedPlatform => CommandError::font_platform_unsupported(),
    }
}

#[cfg(test)]
mod tests {
    use crate::dto::{FontGlyphOutlineRequest, FontGlyphVariationValue};

    use super::{
        MAX_ACTIVE_PARSER_EXPORTS, ParserExports, SingleFlight, is_trusted_app_origin,
        is_trusted_origin_header, split_on_char_boundaries, update_version_matches,
        validate_export_id, validate_face_id, validate_glyph_outline_request,
    };
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Starts a numbered run and counts it, so a test can tell a shared run from a second one.
    fn numbered_run(started: &AtomicU32) -> impl Future<Output = u32> + Send + 'static {
        let number = started.fetch_add(1, Ordering::Relaxed) + 1;
        async move { number }
    }

    /// A rescan asked for while a scan is still running waits for that scan and gets its result,
    /// instead of walking every font folder a second time beside it.
    #[test]
    fn a_scan_asked_for_while_one_runs_shares_its_result() {
        let scans = SingleFlight::default();
        let started = AtomicU32::new(0);

        let first = scans.run(|| numbered_run(&started));
        let second = scans.run(|| numbered_run(&started));
        let results = tauri::async_runtime::block_on(futures_util::future::join(first, second));

        assert_eq!(results, (1, 1));
        assert_eq!(started.load(Ordering::Relaxed), 1, "only one scan ran");
    }

    /// Sharing is only for a scan that is still running. Once one has finished, the next request
    /// scans again, because the fonts may have changed since.
    #[test]
    fn a_scan_asked_for_after_one_finished_runs_again() {
        let scans = SingleFlight::default();
        let started = AtomicU32::new(0);

        let first = tauri::async_runtime::block_on(scans.run(|| numbered_run(&started)));
        let second = tauri::async_runtime::block_on(scans.run(|| numbered_run(&started)));

        assert_eq!((first, second), (1, 2));
    }

    #[test]
    fn updater_installation_requires_the_version_that_was_presented() {
        assert!(update_version_matches("0.1.1", "0.1.1"));
        assert!(!update_version_matches("0.1.1", "0.1.2"));
        assert!(!update_version_matches("", "0.1.1"));
    }

    fn url(value: &str) -> tauri::Url {
        tauri::Url::parse(value).expect("a URL the test wrote")
    }

    #[test]
    fn sensitive_font_commands_only_trust_the_app_origin() {
        assert!(is_trusted_app_origin(&url("http://tauri.localhost/"), None));
        assert!(!is_trusted_app_origin(
            &url("https://fonts.google.com/"),
            None
        ));
    }

    // The development server does not always get the port it prefers: `pnpm desktop` moves to the
    // next free one when something else is already there. Trusting a port chosen when the binary
    // was compiled meant the application refused its own web view on any other one, and every
    // command behind this check stopped working, which is most of them.
    #[test]
    fn the_development_origin_is_whichever_one_this_process_was_given() {
        let development = url("http://localhost:5175/");

        assert!(is_trusted_app_origin(
            &url("http://localhost:5175/"),
            Some(&development)
        ));
        assert!(
            !is_trusted_app_origin(&url("http://localhost:5173/"), Some(&development)),
            "another port on the same host is another server"
        );
        assert!(
            !is_trusted_app_origin(&url("http://localhost:5175/"), None),
            "a build with no development server trusts no local one"
        );
    }

    #[test]
    fn the_production_origin_is_trusted_whatever_the_development_one_is() {
        let development = url("http://localhost:5175/");

        assert!(is_trusted_app_origin(
            &url("http://tauri.localhost/"),
            Some(&development)
        ));
        assert!(is_trusted_app_origin(
            &url("tauri://localhost/"),
            Some(&development)
        ));
        assert!(!is_trusted_app_origin(
            &url("https://fonts.google.com/"),
            Some(&development)
        ));
    }

    #[test]
    fn preview_protocol_only_grants_cors_to_the_app_origin() {
        let development = url("http://localhost:5175/");

        assert!(is_trusted_origin_header("http://tauri.localhost", None));
        assert!(is_trusted_origin_header(
            "http://localhost:5175",
            Some(&development)
        ));
        assert!(!is_trusted_origin_header(
            "http://localhost:5173",
            Some(&development)
        ));
        assert!(!is_trusted_origin_header("https://fonts.google.com", None));
        assert!(!is_trusted_origin_header("null", None));
        assert!(!is_trusted_origin_header("not a url", None));
    }

    #[test]
    fn parser_commands_only_accept_opaque_face_ids() {
        assert!(validate_face_id("face:0123456789abcdef0123456789abcdef").is_ok());
        assert!(validate_face_id("C:\\Windows\\Fonts\\arial.ttf").is_err());
        assert!(validate_face_id("face:not-a-digest").is_err());
        assert!(validate_face_id("family:0123456789abcdef0123456789abcdef").is_err());
    }

    #[test]
    fn parser_exports_only_accept_short_opaque_ids() {
        assert!(validate_export_id("a1b2c3-d4e5").is_ok());
        assert!(validate_export_id("").is_err());
        assert!(validate_export_id("../../secret").is_err());
        assert!(validate_export_id(&"a".repeat(65)).is_err());
    }

    #[test]
    fn snapshot_chunks_never_split_a_character() {
        // Snapshot text carries the characters a font maps, so a byte split would tear
        // multi-byte characters in half and the reassembled document would not parse.
        let text = "€".repeat(16);
        let chunks = split_on_char_boundaries(&text, 8);

        assert!(chunks.len() > 1, "the text must actually be split");
        assert!(chunks.iter().all(|chunk| !chunk.is_empty()));
        assert!(chunks.iter().all(|chunk| chunk.len() <= 8));
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn an_empty_snapshot_produces_no_chunks() {
        assert!(split_on_char_boundaries("", 1024).is_empty());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_real_snapshot_survives_the_round_trip_through_chunks() {
        use crate::font_inspection::{CancelToken, export_face_json};

        let data = std::fs::read(r"C:\Windows\Fonts\arial.ttf")
            .expect("Arial is part of the supported Windows font set");
        let snapshot =
            export_face_json(&data, 0, &CancelToken::default()).expect("a bounded snapshot");

        // Small chunks on purpose: the frontend reassembles whatever the stream sends, so
        // the seam has to hold at any chunk size, not just the production one.
        let chunks = split_on_char_boundaries(&snapshot.json, 997);
        let rebuilt = chunks.concat();

        assert!(chunks.len() > 1, "the snapshot must actually be split");
        assert_eq!(rebuilt, snapshot.json);
        serde_json::from_str::<serde_json::Value>(&rebuilt)
            .expect("the reassembled document parses");
    }

    #[test]
    fn a_registered_export_can_be_cancelled_until_it_is_finished() {
        let exports = ParserExports::default();
        let token = exports.begin("export-1").expect("a free slot");

        assert!(!token.is_cancelled());
        exports.cancel("export-1");
        assert!(token.is_cancelled());

        exports.finish("export-1");
        // Cancelling a finished export is a no-op rather than an error.
        exports.cancel("export-1");
        assert!(exports.begin("export-1").is_ok(), "the slot is free again");
    }

    #[test]
    fn parser_exports_are_bounded_and_never_reuse_a_live_id() {
        let exports = ParserExports::default();
        for index in 0..MAX_ACTIVE_PARSER_EXPORTS {
            exports
                .begin(&format!("export-{index}"))
                .expect("slots up to the limit");
        }

        assert!(
            exports.begin("export-overflow").is_err(),
            "the limit holds the number of concurrent parses down"
        );
        assert!(
            exports.begin("export-0").is_err(),
            "a live ID cannot be claimed twice"
        );
    }

    #[test]
    fn glyph_outline_requests_validate_codepoints_and_variations() {
        let valid = FontGlyphOutlineRequest {
            face_id: "face:0123456789abcdef0123456789abcdef".to_owned(),
            codepoint: u32::from('A'),
            variations: vec![FontGlyphVariationValue {
                tag: "wght".to_owned(),
                value: 650.0,
            }],
        };
        assert!(validate_glyph_outline_request(&valid).is_ok());

        let mut invalid = valid.clone();
        invalid.codepoint = 0x11_0000;
        assert!(validate_glyph_outline_request(&invalid).is_err());

        invalid = valid;
        invalid.variations[0].value = f32::NAN;
        assert!(validate_glyph_outline_request(&invalid).is_err());
    }

    /// Invariant 4: every command checks the window it came from before it does anything else.
    /// Six commands once went without the check, and nothing noticed, because a missing check
    /// changes nothing anyone can see. This reads the commands as they are written, so a new one
    /// cannot ship without it, and it reads what `lib.rs` registers, so a command cannot hide
    /// somewhere this file does not reach.
    #[test]
    fn every_command_checks_its_window_before_anything_else() {
        let source = include_str!("commands.rs").replace("\r\n", "\n");
        let registered = include_str!("lib.rs").replace("\r\n", "\n");

        let mut checked = Vec::new();
        for (index, _) in source.match_indices("#[tauri::command]\n") {
            let declaration = &source[index..];
            let name = declaration
                .split_once("fn ")
                .and_then(|(_, after)| after.split_once('('))
                .map(|(name, _)| name.trim())
                .expect("a command is a function");
            let body = declaration
                .split_once("{\n")
                .map(|(_, body)| body)
                .expect("a command has a body");
            let first = body
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty() && !line.starts_with("//"))
                .unwrap_or_default();
            assert_eq!(
                first, "ensure_trusted_window(&window)?;",
                "`{name}` does something before it checks the window it came from"
            );
            checked.push(name);
        }

        let handler = registered
            .split_once("generate_handler![")
            .and_then(|(_, rest)| rest.split_once(']'))
            .map(|(list, _)| list)
            .expect("lib.rs registers its commands");
        let names = handler
            .split(',')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .collect::<Vec<_>>();
        assert!(!names.is_empty(), "no registered commands were found");
        for entry in &names {
            let name = entry.strip_prefix("commands::").unwrap_or_else(|| {
                panic!("`{entry}` is registered from outside commands.rs, where this test cannot see it")
            });
            assert!(
                checked.contains(&name),
                "`{name}` is registered but was not found as a command in commands.rs"
            );
        }
        assert_eq!(
            names.len(),
            checked.len(),
            "a command is defined but not registered"
        );
    }
}

// ----- Customization --------------------------------------------------------------------------

/// The result of a customization change: the snapshot after it, and why it was refused if it was.
#[derive(Debug, Clone, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct CustomizeOutcome {
    pub snapshot: crate::customize::CustomizationSnapshot,
    pub refused: Vec<String>,
    /// The id of a copy that was just written, when the change made one.
    pub created: Option<String>,
}

/// Re-reads the customization folder and every mod, then tells the web view.
pub fn refresh_customization(app: &tauri::AppHandle) {
    use tauri::Emitter;

    let customizer = app.state::<crate::customize::SharedCustomizer>();
    let host = app.state::<crate::mod_host::ModHost>();
    customizer.reload_documents();
    let mods = host.reload(customizer.home(), customizer.approvals());
    customizer.set_mods(mods);
    share_theme_with_mods(&customizer, &host);
    if let Err(error) = app.emit("customization-changed", ()) {
        log::warn!("could not tell the window the customization changed: {error}");
    }
}

fn share_theme_with_mods(
    customizer: &crate::customize::Customizer,
    host: &crate::mod_host::ModHost,
) {
    let shipped = crate::customize_theme::shipped_tokens();
    let theme = customizer.snapshot().active_theme;
    host.set_theme(
        crate::customize_theme::TokenSet::from_document_names(&theme.light_colors, &shipped.light),
        crate::customize_theme::TokenSet::from_document_names(&theme.dark_colors, &shipped.dark),
    );
}

fn validate_customize_id(id: &str) -> Result<(), CommandError> {
    let builtin = matches!(
        id,
        crate::customize_theme::BUILTIN_THEME_ID
            | crate::customize_layout::BUILTIN_STANDARD_ID
            | crate::customize_layout::BUILTIN_FOCUS_ID
    );
    let user = id
        .strip_prefix("user:")
        .is_some_and(crate::customize::is_document_stem);
    if builtin || user {
        Ok(())
    } else {
        Err(CommandError::invalid_customization_request())
    }
}

fn validate_mod_name(name: &str) -> Result<(), CommandError> {
    if crate::customize_layout::is_mod_name(name) {
        Ok(())
    } else {
        Err(CommandError::invalid_customization_request())
    }
}

fn validate_mod_context(context: &crate::mod_host::ModContext) -> Result<(), CommandError> {
    let view_ok = matches!(
        context.view.as_str(),
        "library" | "discover" | "duplicates" | "preview" | "settings" | "whatsNew"
    );
    let selection_ok = context
        .selected_family_id
        .as_deref()
        .is_none_or(|id| is_well_formed(IdentityKind::Family, id));
    if view_ok && selection_ok {
        Ok(())
    } else {
        Err(CommandError::invalid_customization_request())
    }
}

fn outcome(
    app: &tauri::AppHandle,
    result: Result<Option<String>, crate::customize::ActivationRefused>,
) -> CustomizeOutcome {
    let customizer = app.state::<crate::customize::SharedCustomizer>();
    let (refused, created) = match result {
        Ok(created) => (Vec::new(), created),
        Err(refusal) => (refusal.problems, None),
    };
    CustomizeOutcome {
        snapshot: customizer.snapshot(),
        refused,
        created,
    }
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub fn customization_snapshot(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<crate::customize::CustomizationSnapshot, CommandError> {
    ensure_trusted_window(&window)?;
    Ok(app.state::<crate::customize::SharedCustomizer>().snapshot())
}

#[tauri::command]
pub async fn set_active_theme(
    id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<CustomizeOutcome, CommandError> {
    ensure_trusted_window(&window)?;
    validate_customize_id(&id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let customizer = app.state::<crate::customize::SharedCustomizer>();
        let result = customizer.set_theme(&id).map(|()| None);
        share_theme_with_mods(&customizer, &app.state::<crate::mod_host::ModHost>());
        outcome(&app, result)
    })
    .await
    .map_err(|_| CommandError::customization_unavailable())
}

#[tauri::command]
pub async fn set_active_layout(
    id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<CustomizeOutcome, CommandError> {
    ensure_trusted_window(&window)?;
    validate_customize_id(&id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let result = app
            .state::<crate::customize::SharedCustomizer>()
            .set_layout(&id)
            .map(|()| None);
        outcome(&app, result)
    })
    .await
    .map_err(|_| CommandError::customization_unavailable())
}

#[tauri::command]
pub async fn duplicate_theme(
    id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<CustomizeOutcome, CommandError> {
    ensure_trusted_window(&window)?;
    validate_customize_id(&id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let result = app
            .state::<crate::customize::SharedCustomizer>()
            .duplicate_theme(&id)
            .map(Some);
        refresh_customization(&app);
        outcome(&app, result)
    })
    .await
    .map_err(|_| CommandError::customization_unavailable())
}

#[tauri::command]
pub async fn duplicate_layout(
    id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<CustomizeOutcome, CommandError> {
    ensure_trusted_window(&window)?;
    validate_customize_id(&id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let result = app
            .state::<crate::customize::SharedCustomizer>()
            .duplicate_layout(&id)
            .map(Some);
        refresh_customization(&app);
        outcome(&app, result)
    })
    .await
    .map_err(|_| CommandError::customization_unavailable())
}

#[tauri::command]
pub async fn reset_customization(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<CustomizeOutcome, CommandError> {
    ensure_trusted_window(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<crate::customize::SharedCustomizer>().reset();
        refresh_customization(&app);
        outcome(&app, Ok(None))
    })
    .await
    .map_err(|_| CommandError::customization_unavailable())
}

#[tauri::command]
pub async fn reload_customization(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<CustomizeOutcome, CommandError> {
    ensure_trusted_window(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        refresh_customization(&app);
        outcome(&app, Ok(None))
    })
    .await
    .map_err(|_| CommandError::customization_unavailable())
}

/// Enables a mod with exactly the capabilities its manifest asks for now, or disables it.
#[tauri::command]
pub async fn set_mod_enabled(
    name: String,
    enabled: bool,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<CustomizeOutcome, CommandError> {
    ensure_trusted_window(&window)?;
    validate_mod_name(&name)?;
    tauri::async_runtime::spawn_blocking(move || {
        let customizer = app.state::<crate::customize::SharedCustomizer>();
        let requested = customizer
            .snapshot()
            .mods
            .into_iter()
            .find(|summary| summary.name == name)
            .map(|summary| summary.requested);
        let result = match requested {
            None => Err(crate::customize::ActivationRefused {
                problems: vec!["that mod is no longer in the customization folder".to_owned()],
            }),
            Some(capabilities) => {
                customizer.set_mod_approval(
                    &name,
                    enabled.then_some(crate::customize::ModApproval {
                        enabled: true,
                        capabilities,
                    }),
                );
                Ok(None)
            }
        };
        refresh_customization(&app);
        outcome(&app, result)
    })
    .await
    .map_err(|_| CommandError::customization_unavailable())
}

#[tauri::command]
pub async fn open_customization_folder(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<(), CommandError> {
    ensure_trusted_window(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let home = app
            .state::<crate::customize::SharedCustomizer>()
            .home()
            .ok_or_else(CommandError::customization_unavailable)?;
        font_platform::reveal_in_file_manager(&home.join("README.md"))
            .map(|_| ())
            .map_err(|error| {
                log::error!("Opening the customization folder failed: {error}");
                CommandError::customization_unavailable()
            })
    })
    .await
    .map_err(|_| CommandError::customization_unavailable())?
}

#[tauri::command]
pub async fn render_mod(
    name: String,
    context: crate::mod_host::ModContext,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<crate::mod_host::ModRender, CommandError> {
    ensure_trusted_window(&window)?;
    validate_mod_name(&name)?;
    validate_mod_context(&context)?;
    let host = app.state::<crate::mod_host::ModHost>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || host.render(&name, context))
        .await
        .map_err(|_| CommandError::customization_unavailable())
}

#[tauri::command]
pub async fn dispatch_mod_event(
    name: String,
    event: crate::mod_host::ModEvent,
    context: crate::mod_host::ModContext,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<crate::mod_host::ModRender, CommandError> {
    ensure_trusted_window(&window)?;
    validate_mod_name(&name)?;
    validate_mod_context(&context)?;
    let bounded = event.node_id.chars().count() <= 120 && event.action.chars().count() <= 64;
    if !bounded {
        return Err(CommandError::invalid_customization_request());
    }
    let host = app.state::<crate::mod_host::ModHost>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || host.dispatch(&name, event, context))
        .await
        .map_err(|_| CommandError::customization_unavailable())
}
