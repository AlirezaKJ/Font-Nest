use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use fontdb::Source;
use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use tauri::{Manager, ipc::Channel};
use tauri_plugin_updater::UpdaterExt;

use crate::app_update;
use crate::catalogue::{self, CatalogueInspectionError, FontCatalogueStore};
use crate::dto::{
    AppUpdateCheck, AppUpdateEvent, AppUpdateInfo, AppUpdateMethod, CommandError, FontCatalogue,
    FontDiscardReport, FontFaceInspection, FontGlyphOutline, FontGlyphOutlineRequest,
    FontGlyphVariationValue, FontParserJsonEvent, FontParserJsonRequest, FontRemovalReport,
    FontRestoreReport, GoogleFontFamilyDetails, GoogleFontGlyphOutlineRequest,
    GoogleFontInstallResult, GoogleFontPage, GoogleFontPageRequest, GoogleFontParserJsonRequest,
    GoogleFontPreview, GoogleFontUninstallResult, InstallGoogleFontRequest, LedgerRebuildPlan,
    LedgerRebuildReport, ManagedFontInventory, ManagedFontSummary, ManagedStorageRecovery,
    ManagedStorageStatus, QuarantinedFontSummary, RefusedFontRemoval, UninstallGoogleFontRequest,
    ValidatedLocalFont,
};
use crate::font_identity::{IdentityKind, is_well_formed};
use crate::font_inspection::{self, CancelToken, FontInspectionError, ParserJsonSnapshot};
use crate::font_platform;
use crate::google_fonts::{self, GoogleFontsError, InstallPreparation};
use crate::ledger_rebuild::{self, RebuildError, RebuildPlan, RebuildSource};
use crate::local_fonts::{self, LocalFontError};
use crate::local_import::{self, ImportBatch, ImportError, ImportOutcome, ImportPlan};
use crate::managed_installations::{self, ManagedInstallationRepository};
use crate::managed_operations::OperationTurn;
use crate::managed_ownership;
use crate::managed_storage::{ManagedStorage, RebuildRefusal};
use crate::managed_uninstall::{
    self, Deletion, DiscardRefusal, Removal, Restoration, RestoreRefusal,
};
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
/// A Google Fonts artifact is one font file, never a collection, so the face the inspector reads
/// is the only one in it: the face `font_platform::validate_font` parsed before the bytes were
/// accepted, and the one the web view draws.
const GOOGLE_FONT_FACE_INDEX: u32 = 0;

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
/// another beside it. A request made after a run finished starts a new one, and so does a request
/// made after the running one's answer went out of date; see [`SingleFlight::expire`].
pub struct SingleFlight<T> {
    flights: Arc<Mutex<Flights<T>>>,
}

struct Flights<T> {
    /// The newest run that has not ended. At most one run is doing work: a newer one starts by
    /// waiting for the one before it.
    newest: Option<Flight<T>>,
    /// Counts runs, so one that ends can tell whether it is still the newest.
    started: u64,
}

struct Flight<T> {
    number: u64,
    /// Set when something changed after this run started, so what it finds may be old already.
    expired: bool,
    run: SharedRun<T>,
}

impl<T> Default for SingleFlight<T> {
    fn default() -> Self {
        Self {
            flights: Arc::new(Mutex::new(Flights {
                newest: None,
                started: 0,
            })),
        }
    }
}

impl<T> SingleFlight<T> {
    fn lock(flights: &Mutex<Flights<T>>) -> std::sync::MutexGuard<'_, Flights<T>> {
        flights
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Says that what a run in progress finds is out of date. Everyone already waiting for it
    /// still gets its result, and a request from here on gets a run that starts after it.
    ///
    /// Without this, a rescan asked for because a font was just installed could be handed the
    /// result of a scan that had already been past that folder.
    fn expire(&self) {
        if let Some(flight) = Self::lock(&self.flights).newest.as_mut() {
            flight.expired = true;
        }
    }
}

impl<T: Clone + Send + Sync + 'static> SingleFlight<T> {
    /// Joins the run in progress, or starts one from `start` when nothing is running or what is
    /// running has expired. `start` is called only to begin a run, so a request that joins one
    /// costs nothing but the wait.
    fn run<F>(&self, start: impl FnOnce() -> F) -> SharedRun<T>
    where
        F: Future<Output = T> + Send + 'static,
    {
        let mut flights = Self::lock(&self.flights);
        let previous = match flights.newest.take() {
            Some(flight) if !flight.expired => {
                let run = flight.run.clone();
                flights.newest = Some(flight);
                return run;
            }
            expired => expired.map(|flight| flight.run),
        };

        flights.started += 1;
        let number = flights.started;
        let work = start();
        let slot = Arc::clone(&self.flights);
        let run = async move {
            if let Some(previous) = previous {
                previous.await;
            }
            let output = work.await;
            // Emptied before the result is handed out, so a request from here on starts a run of
            // its own rather than joining one that has already ended. A newer run keeps its place.
            let mut flights = Self::lock(&slot);
            if flights
                .newest
                .as_ref()
                .is_some_and(|newest| newest.number == number)
            {
                flights.newest = None;
            }
            drop(flights);
            output
        }
        .boxed()
        .shared();
        flights.newest = Some(Flight {
            number,
            expired: false,
            run: run.clone(),
        });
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

    let active = begin_parser_export(&app, &request.export_id)?;
    let snapshot = {
        let app = app.clone();
        let face_id = request.face_id.clone();
        let token = active.token.clone();
        tauri::async_runtime::spawn_blocking(move || build_parser_snapshot(&app, &face_id, &token))
            .await
            .map_err(|_| CommandError::font_parser_unavailable())?
    };
    deliver_parser_snapshot(&active, request.face_id, snapshot, &on_event)
}

/// Streams a bounded parser snapshot for one Google Fonts file that is not installed.
///
/// The same export as [`export_font_face_parser_json`], over the verified bytes of a provider
/// artifact instead of a scanned face, and cancelled the same way. The export is registered
/// before the file is fetched, so one abandoned during a download ends as `cancelled` the moment
/// the parser would have started.
#[tauri::command]
pub async fn export_google_font_parser_json(
    request: GoogleFontParserJsonRequest,
    on_event: Channel<FontParserJsonEvent>,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<(), CommandError> {
    ensure_trusted_window(&window)?;
    validate_artifact_id(&request.artifact_id)?;
    validate_export_id(&request.export_id)?;

    let active = begin_parser_export(&app, &request.export_id)?;
    let bytes = google_font_bytes(&app, &request.artifact_id).await?;
    let snapshot = {
        let token = active.token.clone();
        tauri::async_runtime::spawn_blocking(move || {
            parser_snapshot(bytes.as_slice(), GOOGLE_FONT_FACE_INDEX, &token)
        })
        .await
        .map_err(|_| CommandError::font_parser_unavailable())?
    };
    deliver_parser_snapshot(&active, request.artifact_id, snapshot, &on_event)
}

/// Registers an export under the caller's ID so it can be cancelled from here on.
fn begin_parser_export(
    app: &tauri::AppHandle,
    export_id: &str,
) -> Result<ActiveExport, CommandError> {
    let exports = (*app.state::<ParserExports>()).clone();
    let token = exports.begin(export_id)?;
    Ok(ActiveExport {
        exports,
        export_id: export_id.to_owned(),
        token,
    })
}

/// Sends a built snapshot as `started`, its chunks, then `finished`; or `cancelled` alone when
/// the export was abandoned. `subject_id` is the face or provider artifact the snapshot is of.
fn deliver_parser_snapshot(
    active: &ActiveExport,
    subject_id: String,
    snapshot: Result<ParserJsonSnapshot, ParserExportFailure>,
    on_event: &Channel<FontParserJsonEvent>,
) -> Result<(), CommandError> {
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
            face_id: subject_id,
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
    parser_snapshot(bytes.as_slice(), face_index, cancel)
}

/// Builds the snapshot of one face of a font file, telling a cancelled export from a failed one.
fn parser_snapshot(
    data: &[u8],
    face_index: u32,
    cancel: &CancelToken,
) -> Result<ParserJsonSnapshot, ParserExportFailure> {
    font_inspection::export_face_json(data, face_index, cancel).map_err(|error| match error {
        FontInspectionError::Cancelled => ParserExportFailure::Cancelled,
        other => ParserExportFailure::Failed(map_font_inspection_error(other)),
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
    validate_artifact_id(&artifact_id)?;
    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|_| CommandError::font_download_failed())?;
    let store = (*app.state::<local_fonts::PreviewStore>()).clone();
    google_fonts::prepare_preview(&artifact_id, &cache_dir, &store)
        .await
        .map_err(map_google_fonts_error)
}

/// Reads the metrics, names, axes and character coverage of a Google Fonts file that is not
/// installed.
///
/// The inspector's answer for a font the person is still deciding about. The web view names the
/// file by its artifact ID; the bytes are the verified ones the preview draws (invariant 11
/// holds before the parser sees them) and stay in the backend. Only what the parser read
/// crosses IPC, in the shape an installed face answers with, the artifact ID standing where the
/// face ID would.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn inspect_google_font_face(
    artifact_id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<FontFaceInspection, CommandError> {
    ensure_trusted_window(&window)?;
    validate_artifact_id(&artifact_id)?;
    let bytes = google_font_bytes(&app, &artifact_id).await?;
    tauri::async_runtime::spawn_blocking(move || {
        font_inspection::inspect_face(&artifact_id, bytes.as_slice(), GOOGLE_FONT_FACE_INDEX)
            .map_err(map_font_inspection_error)
    })
    .await
    .map_err(|_| CommandError::font_parser_unavailable())?
}

/// Traces one glyph of a Google Fonts file that is not installed, at the axis values asked for.
#[tauri::command]
pub async fn inspect_google_font_glyph_outline(
    request: GoogleFontGlyphOutlineRequest,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<FontGlyphOutline, CommandError> {
    ensure_trusted_window(&window)?;
    validate_artifact_id(&request.artifact_id)?;
    validate_glyph_selection(request.codepoint, &request.variations)?;
    let bytes = google_font_bytes(&app, &request.artifact_id).await?;
    tauri::async_runtime::spawn_blocking(move || {
        font_inspection::inspect_glyph_outline(
            &request.artifact_id,
            bytes.as_slice(),
            GOOGLE_FONT_FACE_INDEX,
            request.codepoint,
            &request.variations,
        )
        .map_err(map_font_inspection_error)
    })
    .await
    .map_err(|_| CommandError::font_parser_unavailable())?
}

/// The verified bytes of a Google Fonts file, for the inspector to read in the backend.
///
/// Usually they are already held: the preview registered them before the inspector asked. When
/// they are not, this is the same verified read or download a preview makes.
async fn google_font_bytes(
    app: &tauri::AppHandle,
    artifact_id: &str,
) -> Result<Arc<Vec<u8>>, CommandError> {
    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|_| CommandError::font_download_failed())?;
    let store = (*app.state::<local_fonts::PreviewStore>()).clone();
    google_fonts::artifact_bytes(artifact_id, &cache_dir, &store)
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
                copy_id: font.copy_id(),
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

/// Works out what rebuilding a damaged font ledger would record, and rebuilds nothing.
///
/// Only a session that is read-only because its ledger is damaged has anything to rebuild. Every
/// other session is refused, so this is no way to look into a sound ledger. If the ledger turns
/// out to be sound after all, because another `FontNest` rebuilt it, the session is opened on it
/// the way a start would open it, and the answer is that there is nothing to rebuild.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri deserializes command arguments into owned values.
pub async fn ledger_rebuild_plan(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<LedgerRebuildPlan, CommandError> {
    ensure_trusted_window(&window)?;

    tauri::async_runtime::spawn_blocking(move || {
        app.state::<ManagedStorage>()
            .rebuild_plan(&managed_ownership::SystemEnvironment)
            .map(|plan| rebuild_plan_summary(&plan))
            .map_err(|refusal| rebuild_refusal(&refusal))
    })
    .await
    .map_err(|_| CommandError::ledger_rebuild_failed())?
}

/// Rebuilds a damaged font ledger as the plan the person reviewed describes.
///
/// This is the one way a read-only session becomes writable without a restart, so it does not
/// ask whether the session is writable: its gate is that the session is read-only because the
/// ledger is damaged, checked again under the writer lock. It records fonts and moves `FontNest`'s
/// own files. No font is installed, moved, registered or removed by it.
///
/// No key, palette entry or mod reaches it: it is not a `CommandId`, and the only caller is the
/// confirmation in Settings.
#[tauri::command]
pub async fn rebuild_ledger(
    plan_id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<LedgerRebuildReport, CommandError> {
    ensure_trusted_window(&window)?;
    if !ledger_rebuild::is_plan_id(&plan_id) {
        return Err(CommandError::invalid_ledger_rebuild_request());
    }

    let rebuild_app = app.clone();
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        let storage = rebuild_app.state::<ManagedStorage>();
        let plan = storage
            .rebuild_ledger(&plan_id, &managed_ownership::SystemEnvironment)
            .map_err(|refusal| rebuild_refusal(&refusal))?;
        Ok(LedgerRebuildReport {
            installed: plan.installed_count(),
            set_aside: plan.set_aside_kept,
            status: storage.status(),
        })
    })
    .await;

    // Which fonts are FontNest's is read from the ledger, so a scan in progress is out of date.
    app.state::<CatalogueScans>().expire();
    outcome.map_err(|_| CommandError::ledger_rebuild_failed())?
}

/// A rebuild plan as the person reviews it: counts, and the name that confirms it.
fn rebuild_plan_summary(plan: &RebuildPlan) -> LedgerRebuildPlan {
    LedgerRebuildPlan {
        plan_id: plan.id().to_owned(),
        saved_copy_at: match plan.source {
            RebuildSource::SavedCopy { saved_at } => Some(saved_at),
            RebuildSource::FontFolder => None,
        },
        installed: plan.installed_count(),
        adopted: plan.adopted,
        left_out: plan.left_out,
        unproven: plan.unproven,
        set_aside: plan.set_aside_kept,
        set_aside_left_out: plan.set_aside_left_out,
    }
}

/// What the person is told when a rebuild is refused. The reason is already in the log.
fn rebuild_refusal(refusal: &RebuildRefusal) -> CommandError {
    match refusal {
        RebuildRefusal::NotDamaged => CommandError::ledger_rebuild_not_needed(),
        RebuildRefusal::Locked => {
            CommandError::managed_storage_recovery(ManagedStorageRecovery::Locked)
        }
        RebuildRefusal::FolderUnusable(_)
        | RebuildRefusal::Failed(RebuildError::FontFolderUnknown) => {
            CommandError::ledger_rebuild_folder_unusable()
        }
        RebuildRefusal::Failed(RebuildError::SavedByNewerVersion) => {
            CommandError::ledger_rebuild_newer_copy()
        }
        RebuildRefusal::Failed(RebuildError::PlanChanged) => CommandError::ledger_rebuild_changed(),
        RebuildRefusal::LockUnavailable
        | RebuildRefusal::LedgerUnreadable(_)
        | RebuildRefusal::Failed(
            RebuildError::NotAFolder | RebuildError::Io(_) | RebuildError::Ledger(_),
        ) => CommandError::ledger_rebuild_failed(),
    }
}

/// Runs one operation that changes managed fonts, on the blocking pool, when its turn comes.
///
/// Every command that installs, imports, removes, restores or discards goes through here. They
/// wait for each other rather than refusing, and everything an operation decides, it decides after
/// the wait. `failed` is what to report when the operation could not be run to an answer at all.
async fn run_managed_operation<T: Send + 'static>(
    app: tauri::AppHandle,
    failed: CommandError,
    work: impl FnOnce(&OperationTurn, &ManagedInstallationRepository, &Path) -> Result<T, CommandError>
    + Send
    + 'static,
) -> Result<T, CommandError> {
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| CommandError::managed_storage_unavailable())?;

    let operation_app = app.clone();
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        let repository = ManagedInstallationRepository::in_app_data_dir(&app_data_dir);
        operation_app
            .state::<ManagedStorage>()
            .run_operation(|turn| work(turn, &repository, &app_data_dir))
            .map_err(CommandError::managed_storage_recovery)?
    })
    .await;

    // However it ended, the fonts may not be the ones a scan in progress has been reading.
    app.state::<CatalogueScans>().expire();
    outcome.map_err(|_| failed)?
}

/// Takes one font back off this computer, whatever source put it there.
///
/// The identifier names a ledger row, and the ledger is a claim rather than a proof: the removal
/// still derives everything from the file itself before it touches anything.
#[tauri::command]
pub async fn remove_managed_font(
    id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<FontRemovalReport, CommandError> {
    ensure_trusted_window(&window)?;
    validate_installation_id(&id)?;
    // Fail closed: a ledger FontNest cannot read or trust cannot prove what it owns, so it must
    // not take anything off this computer.
    app.state::<ManagedStorage>()
        .ensure_writable()
        .map_err(CommandError::managed_storage_recovery)?;

    run_managed_operation(
        app,
        CommandError::font_uninstall_failed(),
        move |turn, repository, app_data_dir| {
            let removal = managed_uninstall::remove_installation(
                turn,
                repository,
                app_data_dir,
                &id,
                &managed_ownership::SystemEnvironment,
            )
            .map_err(|error| {
                log::error!("A font could not be removed: {error}");
                CommandError::font_uninstall_failed()
            })?;
            Ok(removal_report(removal))
        },
    )
    .await
}

fn removal_report(removal: Removal) -> FontRemovalReport {
    FontRemovalReport {
        removed: removal == Removal::Removed,
        already_removed: removal == Removal::AlreadyRemoved,
        refused: match removal {
            Removal::Refused(font) => Some(RefusedFontRemoval {
                artifact_id: font.artifact_id,
                display_name: font.display_name,
                reason: google_fonts::refusal_summary(font.reason),
            }),
            Removal::Removed | Removal::AlreadyRemoved => None,
        },
    }
}

/// Puts a font a removal set aside back into service.
#[tauri::command]
pub async fn restore_managed_font(
    id: String,
    copy_id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<FontRestoreReport, CommandError> {
    ensure_trusted_window(&window)?;
    validate_set_aside_copy(&id, &copy_id)?;
    app.state::<ManagedStorage>()
        .ensure_writable()
        .map_err(CommandError::managed_storage_recovery)?;

    run_managed_operation(
        app,
        CommandError::font_restore_failed(),
        move |turn, repository, app_data_dir| {
            managed_uninstall::restore_copy(
                turn,
                repository,
                app_data_dir,
                &id,
                &copy_id,
                &managed_ownership::SystemEnvironment,
            )
            .map(|restoration| FontRestoreReport {
                already_restored: restoration == Restoration::AlreadyRestored,
            })
            .map_err(|refusal| {
                log::warn!("FontNest will not put {id} back: {refusal}");
                map_restore_refusal(refusal)
            })
        },
    )
    .await
}

const fn map_restore_refusal(refusal: RestoreRefusal) -> CommandError {
    match refusal {
        RestoreRefusal::Missing | RestoreRefusal::CopyChanged => {
            CommandError::set_aside_copy_missing()
        }
        RestoreRefusal::RegistryConflict => CommandError::font_restore_conflict(),
        RestoreRefusal::Unfinished => CommandError::font_operation_unfinished(),
        RestoreRefusal::ContentMismatch
        | RestoreRefusal::AlreadyInstalled
        | RestoreRefusal::Platform
        | RestoreRefusal::Ledger => CommandError::font_restore_failed(),
    }
}

/// Deletes a font that was set aside, for good.
///
/// The one thing in `FontNest` that does not keep what it takes, so it is the one the interface
/// has to ask about before calling. What it frees is reported back, because the space is the
/// reason anybody would. The copy it names is the one the person was asked about, and no other
/// copy is ever deleted in its place.
#[tauri::command]
pub async fn discard_managed_font(
    id: String,
    copy_id: String,
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<FontDiscardReport, CommandError> {
    ensure_trusted_window(&window)?;
    validate_set_aside_copy(&id, &copy_id)?;
    app.state::<ManagedStorage>()
        .ensure_writable()
        .map_err(CommandError::managed_storage_recovery)?;

    run_managed_operation(
        app,
        CommandError::font_discard_failed(),
        move |turn, repository, app_data_dir| {
            managed_uninstall::discard_copy(turn, repository, app_data_dir, &id, &copy_id)
                .map(discard_report)
                .map_err(|refusal| {
                    log::warn!("FontNest will not delete {id}: {refusal}");
                    map_discard_refusal(refusal)
                })
        },
    )
    .await
}

fn discard_report(deletion: Deletion) -> FontDiscardReport {
    match deletion {
        Deletion::Deleted { freed } => FontDiscardReport {
            freed_bytes: saturating_u32(freed),
            already_deleted: false,
        },
        Deletion::AlreadyDeleted => FontDiscardReport {
            freed_bytes: 0,
            already_deleted: true,
        },
    }
}

const fn map_discard_refusal(refusal: DiscardRefusal) -> CommandError {
    match refusal {
        DiscardRefusal::CopyChanged => CommandError::set_aside_copy_missing(),
        DiscardRefusal::PutBack => CommandError::font_already_put_back(),
        DiscardRefusal::Unfinished => CommandError::font_operation_unfinished(),
        DiscardRefusal::OutsideQuarantine
        | DiscardRefusal::Undeletable
        | DiscardRefusal::Ledger => CommandError::font_discard_failed(),
    }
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

    // Reading the files changes nothing, so it does not hold up whatever else is waiting.
    let batch = tauri::async_runtime::spawn_blocking(move || {
        let chosen = paths.into_iter().map(PathBuf::from).collect::<Vec<_>>();
        ImportBatch::prepare(
            &chosen,
            &ManagedInstallationRepository::in_app_data_dir(&app_data_dir),
            &managed_ownership::SystemEnvironment,
        )
    })
    .await
    .map_err(|_| CommandError::import_failed())?
    .map_err(|error| map_import_error(&error))?;

    run_managed_operation(
        app,
        CommandError::import_failed(),
        move |turn, repository, _| {
            batch
                .install(turn, repository, &managed_ownership::SystemEnvironment)
                .map_err(|error| map_import_error(&error))
        },
    )
    .await
}

fn map_import_error(error: &ImportError) -> CommandError {
    log::warn!("FontNest could not import the chosen fonts: {error}");
    CommandError::import_failed()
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

    // Downloading can take minutes, so it happens before the install takes its turn.
    let prepared = google_fonts::prepare_install(&request, &cache_dir, &app_data_dir)
        .await
        .map_err(map_google_fonts_error)?;
    let prepared = match prepared {
        InstallPreparation::AlreadyInstalled(result) => return Ok(result),
        InstallPreparation::Ready(prepared) => prepared,
    };

    run_managed_operation(
        app,
        CommandError::font_install_failed(),
        move |turn, repository, _| {
            google_fonts::complete_install(
                turn,
                *prepared,
                repository,
                &managed_ownership::SystemEnvironment,
            )
            .map_err(map_google_fonts_error)
        },
    )
    .await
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

    run_managed_operation(
        app,
        CommandError::font_uninstall_failed(),
        move |turn, _, app_data_dir| {
            google_fonts::uninstall_fonts(turn, &request, app_data_dir)
                .map_err(map_google_fonts_error)
        },
    )
    .await
}

#[tauri::command]
pub async fn fetch_remote_changelog(window: tauri::WebviewWindow) -> Result<String, CommandError> {
    ensure_trusted_window(&window)?;
    release_notes::fetch_changelog()
        .await
        .map_err(|error| map_release_notes_error(&error))
}

/// Looks for a newer version, and says how this copy would take one (`app_update`). A copy
/// installed some other way than from the release page is not checked: the feed knows nothing
/// that could replace it.
#[tauri::command]
pub async fn check_for_app_update(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<AppUpdateCheck, CommandError> {
    ensure_trusted_window(&window)?;
    let method = app_update::current_method();
    if method == AppUpdateMethod::Elsewhere {
        return Ok(AppUpdateCheck {
            method,
            update: None,
        });
    }

    let updater = app.updater().map_err(|error| {
        log::error!("Application updater could not be initialized: {error}");
        CommandError::update_check_failed()
    })?;
    let update = updater.check().await.map_err(|error| {
        log::error!("Application update check failed: {error}");
        CommandError::update_check_failed()
    })?;

    Ok(AppUpdateCheck {
        method,
        update: update.map(|update| AppUpdateInfo {
            current_version: update.current_version,
            version: update.version,
            notes: update.body.unwrap_or_default(),
            published_at: update.date.map(|date| date.to_string()),
        }),
    })
}

/// Opens the release page in the browser, for a copy installed from a package there, whose new
/// version the person installs themselves. The address is fixed in Rust; the web view only asks.
#[tauri::command]
pub async fn open_release_page(window: tauri::WebviewWindow) -> Result<(), CommandError> {
    ensure_trusted_window(&window)?;
    if !app_update::current_method().sends_to_release_page() {
        return Err(CommandError::release_page_unavailable());
    }
    tauri::async_runtime::spawn_blocking(app_update::open_release_page)
        .await
        .map_err(|_| CommandError::release_page_unavailable())?
        .map_err(|error| {
            log::error!("Opening the release page failed: {error}");
            CommandError::release_page_unavailable()
        })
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
    // A package needs an administrator to install, and the updater would ask for one with the
    // person's password. Only the builds FontNest replaces itself are installed from here.
    if !app_update::current_method().installs_in_app() {
        return Err(CommandError::update_not_in_app());
    }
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
    let mut downloaded = 0_u64;
    let mut started = false;

    let package = update
        .download(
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
            || {},
        )
        .await
        .map_err(|error| {
            log::error!("Application update download failed: {error}");
            CommandError::update_install_failed()
        })?;

    // Installing ends this process, and ending it partway through a font operation leaves that
    // for the next launch to undo. So the update waits its turn like one, and holds the turn
    // until the process ends so that nothing new starts in the meantime.
    tauri::async_runtime::spawn_blocking(move || {
        let storage = app.state::<ManagedStorage>();
        if storage.is_operation_running() {
            let _ = on_event.send(AppUpdateEvent::WaitingForFonts);
        }
        storage.run_between_operations(|| {
            let _ = on_event.send(AppUpdateEvent::Installing);
            update.install(package)?;
            // On Windows the installer has ended this process by now. An AppImage is replaced
            // while it runs, so this is still the old version, and it starts the new one in its
            // place and ends. The writer lock goes with it: the new process has its AppImage to
            // mount and a window to open before it asks for the lock.
            if !cfg!(windows) {
                app.restart();
            }
            Ok::<(), tauri_plugin_updater::Error>(())
        })
    })
    .await
    .map_err(|_| CommandError::update_install_failed())?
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

fn validate_installation_id(id: &str) -> Result<(), CommandError> {
    if managed_installations::is_installation_id(id) {
        Ok(())
    } else {
        Err(CommandError::invalid_managed_font_request())
    }
}

/// A set-aside font is named twice: the font, and which copy of it.
fn validate_set_aside_copy(id: &str, copy_id: &str) -> Result<(), CommandError> {
    validate_installation_id(id)?;
    if managed_installations::is_copy_id(copy_id) {
        Ok(())
    } else {
        Err(CommandError::invalid_managed_font_request())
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

/// A provider artifact is named by an opaque ID. The shape is checked here; whether this build's
/// manifest lists it is decided where the file is looked up, before anything is fetched.
fn validate_artifact_id(artifact_id: &str) -> Result<(), CommandError> {
    if google_fonts::is_safe_id(artifact_id) {
        Ok(())
    } else {
        Err(CommandError::invalid_google_font_request())
    }
}

fn validate_glyph_outline_request(request: &FontGlyphOutlineRequest) -> Result<(), CommandError> {
    validate_face_id(&request.face_id)?;
    validate_glyph_selection(request.codepoint, &request.variations)
}

/// Which glyph, at which axis values: the part of a glyph request that is the same whether the
/// font is an installed face or a provider file.
fn validate_glyph_selection(
    codepoint: u32,
    variations: &[FontGlyphVariationValue],
) -> Result<(), CommandError> {
    if char::from_u32(codepoint).is_none()
        || variations.len() > MAX_GLYPH_VARIATIONS
        || variations.iter().any(|variation| {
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

/// A parser failure on bytes that were not read through the installed catalogue.
fn map_font_inspection_error(error: FontInspectionError) -> CommandError {
    map_catalogue_inspection_error(&CatalogueInspectionError::Parser(error))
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
        GoogleFontsError::Unfinished => CommandError::font_operation_unfinished(),
        GoogleFontsError::Platform => CommandError::font_install_failed(),
        #[cfg(not(any(windows, target_os = "linux")))]
        GoogleFontsError::UnsupportedPlatform => CommandError::font_platform_unsupported(),
    }
}

#[cfg(test)]
mod tests {
    use crate::dto::{FontGlyphOutlineRequest, FontGlyphVariationValue};

    use super::{
        MAX_ACTIVE_PARSER_EXPORTS, MAX_GLYPH_VARIATIONS, ParserExports, SingleFlight,
        is_trusted_app_origin, is_trusted_origin_header, split_on_char_boundaries,
        update_version_matches, validate_artifact_id, validate_export_id, validate_face_id,
        validate_glyph_outline_request, validate_glyph_selection, validate_installation_id,
        validate_set_aside_copy,
    };
    use std::sync::Arc;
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

    /// A font was installed while a scan was running. The scan may already have been past that
    /// folder, so the rescan asked for because of the install must not be handed its result.
    #[test]
    fn a_scan_asked_for_after_the_fonts_changed_does_not_share_an_older_one() {
        let scans = SingleFlight::default();
        let started = AtomicU32::new(0);

        let before = scans.run(|| numbered_run(&started));
        scans.expire();
        let after = scans.run(|| numbered_run(&started));
        let shared = scans.run(|| numbered_run(&started));
        let results =
            tauri::async_runtime::block_on(futures_util::future::join3(before, after, shared));

        assert_eq!(results, (1, 2, 2), "the two later requests share one scan");
        assert_eq!(started.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_newer_scan_starts_only_after_the_expired_one_has_ended() {
        let scans = SingleFlight::default();
        let ended = Arc::new(AtomicU32::new(0));
        let (finish, finished) =
            futures_util::future::abortable(futures_util::future::pending::<()>());
        let first_ended = Arc::clone(&ended);

        let first = scans.run(|| async move {
            let _ = finish.await;
            first_ended.store(1, Ordering::SeqCst);
            0
        });
        scans.expire();
        let seen = Arc::clone(&ended);
        let second = scans.run(|| async move { seen.load(Ordering::SeqCst) });

        // Asked for first and on its own, so the second run has to bring the first one to its end.
        let ((), second) = tauri::async_runtime::block_on(futures_util::future::join(
            async { finished.abort() },
            second,
        ));
        assert_eq!(second, 1, "the first scan had ended");
        assert_eq!(tauri::async_runtime::block_on(first), 0);
    }

    /// The older run ends while the newer one is still going, and must not clear its place.
    #[test]
    fn an_expired_scan_that_ends_leaves_the_newer_one_to_be_shared() {
        let scans = SingleFlight::default();
        let started = AtomicU32::new(0);

        let before = scans.run(|| numbered_run(&started));
        scans.expire();
        let after = scans.run(|| numbered_run(&started));
        assert_eq!(tauri::async_runtime::block_on(before), 1);
        let shared = scans.run(|| numbered_run(&started));

        let results = tauri::async_runtime::block_on(futures_util::future::join(after, shared));
        assert_eq!(results, (2, 2));
    }

    #[test]
    fn expiring_when_no_scan_is_running_changes_nothing() {
        let scans = SingleFlight::default();
        let started = AtomicU32::new(0);

        scans.expire();

        assert_eq!(
            tauri::async_runtime::block_on(scans.run(|| numbered_run(&started))),
            1
        );
    }

    #[test]
    fn set_aside_fonts_are_named_by_font_and_by_copy() {
        let id = "google-fonts:gf:inter:regular";
        let copy = "copy:0123456789abcdef0123456789abcdef";

        assert!(validate_set_aside_copy(id, copy).is_ok());
        assert!(validate_set_aside_copy(id, "").is_err());
        assert!(validate_set_aside_copy(id, id).is_err());
        assert!(validate_set_aside_copy("C:\\Windows\\Fonts\\arial.ttf", copy).is_err());
        assert!(validate_installation_id("local:30d74d258442c7c65512eafab474568dd706c430").is_ok());
        assert!(validate_installation_id("../../fontnest.sqlite3").is_err());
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

    // A provider file is named the way the manifest names it and no other way: not by a path,
    // and not by the ID of a scanned face, which belongs to the installed catalogue's commands.
    #[test]
    fn google_font_inspection_only_accepts_opaque_artifact_ids() {
        assert!(validate_artifact_id("gf:inter:047c92f6e221").is_ok());
        assert!(validate_artifact_id("").is_err());
        assert!(validate_artifact_id("C:\\Windows\\Fonts\\arial.ttf").is_err());
        assert!(validate_artifact_id("../google-fonts/inter.ttf").is_err());
        assert!(validate_artifact_id("gf:Inter:047c92f6e221").is_err());
        assert!(validate_artifact_id("gf:inter:047c92f6e221?x=1").is_err());
        assert!(validate_artifact_id(&format!("gf:{}", "a".repeat(160))).is_err());
    }

    // The glyph and its axis values are checked the same way for a provider file as for an
    // installed face; only the name of the font differs.
    #[test]
    fn a_glyph_selection_is_validated_whichever_font_it_is_for() {
        let weight = |tag: &str, value: f32| FontGlyphVariationValue {
            tag: tag.to_owned(),
            value,
        };

        assert!(validate_glyph_selection(u32::from('A'), &[]).is_ok());
        assert!(validate_glyph_selection(u32::from('A'), &[weight("wght", 650.0)]).is_ok());
        assert!(validate_glyph_selection(0xD800, &[]).is_err());
        assert!(validate_glyph_selection(u32::from('A'), &[weight("weight", 650.0)]).is_err());
        assert!(validate_glyph_selection(u32::from('A'), &[weight("wg\n ", 650.0)]).is_err());
        assert!(
            validate_glyph_selection(u32::from('A'), &[weight("wght", f32::INFINITY)]).is_err()
        );
        assert!(
            validate_glyph_selection(
                u32::from('A'),
                &vec![weight("wght", 400.0); MAX_GLYPH_VARIATIONS + 1]
            )
            .is_err()
        );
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

    /// Invariants 5 and 6: a command that changes managed fonts refuses in a read-only session and
    /// waits for its turn. The journal cannot be opened without a turn, so what this adds is that
    /// the turn is taken the one way that also makes a scan in progress out of date.
    #[test]
    fn every_command_that_changes_managed_fonts_waits_for_its_turn() {
        let source = include_str!("commands.rs").replace("\r\n", "\n");

        let mut waiting = Vec::new();
        for (index, _) in source.match_indices("#[tauri::command]\n") {
            let command = source[index..]
                .split_once("\n}\n")
                .map(|(command, _)| command)
                .expect("a command ends");
            let name = command
                .split_once("fn ")
                .and_then(|(_, after)| after.split_once('('))
                .map(|(name, _)| name.trim())
                .expect("a command is a function");
            assert_eq!(
                command.contains(".ensure_writable()"),
                command.contains("run_managed_operation("),
                "`{name}` has to check the session is writable and take a turn, or do neither"
            );
            if command.contains("run_managed_operation(") {
                waiting.push(name);
            }
        }

        waiting.sort_unstable();
        assert_eq!(
            waiting,
            [
                "discard_managed_font",
                "import_font_files",
                "install_google_font",
                "remove_managed_font",
                "restore_managed_font",
                "uninstall_google_font",
            ]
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
