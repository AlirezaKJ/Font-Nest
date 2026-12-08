use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{StreamExt, TryStreamExt};
use reqwest::Url;
use serde::Deserialize;

use crate::dto::{
    FontRemovalRefusal, GoogleFontArtifactSummary, GoogleFontFamilyDetails,
    GoogleFontFamilySummary, GoogleFontInstallResult, GoogleFontPage as GoogleFontPageDto,
    GoogleFontPageRequest as GoogleFontPageRequestDto, GoogleFontPreview,
    GoogleFontUninstallResult, InstallGoogleFontRequest, RefusedFontRemoval,
    UninstallGoogleFontRequest,
};
use crate::font_platform::{
    FontPlatformError, MANAGED_FILE_PREFIX, PlatformInstallation, ValidatedFontMetadata,
    is_occupied, managed_file_name, validate_font,
};
use crate::local_fonts::{HeldPreview, PreviewStore, preview_url};
use crate::managed_installations::{
    BeginError, ManagedInstallationRecord, ManagedInstallationRepository, OperationKind,
    OperationStep,
};
use crate::managed_operations::OperationTurn;
// Artifacts are published as Git blobs, so the digest that verifies a download is the same one
// that later proves an installed file still holds the bytes it was installed with.
use crate::managed_ownership::{
    ManagedEnvironment, OwnershipRefusal, ProviderArtifact, PublishedFont, SystemEnvironment,
    content_hash as git_blob_sha,
};
use crate::managed_uninstall::{UninstallError, uninstall_family};

const MANIFEST_SCHEMA_VERSION: u32 = 1;
const MAX_CATALOGUE_PAGE_SIZE: usize = 100;
const MAX_INSTALL_ARTIFACTS: usize = 32;
const MAX_FONT_BYTES: u64 = 64 * 1024 * 1024;
const MAX_INSTALL_BYTES: u64 = 128 * 1024 * 1024;
const MAX_LICENSE_BYTES: u64 = 256 * 1024;
/// How many files of one family are fetched at once. Enough to keep a connection busy, without
/// opening one per style for the families that ship eighteen static cuts.
const DOWNLOAD_CONCURRENCY: usize = 4;
const PROVIDER_ID: &str = "google-fonts";
const BUNDLED_MANIFEST: &str = include_str!("../resources/google-fonts.json");

static MANIFEST: OnceLock<Result<GoogleFontsManifest, String>> = OnceLock::new();

/// The one client every download from the pinned source goes through. A client keeps the
/// connections it opened, so a family's files, and the previews scrolling past in Discover, reuse
/// them instead of each paying for a new TLS handshake. `None` when it could not be built, which
/// does not change between attempts.
static DOWNLOAD_CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();

#[derive(Debug, Clone, Copy, thiserror::Error)]
pub enum GoogleFontsError {
    #[error("the bundled catalogue is invalid")]
    Manifest,
    #[error("the requested family or artifact is invalid")]
    InvalidRequest,
    #[error("the trusted source could not be downloaded")]
    Download,
    #[error("downloaded bytes did not match the bundled manifest")]
    Integrity,
    #[error("the downloaded font could not be parsed")]
    FontValidation,
    #[error("the managed installation ledger is unavailable")]
    Database,
    #[error("an operation that never finished still holds one of the fonts")]
    Unfinished,
    #[error("the operating system rejected the font installation")]
    Platform,
    #[cfg(not(any(windows, target_os = "linux")))]
    #[error("font installation is unsupported on this platform")]
    UnsupportedPlatform,
}

impl From<BeginError> for GoogleFontsError {
    fn from(error: BeginError) -> Self {
        match error {
            BeginError::Unfinished => Self::Unfinished,
            BeginError::Storage(_) => Self::Database,
        }
    }
}

#[derive(Debug)]
struct DownloadedFont {
    artifact: GoogleFontArtifact,
    bytes: Vec<u8>,
    metadata: ValidatedFontMetadata,
}

#[derive(Debug, Clone)]
struct CompletedInstallation {
    artifact: GoogleFontArtifact,
    platform: PlatformInstallation,
}

/// What a batch managed to install before it stopped, and why it stopped. The fonts that did land
/// are returned either way, because they are what has to be taken back.
#[derive(Debug)]
struct InstallBatchOutcome {
    completed: Vec<CompletedInstallation>,
    error: Option<GoogleFontsError>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleFontsManifest {
    schema_version: u32,
    generated_at: String,
    source_commit: String,
    snapshot: String,
    families: Vec<GoogleFontFamily>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleFontFamily {
    id: String,
    family: String,
    category: String,
    subsets: Vec<String>,
    license: String,
    license_url: String,
    license_git_blob_sha: String,
    license_size_bytes: u64,
    last_modified: String,
    version: String,
    /// Rank in the Google Fonts popularity ordering at snapshot time; absent for families the
    /// upstream API did not rank.
    #[serde(default)]
    popularity_rank: Option<u32>,
    /// Rank in the Google Fonts trending ordering at snapshot time.
    #[serde(default)]
    trending_rank: Option<u32>,
    preview_artifact_id: String,
    artifacts: Vec<GoogleFontArtifact>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleFontArtifact {
    id: String,
    file_name: String,
    style: String,
    format: String,
    download_url: String,
    git_blob_sha: String,
    size_bytes: u64,
}

#[derive(Debug, Clone)]
struct GoogleFontPageRequest {
    query: String,
    category: String,
    subset: String,
    technology: String,
    availability: String,
    sort: String,
    offset: usize,
    limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct GoogleFontPage {
    family_ids: Vec<String>,
    total: usize,
    offset: usize,
    limit: usize,
}

pub fn list_fonts(
    request: &GoogleFontPageRequestDto,
    app_data_dir: &Path,
) -> Result<GoogleFontPageDto, GoogleFontsError> {
    let manifest = bundled_manifest()?;
    if !is_valid_page_request(request) {
        return Err(GoogleFontsError::InvalidRequest);
    }
    let installed_family_ids = installation_repository(app_data_dir)
        .installed_family_ids(PROVIDER_ID)
        .map_err(|_| GoogleFontsError::Database)?;
    let internal_request = GoogleFontPageRequest {
        query: request.query.clone(),
        category: request.category.clone(),
        subset: request.subset.clone(),
        technology: request.technology.clone(),
        availability: request.availability.clone(),
        sort: request.sort.clone(),
        offset: usize::try_from(request.offset).unwrap_or(usize::MAX),
        limit: usize::try_from(request.limit).unwrap_or(usize::MAX),
    };
    let page = catalogue_page(manifest, &internal_request, &installed_family_ids);
    let families = page
        .family_ids
        .iter()
        .filter_map(|family_id| {
            manifest
                .families
                .iter()
                .find(|family| family.id == *family_id)
        })
        .map(|family| family_summary(family, installed_family_ids.contains(&family.id)))
        .collect();

    Ok(GoogleFontPageDto {
        families,
        total: u32::try_from(page.total).unwrap_or(u32::MAX),
        offset: u32::try_from(page.offset).unwrap_or(u32::MAX),
        limit: u32::try_from(page.limit).unwrap_or(u32::MAX),
        snapshot: manifest.snapshot.clone(),
    })
}

pub fn font_details(
    family_id: &str,
    app_data_dir: &Path,
) -> Result<GoogleFontFamilyDetails, GoogleFontsError> {
    if !is_safe_id(family_id) {
        return Err(GoogleFontsError::InvalidRequest);
    }
    let manifest = bundled_manifest()?;
    let family = manifest
        .families
        .iter()
        .find(|family| family.id == family_id)
        .ok_or(GoogleFontsError::InvalidRequest)?;
    let installed = installation_repository(app_data_dir)
        .installed_artifact_ids(PROVIDER_ID, family_id)
        .map_err(|_| GoogleFontsError::Database)?
        .into_iter()
        .collect::<HashSet<_>>();

    Ok(GoogleFontFamilyDetails {
        id: family.id.clone(),
        family: family.family.clone(),
        category: family.category.clone(),
        subsets: family.subsets.clone(),
        license: family.license.clone(),
        last_modified: family.last_modified.clone(),
        version: family.version.clone(),
        preview_artifact_id: family.preview_artifact_id.clone(),
        artifacts: family
            .artifacts
            .iter()
            .map(|artifact| artifact_summary(artifact, installed.contains(&artifact.id)))
            .collect(),
    })
}

/// Verifies a provider artifact and hands the web view a way to fetch it.
///
/// The bytes stay in the backend. They are downloaded (or read from the cache) only
/// against the digest the bundled manifest declares, parsed by the same validator local
/// files go through, and then registered in the preview store behind an opaque handle;
/// what crosses IPC is a `fontnest-preview` URL for that handle. The digest is the
/// registration key, so asking for the same artifact twice reuses one registration
/// rather than holding a second copy of the same font in memory.
pub async fn prepare_preview(
    artifact_id: &str,
    cache_dir: &Path,
    preview_store: &PreviewStore,
) -> Result<GoogleFontPreview, GoogleFontsError> {
    let (artifact, held) = held_artifact(artifact_id, cache_dir, preview_store).await?;
    let font_family = format!("FontNestRemote{}", &artifact.git_blob_sha[..12]);

    Ok(GoogleFontPreview {
        artifact_id: artifact.id,
        font_family,
        preview_url: preview_url(&held.handle),
    })
}

/// The verified bytes of a provider artifact, for the backend to read: the inspector's metrics,
/// names, glyph outlines and parser snapshot of a font that is not installed.
///
/// They are the same bytes [`prepare_preview`] registers, verified the same way, so what the
/// inspector reports about a file is about the file the web view is drawing. Nothing here is
/// handed to the web view; it gets only what the parser read.
///
/// # Errors
///
/// `InvalidRequest` for an ID this build's manifest does not list. Otherwise whatever stopped the
/// download or its verification: `Download`, `Integrity` or `FontValidation`.
pub async fn artifact_bytes(
    artifact_id: &str,
    cache_dir: &Path,
    preview_store: &PreviewStore,
) -> Result<Arc<Vec<u8>>, GoogleFontsError> {
    held_artifact(artifact_id, cache_dir, preview_store)
        .await
        .map(|(_, held)| held.bytes)
}

/// Finds a provider artifact in the bundled manifest and returns it with its verified bytes, held
/// in the preview store under the digest that verified them.
///
/// The store is asked first. An entry is registered under an artifact's digest only here, after
/// [`cached_font`] has checked the bytes against that digest and parsed them, so one found under
/// it needs neither a download nor a second read of the cache. That keeps the inspector quick: it
/// asks about the same file once per glyph the person looks at.
async fn held_artifact(
    artifact_id: &str,
    cache_dir: &Path,
    preview_store: &PreviewStore,
) -> Result<(GoogleFontArtifact, HeldPreview), GoogleFontsError> {
    if !is_safe_id(artifact_id) {
        return Err(GoogleFontsError::InvalidRequest);
    }
    let manifest = bundled_manifest()?;
    let artifact = manifest
        .families
        .iter()
        .flat_map(|family| family.artifacts.iter())
        .find(|artifact| artifact.id == artifact_id)
        .cloned()
        .ok_or(GoogleFontsError::InvalidRequest)?;
    if let Some(held) = preview_store.keyed(&artifact.git_blob_sha) {
        return Ok((artifact, held));
    }
    let downloaded = cached_font(&artifact, cache_dir).await?;
    let held = preview_store.insert_keyed(&artifact.git_blob_sha, downloaded.bytes);
    Ok((artifact, held))
}

/// What an install is waiting to do once everything it needs is on this computer.
#[derive(Debug)]
pub enum InstallPreparation {
    /// The ledger already has everything that was asked for, so there is nothing to wait for.
    AlreadyInstalled(GoogleFontInstallResult),
    Ready(Box<PreparedInstall>),
}

/// Verified fonts and their licence, waiting for a turn to be installed.
#[derive(Debug)]
pub struct PreparedInstall {
    family: GoogleFontFamily,
    source_commit: String,
    license_path: PathBuf,
    downloads: Vec<DownloadedFont>,
}

#[cfg(test)]
impl PreparedInstall {
    /// A family whose fonts are already here, for the tests elsewhere in the crate that install
    /// one. Each font is its artifact ID, its file name and its bytes, which have to be a real
    /// font: the name it is registered under is read out of them.
    pub(crate) fn for_test(
        family_id: &str,
        family_name: &str,
        fonts: &[(&str, &str, &[u8])],
    ) -> Self {
        let downloads = fonts
            .iter()
            .map(|(artifact_id, file_name, bytes)| DownloadedFont {
                artifact: GoogleFontArtifact {
                    id: (*artifact_id).to_owned(),
                    file_name: (*file_name).to_owned(),
                    style: "Regular".to_owned(),
                    format: "TrueType".to_owned(),
                    download_url: String::new(),
                    git_blob_sha: git_blob_sha(bytes),
                    size_bytes: u64::try_from(bytes.len()).expect("a font that fits"),
                },
                bytes: bytes.to_vec(),
                metadata: validate_font(bytes).expect("a real font"),
            })
            .collect::<Vec<_>>();
        Self {
            family: GoogleFontFamily {
                id: family_id.to_owned(),
                family: family_name.to_owned(),
                category: "sans-serif".to_owned(),
                subsets: vec!["latin".to_owned()],
                license: "OFL-1.1".to_owned(),
                license_url: String::new(),
                license_git_blob_sha: String::new(),
                license_size_bytes: 0,
                last_modified: String::new(),
                version: "fixture".to_owned(),
                popularity_rank: None,
                trending_rank: None,
                preview_artifact_id: String::new(),
                artifacts: downloads
                    .iter()
                    .map(|download| download.artifact.clone())
                    .collect(),
            },
            source_commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            license_path: PathBuf::from("licenses").join("fixture-OFL.txt"),
            downloads,
        }
    }
}

/// Checks an install request and fetches everything it needs.
///
/// This is the part that depends on the network and can take minutes, so it happens before the
/// install takes its turn. It changes nothing that is managed: only the download cache and the
/// preserved licence.
///
/// # Errors
///
/// Returns [`GoogleFontsError::InvalidRequest`] for a selection this build does not have or that
/// is too large, [`GoogleFontsError::Database`] when the ledger cannot be read, and the download,
/// integrity or validation error when a font or its licence cannot be fetched as published.
pub async fn prepare_install(
    request: &InstallGoogleFontRequest,
    cache_dir: &Path,
    app_data_dir: &Path,
) -> Result<InstallPreparation, GoogleFontsError> {
    let manifest = bundled_manifest()?;
    let family = manifest
        .families
        .iter()
        .find(|family| family.id == request.family_id)
        .cloned()
        .ok_or(GoogleFontsError::InvalidRequest)?;
    let selected = selected_artifacts(manifest, &request.family_id, &request.artifact_ids)
        .map_err(|_| GoogleFontsError::InvalidRequest)?;
    let selected_bytes = selected.iter().try_fold(0_u64, |total, artifact| {
        total.checked_add(artifact.size_bytes)
    });
    if selected_bytes.is_none_or(|total| total > MAX_INSTALL_BYTES) {
        return Err(GoogleFontsError::InvalidRequest);
    }
    let repository = installation_repository(app_data_dir);
    let family_id = family.id.clone();
    let already_installed = tauri::async_runtime::spawn_blocking(move || {
        repository
            .installed_artifact_ids(PROVIDER_ID, &family_id)
            .map_err(|_| GoogleFontsError::Database)
    })
    .await
    .map_err(|_| GoogleFontsError::Database)??;
    let already_installed_set = already_installed.iter().collect::<HashSet<_>>();
    let pending = selected
        .into_iter()
        .filter(|artifact| !already_installed_set.contains(&artifact.id))
        .collect::<Vec<_>>();

    if pending.is_empty() {
        return Ok(InstallPreparation::AlreadyInstalled(
            GoogleFontInstallResult {
                family_id: family.id,
                family_name: family.family,
                installed_artifact_ids: Vec::new(),
                already_installed_artifact_ids: already_installed,
            },
        ));
    }

    // The licence and the fonts do not depend on each other, so they are fetched together. The
    // fonts keep the order they were asked in, and the first failure stops the rest.
    // Built first so the stream holds plain futures, not a closure: a closure that borrows inside
    // a future the command runtime moves between threads trips a known compiler limitation.
    let fetches = pending
        .iter()
        .map(|artifact| cached_font(artifact, cache_dir))
        .collect::<Vec<_>>();
    let fonts = futures_util::stream::iter(fetches)
        .buffered(DOWNLOAD_CONCURRENCY)
        .try_collect::<Vec<_>>();
    let (license_path, downloads) =
        futures_util::future::try_join(preserve_license(&family, app_data_dir), fonts).await?;

    Ok(InstallPreparation::Ready(Box::new(PreparedInstall {
        family,
        source_commit: manifest.source_commit.clone(),
        license_path,
        downloads,
    })))
}

/// Installs what [`prepare_install`] fetched, once it is this install's turn.
///
/// What the ledger holds is asked again here. The same fonts may have been installed by a request
/// that was ahead in line, and those are reported as already there rather than installed twice.
///
/// `environment` is the computer the fonts go onto: the real one in the application, and one a
/// test controls everywhere else.
///
/// # Errors
///
/// Returns [`GoogleFontsError::Unfinished`] when an operation that never finished still holds one
/// of the fonts, [`GoogleFontsError::Database`] when the ledger cannot be read or written, and
/// [`GoogleFontsError::Platform`] when a font could not be installed. Nothing is left half
/// installed in any of those cases.
pub fn complete_install(
    turn: &OperationTurn,
    prepared: PreparedInstall,
    repository: &ManagedInstallationRepository,
    environment: &impl ManagedEnvironment,
) -> Result<GoogleFontInstallResult, GoogleFontsError> {
    let PreparedInstall {
        family,
        source_commit,
        license_path,
        mut downloads,
    } = prepared;
    let already_installed = repository
        .installed_artifact_ids(PROVIDER_ID, &family.id)
        .map_err(|_| GoogleFontsError::Database)?;
    downloads.retain(|download| !already_installed.contains(&download.artifact.id));

    let completed = if downloads.is_empty() {
        Vec::new()
    } else {
        journalled_install(
            turn,
            repository,
            environment,
            &family,
            &source_commit,
            &license_path,
            downloads,
        )?
    };

    Ok(GoogleFontInstallResult {
        family_id: family.id,
        family_name: family.family,
        installed_artifact_ids: completed
            .into_iter()
            .map(|installation| installation.artifact.id)
            .collect(),
        already_installed_artifact_ids: already_installed,
    })
}

/// Installs downloaded fonts under an operation journal, so the computer is never left carrying a
/// font `FontNest` cannot prove it placed.
///
/// The order matters and is the whole point: resolve every target, write the intent down, install,
/// then record the installations and close the intent record in one transaction. Failing anywhere
/// after the intent record exists leaves either a clean computer or a journal entry the next
/// launch cleans up.
fn journalled_install(
    turn: &OperationTurn,
    repository: &ManagedInstallationRepository,
    environment: &impl ManagedEnvironment,
    family: &GoogleFontFamily,
    source_commit: &str,
    license_path: &Path,
    downloads: Vec<DownloadedFont>,
) -> Result<Vec<CompletedInstallation>, GoogleFontsError> {
    // Every target is resolved before the computer changes, so the journal can describe the whole
    // operation up front rather than learn it as the work proceeds.
    let mut plans = Vec::with_capacity(downloads.len());
    for download in &downloads {
        plans.push(
            environment
                .plan_installation(
                    &download.artifact.file_name,
                    &download.artifact.git_blob_sha,
                    &download.metadata,
                )
                .map_err(|error| map_platform_error(&error))?,
        );
    }

    // Undoing an unfinished install removes what is at the paths its journal entry names. A path
    // that already holds something is refused here, before the entry exists: whatever is there
    // is not this install's to take back.
    if plans.iter().any(|plan| is_occupied(&plan.installed_path)) {
        return Err(map_platform_error(&FontPlatformError::TargetConflict));
    }

    // Nothing touches the filesystem or the registry until this intent record is committed. If
    // the process dies from here on, the next launch reads it and puts the computer back.
    let operation_id = new_operation_id(&family.id);
    let steps = downloads
        .iter()
        .zip(&plans)
        .map(|(download, plan)| OperationStep {
            artifact_id: download.artifact.id.clone(),
            display_name: plan.display_name.clone(),
            installed_path: plan.installed_path.to_string_lossy().into_owned(),
            registry_value_name: plan.registry_value_name.clone(),
            // An installation has nothing to set aside: undoing it removes what it wrote.
            quarantine_path: String::new(),
        })
        .collect::<Vec<_>>();
    repository.begin_operation(
        turn,
        &operation_id,
        OperationKind::Install,
        PROVIDER_ID,
        &steps,
    )?;

    let InstallBatchOutcome { completed, error } =
        install_batch(environment, downloads, plans, &operation_id);
    if let Some(error) = error {
        abandon_operation(repository, environment, &operation_id, &completed);
        return Err(error);
    }

    let records = completed
        .iter()
        .map(|installation| ManagedInstallationRecord {
            id: format!("{PROVIDER_ID}:{}", installation.artifact.id),
            provider: PROVIDER_ID.to_owned(),
            family_id: family.id.clone(),
            artifact_id: installation.artifact.id.clone(),
            family_name: family.family.clone(),
            display_name: installation.platform.display_name.clone(),
            source_commit: source_commit.to_owned(),
            source_hash: installation.artifact.git_blob_sha.clone(),
            installed_path: installation
                .platform
                .installed_path
                .to_string_lossy()
                .into_owned(),
            registry_value_name: installation.platform.registry_value_name.clone(),
            license: family.license.clone(),
            license_path: license_path.to_string_lossy().into_owned(),
            operation_id: operation_id.clone(),
        })
        .collect::<Vec<_>>();
    // Recording the installations and closing the journal entry is one transaction: FontNest only
    // ever claims a font it can prove it placed.
    if let Err(error) = repository.commit_operation(&operation_id, &records) {
        log::error!("Installed fonts could not be recorded, so they are being taken back: {error}");
        abandon_operation(repository, environment, &operation_id, &completed);
        return Err(GoogleFontsError::Database);
    }

    Ok(completed)
}

fn bundled_manifest() -> Result<&'static GoogleFontsManifest, GoogleFontsError> {
    MANIFEST
        .get_or_init(|| parse_manifest(BUNDLED_MANIFEST))
        .as_ref()
        .map_err(|_| GoogleFontsError::Manifest)
}

/// Takes back fonts this provider installed.
///
/// Nothing here decides what may be removed. Every artifact the ledger claims is proven against
/// the computer first, and the family name comes from the bundled manifest so the interface can
/// name what happened even when every artifact was refused.
///
/// # Errors
///
/// Returns [`GoogleFontsError::InvalidRequest`] for a family this build does not have,
/// [`GoogleFontsError::Database`] when the ledger cannot be read or written, and
/// [`GoogleFontsError::Platform`] when a proven font could not be taken out of service.
pub fn uninstall_fonts(
    turn: &OperationTurn,
    request: &UninstallGoogleFontRequest,
    app_data_dir: &Path,
) -> Result<GoogleFontUninstallResult, GoogleFontsError> {
    if !is_safe_id(&request.family_id)
        || request.artifact_ids.len() > MAX_INSTALL_ARTIFACTS
        || !request.artifact_ids.iter().all(|id| is_safe_id(id))
    {
        return Err(GoogleFontsError::InvalidRequest);
    }
    let family = bundled_manifest()?
        .families
        .iter()
        .find(|family| family.id == request.family_id)
        .ok_or(GoogleFontsError::InvalidRequest)?;

    let outcome = uninstall_family(
        turn,
        &installation_repository(app_data_dir),
        app_data_dir,
        PROVIDER_ID,
        &family.id,
        &request.artifact_ids,
        &SystemEnvironment,
    )
    .map_err(|error| match error {
        // The quarantine directory lives beside the ledger, so failing to write there is the same
        // kind of trouble: the storage FontNest keeps its own records in is unavailable.
        UninstallError::Ledger | UninstallError::Quarantine => GoogleFontsError::Database,
        UninstallError::Platform | UninstallError::Changed => GoogleFontsError::Platform,
    })?;

    Ok(GoogleFontUninstallResult {
        family_id: family.id.clone(),
        family_name: family.family.clone(),
        removed_artifact_ids: outcome
            .removed
            .into_iter()
            .map(|font| font.artifact_id)
            .collect(),
        refused: outcome
            .refused
            .into_iter()
            .map(|font| RefusedFontRemoval {
                artifact_id: font.artifact_id,
                display_name: font.display_name,
                reason: refusal_summary(font.reason),
            })
            .collect(),
    })
}

/// Says why a font was left alone in the interface's own terms, without leaking the paths and
/// registry names the checks were made against.
/// Turns a refusal into the summary the interface shows. Shared, so every surface that can refuse
/// a removal explains it in the same words.
pub(crate) const fn refusal_summary(refusal: OwnershipRefusal) -> FontRemovalRefusal {
    match refusal {
        OwnershipRefusal::UnknownProvider => FontRemovalRefusal::UnknownSource,
        OwnershipRefusal::FontDirectoryUnavailable => FontRemovalRefusal::LocationUnavailable,
        // A removal starts from a row, never from a bare file name, so it cannot be refused for
        // the name. If one ever were, the record is what the name disagreed with.
        OwnershipRefusal::LedgerPathMismatch | OwnershipRefusal::NotManagedName => {
            FontRemovalRefusal::RecordMismatch
        }
        OwnershipRefusal::Missing => FontRemovalRefusal::Missing,
        OwnershipRefusal::Redirected => FontRemovalRefusal::Redirected,
        OwnershipRefusal::OutsideManagedRoot => FontRemovalRefusal::OutsideFontFolder,
        OwnershipRefusal::ContentMismatch => FontRemovalRefusal::Changed,
        OwnershipRefusal::RegistryMismatch => FontRemovalRefusal::NotRegistered,
        OwnershipRefusal::Protected => FontRemovalRefusal::Protected,
        OwnershipRefusal::Unreadable => FontRemovalRefusal::Unreadable,
        OwnershipRefusal::Unfinished => FontRemovalRefusal::Unfinished,
    }
}

/// What the bundled manifest says one artifact is.
///
/// This is the answer uninstall authorization starts from, which is why it reads from the manifest
/// compiled into the binary rather than from anything the ledger recorded at install time.
#[must_use]
pub fn manifest_artifact(provider: &str, artifact_id: &str) -> Option<ProviderArtifact> {
    if provider != PROVIDER_ID {
        return None;
    }
    bundled_manifest()
        .ok()?
        .families
        .iter()
        .flat_map(|family| &family.artifacts)
        .find(|artifact| artifact.id == artifact_id)
        .map(|artifact| ProviderArtifact {
            file_name: artifact.file_name.clone(),
            content_hash: artifact.git_blob_sha.clone(),
            size_bytes: artifact.size_bytes,
        })
}

/// Which font in the bundled manifest installs under exactly this managed file name.
///
/// A rebuild of the ledger asks this about a file it found in the per-user font folder, to learn
/// what the provider's own record says the file must hold and which family it belongs to. The
/// answer comes from the manifest compiled into the binary, so nothing on the computer can make
/// it say more than the provider published.
#[must_use]
pub fn manifest_font_named(managed_name: &str) -> Option<PublishedFont> {
    // A managed name carries the start of the artifact's digest, which rules out all but a
    // handful of artifacts before any name is built to compare.
    let digest_prefix = managed_name
        .strip_prefix(MANAGED_FILE_PREFIX)?
        .split('-')
        .next()
        .filter(|prefix| !prefix.is_empty())?;
    let manifest = bundled_manifest().ok()?;
    manifest.families.iter().find_map(|family| {
        family
            .artifacts
            .iter()
            .filter(|artifact| {
                artifact
                    .git_blob_sha
                    .get(..digest_prefix.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(digest_prefix))
            })
            .find(|artifact| {
                managed_file_name(&artifact.file_name, &artifact.git_blob_sha)
                    .is_ok_and(|name| name == managed_name)
            })
            .map(|artifact| PublishedFont {
                provider: PROVIDER_ID.to_owned(),
                family_id: family.id.clone(),
                family_name: family.family.clone(),
                artifact_id: artifact.id.clone(),
                source_commit: manifest.source_commit.clone(),
                license: family.license.clone(),
                artifact: ProviderArtifact {
                    file_name: artifact.file_name.clone(),
                    content_hash: artifact.git_blob_sha.clone(),
                    size_bytes: artifact.size_bytes,
                },
            })
    })
}

fn installation_repository(app_data_dir: &Path) -> ManagedInstallationRepository {
    ManagedInstallationRepository::in_app_data_dir(app_data_dir)
}

fn family_summary(family: &GoogleFontFamily, installed: bool) -> GoogleFontFamilySummary {
    GoogleFontFamilySummary {
        id: family.id.clone(),
        family: family.family.clone(),
        category: family.category.clone(),
        subsets: family.subsets.clone(),
        license: family.license.clone(),
        artifact_count: u32::try_from(family.artifacts.len()).unwrap_or(u32::MAX),
        preview_artifact_id: family.preview_artifact_id.clone(),
        variable: family_is_variable(family),
        last_modified: family.last_modified.clone(),
        installed,
    }
}

fn artifact_summary(artifact: &GoogleFontArtifact, installed: bool) -> GoogleFontArtifactSummary {
    GoogleFontArtifactSummary {
        id: artifact.id.clone(),
        file_name: artifact.file_name.clone(),
        style: artifact.style.clone(),
        format: artifact.format.clone(),
        size_bytes: u32::try_from(artifact.size_bytes)
            .expect("validated Google Fonts artifacts are smaller than u32::MAX"),
        installed,
    }
}

async fn cached_font(
    artifact: &GoogleFontArtifact,
    cache_dir: &Path,
) -> Result<DownloadedFont, GoogleFontsError> {
    let cache_path = cache_dir
        .join("google-fonts")
        .join(format!("{}.ttf", artifact.git_blob_sha));
    if let Some(bytes) = read_verified_cache(
        &cache_path,
        artifact.size_bytes,
        &artifact.git_blob_sha,
        MAX_FONT_BYTES,
    )
    .await?
    {
        let metadata = validate_font(&bytes).map_err(|_| GoogleFontsError::FontValidation)?;
        return Ok(DownloadedFont {
            artifact: artifact.clone(),
            bytes,
            metadata,
        });
    }

    let bytes = download_verified(
        &artifact.download_url,
        artifact.size_bytes,
        &artifact.git_blob_sha,
        MAX_FONT_BYTES,
    )
    .await?;
    let metadata = validate_font(&bytes).map_err(|_| GoogleFontsError::FontValidation)?;
    write_cache_file(cache_path, bytes.clone()).await?;

    Ok(DownloadedFont {
        artifact: artifact.clone(),
        bytes,
        metadata,
    })
}

async fn preserve_license(
    family: &GoogleFontFamily,
    app_data_dir: &Path,
) -> Result<PathBuf, GoogleFontsError> {
    let manifest = bundled_manifest()?;
    let safe_license = family
        .license
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                '-'
            }
        })
        .collect::<String>();
    let path = app_data_dir
        .join("licenses")
        .join("google-fonts")
        .join(format!(
            "{}-{}-{safe_license}.txt",
            family.id.trim_start_matches("gf:").replace(':', "-"),
            &manifest.source_commit[..12]
        ));
    if read_verified_cache(
        &path,
        family.license_size_bytes,
        &family.license_git_blob_sha,
        MAX_LICENSE_BYTES,
    )
    .await?
    .is_some()
    {
        return Ok(path);
    }
    let bytes = download_verified(
        &family.license_url,
        family.license_size_bytes,
        &family.license_git_blob_sha,
        MAX_LICENSE_BYTES,
    )
    .await?;
    std::str::from_utf8(&bytes).map_err(|_| GoogleFontsError::Integrity)?;
    write_cache_file(path.clone(), bytes).await?;
    Ok(path)
}

async fn read_verified_cache(
    path: &Path,
    expected_size: u64,
    expected_sha: &str,
    maximum_size: u64,
) -> Result<Option<Vec<u8>>, GoogleFontsError> {
    let path = path.to_path_buf();
    let read_path = path.clone();
    let bytes = tauri::async_runtime::spawn_blocking(move || std::fs::read(read_path))
        .await
        .map_err(|_| GoogleFontsError::Download)?;
    match bytes {
        Ok(bytes)
            if u64::try_from(bytes.len()).unwrap_or(u64::MAX) == expected_size
                && expected_size <= maximum_size
                && git_blob_sha(&bytes).eq_ignore_ascii_case(expected_sha) =>
        {
            Ok(Some(bytes))
        }
        Ok(_) => {
            let _ = tauri::async_runtime::spawn_blocking(move || std::fs::remove_file(path)).await;
            Ok(None)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(GoogleFontsError::Download),
    }
}

async fn download_verified(
    url: &str,
    expected_size: u64,
    expected_sha: &str,
    maximum_size: u64,
) -> Result<Vec<u8>, GoogleFontsError> {
    if expected_size == 0 || expected_size > maximum_size {
        return Err(GoogleFontsError::Integrity);
    }
    let response = download_client()?
        .get(url)
        .header(reqwest::header::USER_AGENT, "FontNest/0.1")
        .send()
        .await
        .map_err(|_| GoogleFontsError::Download)?;
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|length| length > maximum_size)
    {
        return Err(GoogleFontsError::Download);
    }

    let mut stream = response.bytes_stream();
    let mut bytes = Vec::with_capacity(usize::try_from(expected_size).unwrap_or_default());
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| GoogleFontsError::Download)?;
        if u64::try_from(bytes.len() + chunk.len()).unwrap_or(u64::MAX) > maximum_size {
            return Err(GoogleFontsError::Integrity);
        }
        bytes.extend_from_slice(&chunk);
    }
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) != expected_size
        || !git_blob_sha(&bytes).eq_ignore_ascii_case(expected_sha)
    {
        return Err(GoogleFontsError::Integrity);
    }
    Ok(bytes)
}

/// The shared client, with the rules every download keeps: HTTPS only, no redirects, 30 seconds.
fn download_client() -> Result<&'static reqwest::Client, GoogleFontsError> {
    DOWNLOAD_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(30))
                .build()
                .inspect_err(|error| log::error!("FontNest could not set up downloads: {error}"))
                .ok()
        })
        .as_ref()
        .ok_or(GoogleFontsError::Download)
}

async fn write_cache_file(path: PathBuf, bytes: Vec<u8>) -> Result<(), GoogleFontsError> {
    tauri::async_runtime::spawn_blocking(move || {
        let parent = path.parent().ok_or(GoogleFontsError::Download)?;
        std::fs::create_dir_all(parent).map_err(|_| GoogleFontsError::Download)?;
        if path.exists() {
            return Ok(());
        }
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let temp = parent.join(format!(".fontnest-{}-{nonce}.tmp", std::process::id()));
        std::fs::write(&temp, bytes).map_err(|_| GoogleFontsError::Download)?;
        match std::fs::rename(&temp, &path) {
            Ok(()) => Ok(()),
            Err(_) if path.exists() => {
                let _ = std::fs::remove_file(temp);
                Ok(())
            }
            Err(_) => {
                let _ = std::fs::remove_file(temp);
                Err(GoogleFontsError::Download)
            }
        }
    })
    .await
    .map_err(|_| GoogleFontsError::Download)?
}

/// Carries out journalled plans in order, stopping at the first refusal. Nothing is rolled back
/// here: the caller owns undoing a failed operation, so a batch that stops halfway and a process
/// that dies halfway are cleaned up by the same code.
fn install_batch(
    environment: &impl ManagedEnvironment,
    downloads: Vec<DownloadedFont>,
    plans: Vec<PlatformInstallation>,
    operation_id: &str,
) -> InstallBatchOutcome {
    let mut completed = Vec::with_capacity(downloads.len());
    for (download, plan) in downloads.into_iter().zip(plans) {
        if let Err(error) = environment.install_font(&download.bytes, &plan, operation_id) {
            return InstallBatchOutcome {
                completed,
                error: Some(map_platform_error(&error)),
            };
        }
        completed.push(CompletedInstallation {
            artifact: download.artifact,
            platform: plan,
        });
    }
    // Once for the family, not once per file: a batch that stopped early is rolled back, and the
    // rollback announces the change itself.
    if !completed.is_empty() {
        environment.announce_font_change();
    }
    InstallBatchOutcome {
        completed,
        error: None,
    }
}

/// Takes back everything a failed operation installed and, only when the computer really is clean
/// again, closes its journal entry. Anything that survives the rollback keeps the entry open on
/// purpose, so the next launch finishes the job instead of leaving fonts nothing accounts for.
fn abandon_operation(
    repository: &ManagedInstallationRepository,
    environment: &impl ManagedEnvironment,
    operation_id: &str,
    completed: &[CompletedInstallation],
) {
    if !roll_back(environment, completed, operation_id) {
        log::error!(
            "A failed font installation could not be fully undone. FontNest will finish undoing it at the next launch."
        );
        return;
    }
    if let Err(error) = repository.discard_operation(operation_id) {
        log::error!(
            "An undone font operation stayed in the journal: {error}. The next launch closes it; nothing is left on the computer."
        );
    }
}

/// Rolls back in reverse order and reports whether every step succeeded. Every installation is
/// attempted even after one fails, because a font left registered is worse than a wasted call.
fn roll_back(
    environment: &impl ManagedEnvironment,
    completed: &[CompletedInstallation],
    operation_id: &str,
) -> bool {
    let mut clean = true;
    for installation in completed.iter().rev() {
        if let Err(error) = environment.roll_back_installation(&installation.platform, operation_id)
        {
            log::error!(
                "An installed font could not be taken back: {error} ({})",
                installation.artifact.id
            );
            clean = false;
        }
    }
    clean
}

/// A single operation's identity, unique across processes and across runs within a process.
fn new_operation_id(family_id: &str) -> String {
    let started = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{PROVIDER_ID}:{family_id}:{started}:{}", std::process::id())
}

fn map_platform_error(_error: &FontPlatformError) -> GoogleFontsError {
    #[cfg(not(any(windows, target_os = "linux")))]
    if matches!(_error, FontPlatformError::UnsupportedPlatform) {
        return GoogleFontsError::UnsupportedPlatform;
    }
    GoogleFontsError::Platform
}

fn parse_manifest(json: &str) -> Result<GoogleFontsManifest, String> {
    let manifest: GoogleFontsManifest =
        serde_json::from_str(json).map_err(|_| "invalid_manifest".to_owned())?;

    if manifest.schema_version != MANIFEST_SCHEMA_VERSION
        || manifest.generated_at.trim().is_empty()
        || manifest.snapshot.trim().is_empty()
        || !is_hex_sha(&manifest.source_commit)
        || manifest.families.is_empty()
    {
        return Err("invalid_manifest".to_owned());
    }

    let mut family_ids = HashSet::new();
    let mut artifact_ids = HashSet::new();

    for family in &manifest.families {
        if !family.id.starts_with("gf:")
            || !is_safe_id(&family.id)
            || family.family.trim().is_empty()
            || family.category.trim().is_empty()
            || family.subsets.iter().any(|subset| subset.trim().is_empty())
            || family.license.trim().is_empty()
            || family.last_modified.trim().is_empty()
            || family.version.trim().is_empty()
            || family.artifacts.is_empty()
            || family.popularity_rank == Some(0)
            || family.trending_rank == Some(0)
            || !family_ids.insert(family.id.as_str())
            || !is_hex_sha(&family.license_git_blob_sha)
            || family.license_size_bytes == 0
            || family.license_size_bytes > 256 * 1024
            || !is_trusted_repository_url(&family.license_url, &manifest.source_commit)
        {
            return Err("invalid_manifest".to_owned());
        }

        let mut preview_found = false;
        for artifact in &family.artifacts {
            if artifact.id == family.preview_artifact_id {
                preview_found = true;
            }
            if !artifact.id.starts_with(&format!("{}:", family.id))
                || !is_safe_id(&artifact.id)
                || artifact.file_name.trim().is_empty()
                || artifact.style.trim().is_empty()
                || artifact.format != "TrueType"
                || !artifact.file_name.to_ascii_lowercase().ends_with(".ttf")
                || !is_hex_sha(&artifact.git_blob_sha)
                || artifact.size_bytes == 0
                || artifact.size_bytes > MAX_FONT_BYTES
                || !artifact_ids.insert(artifact.id.as_str())
                || !is_trusted_repository_url(&artifact.download_url, &manifest.source_commit)
            {
                return Err("invalid_manifest".to_owned());
            }
        }

        if !preview_found {
            return Err("invalid_manifest".to_owned());
        }
    }

    Ok(manifest)
}

fn catalogue_page(
    manifest: &GoogleFontsManifest,
    request: &GoogleFontPageRequest,
    installed_family_ids: &HashSet<String>,
) -> GoogleFontPage {
    let query_terms = request
        .query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    let category = request.category.trim().to_lowercase();
    let subset = request.subset.trim().to_lowercase();
    let technology = request.technology.trim().to_lowercase();
    let availability = request.availability.trim().to_lowercase();
    let mut filtered = manifest
        .families
        .iter()
        .filter(|family| {
            let searchable = format!(
                "{} {} {} {}",
                family.family,
                family.category,
                family.subsets.join(" "),
                family.license
            )
            .to_lowercase();
            let category_matches = category.is_empty()
                || category == "all"
                || family.category.eq_ignore_ascii_case(&category);
            let subset_matches = subset.is_empty()
                || subset == "all"
                || family
                    .subsets
                    .iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(&subset));
            let variable = family_is_variable(family);
            let technology_matches = match technology.as_str() {
                "variable" => variable,
                "static" => !variable,
                _ => true,
            };
            let installed = installed_family_ids.contains(&family.id);
            let availability_matches = match availability.as_str() {
                "managed" => installed,
                "available" => !installed,
                _ => true,
            };
            category_matches
                && subset_matches
                && technology_matches
                && availability_matches
                && query_terms.iter().all(|term| searchable.contains(term))
        })
        .collect::<Vec<_>>();
    match request.sort.trim().to_lowercase().as_str() {
        "name-desc" => {
            filtered.sort_by_cached_key(|family| family.family.to_lowercase());
            filtered.reverse();
        }
        "recent" => filtered.sort_by(|left, right| {
            right
                .last_modified
                .cmp(&left.last_modified)
                .then_with(|| left.family.cmp(&right.family))
        }),
        "styles" => filtered.sort_by(|left, right| {
            right
                .artifacts
                .len()
                .cmp(&left.artifacts.len())
                .then_with(|| left.family.cmp(&right.family))
        }),
        "popular" => filtered.sort_by(|left, right| {
            rank_key(left.popularity_rank)
                .cmp(&rank_key(right.popularity_rank))
                .then_with(|| left.family.cmp(&right.family))
        }),
        "trending" => filtered.sort_by(|left, right| {
            rank_key(left.trending_rank)
                .cmp(&rank_key(right.trending_rank))
                .then_with(|| left.family.cmp(&right.family))
        }),
        _ => filtered.sort_by_cached_key(|family| family.family.to_lowercase()),
    }
    let total = filtered.len();
    let limit = if request.limit == 0 {
        60
    } else {
        request.limit.min(MAX_CATALOGUE_PAGE_SIZE)
    };
    let offset = request.offset.min(total);
    let family_ids = filtered
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|family| family.id.clone())
        .collect();

    GoogleFontPage {
        family_ids,
        total,
        offset,
        limit,
    }
}

/// Ranked families sort ahead of unranked ones; rank 1 is the strongest.
fn rank_key(rank: Option<u32>) -> u32 {
    rank.unwrap_or(u32::MAX)
}

fn family_is_variable(family: &GoogleFontFamily) -> bool {
    family
        .artifacts
        .iter()
        .any(|artifact| artifact.style.starts_with("Variable"))
}

/// Whether a page request asks for something the catalogue offers: a bounded query and filter
/// and sort values from the closed lists. Checked by the command before any work, and again by
/// [`list_fonts`].
pub(crate) fn is_valid_page_request(request: &GoogleFontPageRequestDto) -> bool {
    request.query.chars().count() <= 120
        && filter_token_is_valid(&request.category)
        && filter_token_is_valid(&request.subset)
        && matches!(
            request.technology.trim().to_ascii_lowercase().as_str(),
            "" | "all" | "variable" | "static"
        )
        && matches!(
            request.availability.trim().to_ascii_lowercase().as_str(),
            "" | "all" | "managed" | "available"
        )
        && matches!(
            request.sort.trim().to_ascii_lowercase().as_str(),
            "" | "name-asc" | "name-desc" | "recent" | "styles" | "popular" | "trending"
        )
}

fn filter_token_is_valid(value: &str) -> bool {
    value.len() <= 48
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn selected_artifacts(
    manifest: &GoogleFontsManifest,
    family_id: &str,
    artifact_ids: &[String],
) -> Result<Vec<GoogleFontArtifact>, String> {
    if artifact_ids.is_empty() || artifact_ids.len() > MAX_INSTALL_ARTIFACTS {
        return Err("invalid_artifact_selection".to_owned());
    }

    let family = manifest
        .families
        .iter()
        .find(|family| family.id == family_id)
        .ok_or_else(|| "invalid_artifact_selection".to_owned())?;
    let unique_ids = artifact_ids.iter().collect::<HashSet<_>>();
    if unique_ids.len() != artifact_ids.len() {
        return Err("invalid_artifact_selection".to_owned());
    }

    artifact_ids
        .iter()
        .map(|artifact_id| {
            family
                .artifacts
                .iter()
                .find(|artifact| artifact.id == *artifact_id)
                .cloned()
                .ok_or_else(|| "invalid_artifact_selection".to_owned())
        })
        .collect()
}

fn is_hex_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The shape every family and artifact ID in the bundled manifest has. Anything else cannot name
/// one, so it is refused before the manifest is read.
pub(crate) fn is_safe_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 160
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b':' | b'-')
        })
}

fn is_trusted_repository_url(value: &str, source_commit: &str) -> bool {
    let Ok(url) = Url::parse(value) else {
        return false;
    };
    url.scheme() == "https"
        && url.host_str() == Some("raw.githubusercontent.com")
        && url.query().is_none()
        && url.fragment().is_none()
        && url
            .path()
            .starts_with(&format!("/google/fonts/{source_commit}/"))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{
        DownloadedFont, GoogleFontPageRequest, PROVIDER_ID, PreparedInstall, catalogue_page,
        complete_install, download_client, git_blob_sha, parse_manifest, selected_artifacts,
    };
    use crate::font_platform::ValidatedFontMetadata;
    use crate::managed_faults::FakeComputer;
    use crate::managed_installations::{ManagedInstallationRecord, ManagedInstallationRepository};
    use crate::managed_operations::OperationTurn;

    const MANIFEST: &str = r#"
    {
      "schemaVersion": 1,
      "generatedAt": "2026-07-18T00:00:00.000Z",
      "sourceCommit": "0123456789abcdef0123456789abcdef01234567",
      "snapshot": "fixture",
      "families": [
        {
          "id": "gf:inter",
          "family": "Inter",
          "category": "sans-serif",
          "subsets": ["latin"],
          "license": "OFL-1.1",
          "licenseUrl": "https://raw.githubusercontent.com/google/fonts/0123456789abcdef0123456789abcdef01234567/ofl/inter/OFL.txt",
          "licenseGitBlobSha": "21f6aff961064c2e429f570995e446bcdd555422",
          "licenseSizeBytes": 4377,
          "lastModified": "2026-07-18",
          "version": "fixture",
          "popularityRank": 2,
          "trendingRank": 1,
          "previewArtifactId": "gf:inter:regular",
          "artifacts": [
            {
              "id": "gf:inter:regular",
              "fileName": "Inter.ttf",
              "style": "Variable",
              "format": "TrueType",
              "downloadUrl": "https://raw.githubusercontent.com/google/fonts/0123456789abcdef0123456789abcdef01234567/ofl/inter/Inter.ttf",
              "gitBlobSha": "4c20c9e8d7c89c5f0f6f7b4ea989b7e7f4e6c8b2",
              "sizeBytes": 4
            }
          ]
        },
        {
          "id": "gf:source-serif-4",
          "family": "Source Serif 4",
          "category": "serif",
          "subsets": ["latin"],
          "license": "OFL-1.1",
          "licenseUrl": "https://raw.githubusercontent.com/google/fonts/0123456789abcdef0123456789abcdef01234567/ofl/sourceserif4/OFL.txt",
          "licenseGitBlobSha": "318074ec9d43c936a56ee1dae92999f4df073ce8",
          "licenseSizeBytes": 4400,
          "lastModified": "2026-07-18",
          "version": "fixture",
          "popularityRank": 1,
          "previewArtifactId": "gf:source-serif-4:regular",
          "artifacts": [
            {
              "id": "gf:source-serif-4:regular",
              "fileName": "SourceSerif4.ttf",
              "style": "Variable",
              "format": "TrueType",
              "downloadUrl": "https://raw.githubusercontent.com/google/fonts/0123456789abcdef0123456789abcdef01234567/ofl/sourceserif4/SourceSerif4.ttf",
              "gitBlobSha": "6c20c9e8d7c89c5f0f6f7b4ea989b7e7f4e6c8b2",
              "sizeBytes": 4
            }
          ]
        }
      ]
    }
    "#;

    /// Inter, downloaded and waiting for its turn.
    fn a_waiting_install() -> PreparedInstall {
        let manifest = parse_manifest(MANIFEST).expect("a trusted manifest");
        let family = manifest.families[0].clone();
        PreparedInstall {
            downloads: vec![DownloadedFont {
                artifact: family.artifacts[0].clone(),
                bytes: b"font".to_vec(),
                metadata: ValidatedFontMetadata {
                    family_name: "Inter".to_owned(),
                    full_name: "Inter Regular".to_owned(),
                },
            }],
            family,
            source_commit: manifest.source_commit,
            license_path: std::path::PathBuf::from("inter-OFL.txt"),
        }
    }

    fn a_ledger(root: &std::path::Path) -> ManagedInstallationRepository {
        let repository = ManagedInstallationRepository::in_app_data_dir(root);
        repository.initialize().expect("the migrations");
        repository
    }

    // Two installs of one family can be downloaded before either has its turn. The second finds
    // out when its turn comes, from the ledger as it is then, and installs nothing twice.
    #[test]
    fn a_family_installed_while_this_one_waited_is_already_installed() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = a_ledger(temp.path());
        repository
            .commit_operation(
                "google-fonts:earlier",
                &[ManagedInstallationRecord {
                    id: "google-fonts:gf:inter:regular".to_owned(),
                    provider: PROVIDER_ID.to_owned(),
                    family_id: "gf:inter".to_owned(),
                    artifact_id: "gf:inter:regular".to_owned(),
                    family_name: "Inter".to_owned(),
                    display_name: "Inter Regular".to_owned(),
                    source_commit: String::new(),
                    source_hash: "4c20c9e8d7c89c5f0f6f7b4ea989b7e7f4e6c8b2".to_owned(),
                    installed_path: "FontNest-4c20c9e8d7c8-Inter.ttf".to_owned(),
                    registry_value_name: "Inter Regular (TrueType)".to_owned(),
                    license: "OFL-1.1".to_owned(),
                    license_path: String::new(),
                    operation_id: "google-fonts:earlier".to_owned(),
                }],
            )
            .expect("the other install");

        // A computer inside the test's own directory, which this install must not get as far as.
        let computer = FakeComputer::in_profile(temp.path());

        let result = complete_install(
            &OperationTurn::for_test(),
            a_waiting_install(),
            &repository,
            &computer,
        )
        .expect("there is nothing left to do");

        assert!(result.installed_artifact_ids.is_empty());
        assert_eq!(
            result.already_installed_artifact_ids,
            vec!["gf:inter:regular"]
        );
        assert!(computer.registry().is_empty(), "nothing was installed");
        assert!(!computer.font_directory().exists());
    }

    #[test]
    fn bundled_manifest_is_validated_before_use() {
        let manifest = parse_manifest(MANIFEST).expect("a trusted manifest");

        assert_eq!(manifest.source_commit.len(), 40);
        assert_eq!(manifest.snapshot, "fixture");
        assert_eq!(manifest.families.len(), 2);
    }

    #[test]
    fn catalogue_search_is_bounded_and_category_aware() {
        let manifest = parse_manifest(MANIFEST).expect("a trusted manifest");
        let installed_family_ids = HashSet::new();
        let page = catalogue_page(
            &manifest,
            &GoogleFontPageRequest {
                query: "source".to_owned(),
                category: "serif".to_owned(),
                subset: "all".to_owned(),
                technology: "all".to_owned(),
                availability: "all".to_owned(),
                sort: "name-asc".to_owned(),
                offset: 0,
                limit: 500,
            },
            &installed_family_ids,
        );

        assert_eq!(page.family_ids, vec!["gf:source-serif-4"]);
        assert_eq!(page.total, 1);
        assert_eq!(page.limit, 100);
    }

    #[test]
    fn catalogue_filters_before_pagination_and_sorts_the_result() {
        let manifest = parse_manifest(MANIFEST).expect("a trusted manifest");
        let installed_family_ids = HashSet::from(["gf:inter".to_owned()]);
        let page = catalogue_page(
            &manifest,
            &GoogleFontPageRequest {
                query: String::new(),
                category: "all".to_owned(),
                subset: "latin".to_owned(),
                technology: "variable".to_owned(),
                availability: "managed".to_owned(),
                sort: "name-desc".to_owned(),
                offset: 0,
                limit: 60,
            },
            &installed_family_ids,
        );

        assert_eq!(page.family_ids, vec!["gf:inter"]);
        assert_eq!(page.total, 1);
    }

    #[test]
    fn popularity_and_trending_sorts_follow_the_snapshot_ranks() {
        let manifest = parse_manifest(MANIFEST).expect("a trusted manifest");
        let installed_family_ids = HashSet::new();
        let request = |sort: &str| GoogleFontPageRequest {
            query: String::new(),
            category: "all".to_owned(),
            subset: "all".to_owned(),
            technology: "all".to_owned(),
            availability: "all".to_owned(),
            sort: sort.to_owned(),
            offset: 0,
            limit: 60,
        };

        assert_eq!(
            catalogue_page(&manifest, &request("popular"), &installed_family_ids).family_ids,
            vec!["gf:source-serif-4", "gf:inter"]
        );
        // Source Serif 4 carries no trending rank, so it falls behind the ranked family.
        assert_eq!(
            catalogue_page(&manifest, &request("trending"), &installed_family_ids).family_ids,
            vec!["gf:inter", "gf:source-serif-4"]
        );
    }

    #[test]
    fn install_selection_cannot_cross_family_boundaries() {
        let manifest = parse_manifest(MANIFEST).expect("a trusted manifest");
        let error = selected_artifacts(
            &manifest,
            "gf:inter",
            &["gf:source-serif-4:regular".to_owned()],
        )
        .expect_err("an artifact from another family must be rejected");

        assert_eq!(error, "invalid_artifact_selection");
    }

    // A client per download meant a new TLS handshake for every file of a family and every preview
    // in Discover. Every download asks for the same one, so its connections are reused.
    #[test]
    fn every_download_shares_one_client() {
        let first = download_client().expect("the client builds");
        let second = download_client().expect("the client is still there");

        assert!(std::ptr::eq(first, second));
    }

    #[test]
    fn downloaded_bytes_are_verified_as_git_blobs() {
        assert_eq!(
            git_blob_sha(b"test"),
            "30d74d258442c7c65512eafab474568dd706c430"
        );
    }
}

/// What the file `FontNest` actually ships has to satisfy.
///
/// The fixture above proves the rules on two families; these run the same code against
/// `resources/google-fonts.json` at its real size. A refresh that drops the ranks, collides two
/// installed file names, or produces a facet the interface cannot ask for leaves every fixture
/// test green, because the fixture never grows a Kannada subset or a family with eighteen styles.
#[cfg(test)]
mod shipped_manifest_tests {
    use std::collections::{BTreeSet, HashMap, HashSet};

    use super::{
        BUNDLED_MANIFEST, GoogleFontPageRequest, GoogleFontsError, GoogleFontsManifest,
        MANIFEST_SCHEMA_VERSION, MAX_CATALOGUE_PAGE_SIZE, MAX_INSTALL_ARTIFACTS, MAX_INSTALL_BYTES,
        PROVIDER_ID, artifact_bytes, catalogue_page, family_is_variable, is_valid_page_request,
        manifest_artifact, parse_manifest, selected_artifacts,
    };
    use crate::dto::GoogleFontPageRequest as GoogleFontPageRequestDto;
    use crate::font_platform::managed_file_name;
    use crate::local_fonts::PreviewStore;
    use crate::managed_ownership::ProviderArtifact;

    /// A snapshot that lost most of its catalogue is a broken refresh, not a smaller Google Fonts.
    /// The shipped snapshot carries 1,928 families and 3,571 artifacts; these floors leave room for
    /// upstream to retire fonts without leaving room for a truncated download to pass.
    const MINIMUM_FAMILIES: usize = 1_500;
    const MINIMUM_ARTIFACTS: usize = 3_000;

    fn shipped() -> GoogleFontsManifest {
        parse_manifest(BUNDLED_MANIFEST).expect("the bundled snapshot must pass its own validation")
    }

    fn page(category: &str, subset: &str, technology: &str) -> GoogleFontPageRequest {
        GoogleFontPageRequest {
            query: String::new(),
            category: category.to_owned(),
            subset: subset.to_owned(),
            technology: technology.to_owned(),
            availability: "all".to_owned(),
            sort: "name-asc".to_owned(),
            offset: 0,
            limit: MAX_CATALOGUE_PAGE_SIZE,
        }
    }

    /// The same request as it arrives from the interface, which is where the filter values are
    /// checked before anything reads the catalogue.
    fn requested(category: &str, subset: &str) -> GoogleFontPageRequestDto {
        GoogleFontPageRequestDto {
            query: String::new(),
            category: category.to_owned(),
            subset: subset.to_owned(),
            technology: "all".to_owned(),
            availability: "all".to_owned(),
            sort: "name-asc".to_owned(),
            offset: 0,
            limit: 60,
        }
    }

    #[test]
    fn the_shipped_snapshot_passes_the_validation_every_command_starts_with() {
        let manifest = shipped();
        let artifacts = manifest
            .families
            .iter()
            .map(|family| family.artifacts.len())
            .sum::<usize>();

        assert_eq!(manifest.schema_version, MANIFEST_SCHEMA_VERSION);
        // The snapshot label names the commit the artifacts were read from, so the two fields
        // cannot drift into describing different revisions of the upstream repository.
        assert!(
            manifest.snapshot.ends_with(&manifest.source_commit[..12]),
            "snapshot {} does not name commit {}",
            manifest.snapshot,
            manifest.source_commit
        );
        assert!(
            manifest.families.len() >= MINIMUM_FAMILIES,
            "the snapshot carries only {} families",
            manifest.families.len()
        );
        assert!(
            artifacts >= MINIMUM_ARTIFACTS,
            "the snapshot carries only {artifacts} artifacts"
        );
        // `artifact_summary` narrows the declared size to a u32 for the interface and panics if it
        // does not fit, so no shipped artifact may be that large.
        assert!(
            manifest
                .families
                .iter()
                .flat_map(|family| &family.artifacts)
                .all(|artifact| u32::try_from(artifact.size_bytes).is_ok())
        );
    }

    // A saved preview is kept by its family ID, in the same list as the installed families'
    // (`family:<32 hex>`), and the interface tells the two apart by the shape of the ID. So every
    // shipped family has to carry the provider's prefix, and none may look like a catalogue ID.
    #[test]
    fn every_shipped_family_id_is_recognisably_a_google_fonts_id() {
        for family in &shipped().families {
            assert!(
                family
                    .id
                    .strip_prefix("gf:")
                    .is_some_and(|slug| !slug.is_empty() && !slug.contains(':')),
                "{} is not `gf:<slug>`",
                family.id
            );
        }
    }

    // The inspector asks about the same file once for its tables and again for every glyph the
    // person looks at. A file the preview store already holds is answered from there: this runs
    // with no cache folder and must not reach for the network.
    #[test]
    fn a_held_artifact_is_read_from_the_preview_store() {
        let manifest = shipped();
        let artifact = &manifest.families[0].artifacts[0];
        let store = PreviewStore::default();
        let held = store.insert_keyed(&artifact.git_blob_sha, b"verified earlier".to_vec());
        let nowhere = tempfile::tempdir().expect("a folder");

        let bytes = tauri::async_runtime::block_on(artifact_bytes(
            &artifact.id,
            &nowhere.path().join("never-created"),
            &store,
        ))
        .expect("the held bytes");

        assert!(std::sync::Arc::ptr_eq(&bytes, &held.bytes));
        assert!(!nowhere.path().join("never-created").exists());
    }

    #[test]
    fn an_artifact_the_manifest_does_not_list_is_refused_before_anything_is_fetched() {
        let store = PreviewStore::default();
        let nowhere = tempfile::tempdir().expect("a folder");

        for artifact_id in [
            "",
            "gf:inter:000000000000",
            "gf:no-such-family:0123456789ab",
            "../secret",
            "C:\\Windows\\Fonts\\arial.ttf",
            "face:0123456789abcdef0123456789abcdef",
        ] {
            let refused =
                tauri::async_runtime::block_on(artifact_bytes(artifact_id, nowhere.path(), &store))
                    .expect_err("an unknown artifact");

            assert!(
                matches!(refused, GoogleFontsError::InvalidRequest),
                "{artifact_id:?} was not refused as an invalid request"
            );
        }
    }

    #[test]
    fn every_shipped_artifact_answers_the_ownership_lookup_with_its_own_record() {
        let manifest = shipped();

        for artifact in manifest
            .families
            .iter()
            .flat_map(|family| &family.artifacts)
        {
            assert_eq!(
                manifest_artifact(PROVIDER_ID, &artifact.id),
                Some(ProviderArtifact {
                    file_name: artifact.file_name.clone(),
                    content_hash: artifact.git_blob_sha.clone(),
                    size_bytes: artifact.size_bytes,
                }),
                "{} does not describe itself to the ownership check that has to prove it",
                artifact.id
            );
        }

        let known = &manifest.families[0].artifacts[0].id;
        assert_eq!(manifest_artifact("google-fonts-mirror", known), None);
    }

    #[test]
    fn every_shipped_artifact_takes_a_distinct_managed_file_name() {
        let manifest = shipped();
        let mut names = HashSet::new();

        for artifact in manifest
            .families
            .iter()
            .flat_map(|family| &family.artifacts)
        {
            let name = managed_file_name(&artifact.file_name, &artifact.git_blob_sha)
                .unwrap_or_else(|_| panic!("{} cannot be given a managed file name", artifact.id));
            // Two artifacts landing on one name would install over each other, and the ownership
            // proof for one would then be measured against the other's bytes.
            assert!(
                names.insert(name.clone()),
                "{name} is claimed by more than one artifact"
            );
        }
    }

    #[test]
    fn every_facet_in_the_shipped_snapshot_can_be_asked_for() {
        let manifest = shipped();
        let installed = HashSet::new();
        let categories = manifest
            .families
            .iter()
            .map(|family| family.category.clone())
            .collect::<BTreeSet<_>>();
        let subsets = manifest
            .families
            .iter()
            .flat_map(|family| family.subsets.iter().cloned())
            .collect::<BTreeSet<_>>();

        for category in &categories {
            assert!(
                is_valid_page_request(&requested(category, "all")),
                "the {category} category is in the snapshot but cannot be requested"
            );
            assert!(
                catalogue_page(&manifest, &page(category, "all", "all"), &installed).total > 0,
                "filtering to {category} finds nothing"
            );
        }

        for subset in &subsets {
            assert!(
                is_valid_page_request(&requested("all", subset)),
                "the {subset} subset is in the snapshot but cannot be requested"
            );
            assert!(
                catalogue_page(&manifest, &page("all", subset, "all"), &installed).total > 0,
                "filtering to {subset} finds nothing"
            );
        }
    }

    #[test]
    fn paging_the_shipped_catalogue_reaches_every_family_exactly_once() {
        let manifest = shipped();
        let installed = HashSet::new();
        let names = manifest
            .families
            .iter()
            .map(|family| (family.id.as_str(), family.family.to_lowercase()))
            .collect::<HashMap<_, _>>();
        let mut seen = Vec::with_capacity(manifest.families.len());
        let mut offset = 0;

        loop {
            let request = GoogleFontPageRequest {
                offset,
                ..page("all", "all", "all")
            };
            let served = catalogue_page(&manifest, &request, &installed);
            assert_eq!(served.total, manifest.families.len());
            assert_eq!(served.limit, MAX_CATALOGUE_PAGE_SIZE);
            if served.family_ids.is_empty() {
                break;
            }
            offset += served.family_ids.len();
            seen.extend(served.family_ids);
        }

        assert_eq!(seen.len(), manifest.families.len());
        assert_eq!(
            seen.iter().collect::<HashSet<_>>().len(),
            seen.len(),
            "a family is served on two pages"
        );
        // Paging is offset based, so the order has to be total. Two families the sort leaves equal
        // could swap between requests and hide one of them behind the other.
        for pair in seen.windows(2) {
            let earlier = &names[pair[0].as_str()];
            let later = &names[pair[1].as_str()];
            assert!(
                earlier < later,
                "{earlier} and {later} are not ordered against each other"
            );
        }
    }

    #[test]
    fn the_shipped_ranks_order_the_catalogue_without_ties() {
        let manifest = shipped();
        let mut popularity = HashSet::new();
        let mut trending = HashSet::new();

        for family in &manifest.families {
            // Without both ranks the popularity and trending sorts silently collapse onto the
            // alphabetical tiebreak, and a shared rank leaves the order between two families
            // arbitrary.
            let (Some(popularity_rank), Some(trending_rank)) =
                (family.popularity_rank, family.trending_rank)
            else {
                panic!("{} is missing a popularity or trending rank", family.id);
            };
            assert!(
                popularity.insert(popularity_rank),
                "popularity rank {popularity_rank} is shared by more than one family"
            );
            assert!(
                trending.insert(trending_rank),
                "trending rank {trending_rank} is shared by more than one family"
            );
        }
    }

    #[test]
    fn every_shipped_family_fits_a_single_install_request() {
        let manifest = shipped();

        for family in &manifest.families {
            let artifact_ids = family
                .artifacts
                .iter()
                .map(|artifact| artifact.id.clone())
                .collect::<Vec<_>>();
            let bytes = family
                .artifacts
                .iter()
                .map(|artifact| artifact.size_bytes)
                .sum::<u64>();

            // Installing every style of a family is one request, so a family past either limit
            // could only be refused as invalid, with nothing to tell the person to do differently.
            assert!(
                artifact_ids.len() <= MAX_INSTALL_ARTIFACTS,
                "{} carries {} styles, more than one request may install",
                family.id,
                artifact_ids.len()
            );
            assert!(
                bytes <= MAX_INSTALL_BYTES,
                "installing all of {} would ask for {bytes} bytes",
                family.id
            );
            selected_artifacts(&manifest, &family.id, &artifact_ids)
                .unwrap_or_else(|_| panic!("{} cannot select its own styles", family.id));
        }
    }

    #[test]
    fn the_technology_filter_splits_the_whole_shipped_catalogue() {
        let manifest = shipped();
        let installed = HashSet::new();
        let variable = catalogue_page(&manifest, &page("all", "all", "variable"), &installed).total;
        let fixed = catalogue_page(&manifest, &page("all", "all", "static"), &installed).total;
        let counted = manifest
            .families
            .iter()
            .filter(|family| family_is_variable(family))
            .count();

        assert_eq!(variable, counted);
        assert_eq!(variable + fixed, manifest.families.len());
        // The filter reads the artifact style, so a refresh that renames the variable styles would
        // leave one side of it answering nothing.
        assert!(
            variable > 0 && fixed > 0,
            "the technology filter puts every family on one side"
        );
    }
}
