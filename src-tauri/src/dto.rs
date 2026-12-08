use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct AppUpdateInfo {
    pub current_version: String,
    pub version: String,
    pub notes: String,
    pub published_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "event", content = "data", rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum AppUpdateEvent {
    DownloadStarted {
        total: Option<u32>,
    },
    DownloadProgress {
        downloaded: u32,
        total: Option<u32>,
    },
    /// Downloaded and verified, and waiting for a font operation to finish first.
    WaitingForFonts,
    Installing,
}

/// How this copy of `FontNest` takes a new version, which depends on how it was installed. See
/// `app_update` for why the packages are not installed by `FontNest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum AppUpdateMethod {
    /// `FontNest` downloads and verifies the new installer, and closes while it runs.
    WindowsInstaller,
    /// `FontNest` downloads and verifies the new `AppImage`, puts it in place of this one and
    /// starts it.
    AppImage,
    /// Installed from the `.deb` on the release page. `FontNest` checks for a new version, and
    /// the person installs the new package.
    DebPackage,
    /// Installed from the `.rpm` on the release page. `FontNest` checks for a new version, and
    /// the person installs the new package.
    RpmPackage,
    /// Installed some other way, such as a distribution's own package or a build from source.
    /// Whatever installed it updates it, and `FontNest` does not check.
    Elsewhere,
}

impl AppUpdateMethod {
    /// Whether `FontNest` installs a new version itself.
    #[must_use]
    pub const fn installs_in_app(self) -> bool {
        matches!(self, Self::WindowsInstaller | Self::AppImage)
    }

    /// Whether the person is sent to the release page for the new package.
    #[must_use]
    pub const fn sends_to_release_page(self) -> bool {
        matches!(self, Self::DebPackage | Self::RpmPackage)
    }
}

/// What a check for a new version found, and how this copy would take it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct AppUpdateCheck {
    pub method: AppUpdateMethod,
    /// The newer version, or `None` when this one is the newest or, for
    /// [`AppUpdateMethod::Elsewhere`], when nothing was checked.
    pub update: Option<AppUpdateInfo>,
}

/// Where a font came from, ordered from the fonts the operating system owns to the ones
/// somebody added. Ordering matters: it decides how a family lists mixed origins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum FontOrigin {
    /// Shipped with the operating system.
    SystemDefault,
    /// Installed for everyone on this computer.
    MachineInstalled,
    /// Installed for the current user only.
    UserInstalled,
    /// Loaded from somewhere `FontNest` cannot attribute.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontFaceSummary {
    pub id: String,
    pub post_script_name: String,
    pub style_name: String,
    pub style: String,
    pub weight: u16,
    pub format: String,
    pub origin: FontOrigin,
    pub file_name: String,
    pub face_index: u32,
    pub monospaced: bool,
    /// Carries variation axes, so one file covers a range of weights or widths.
    pub variable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontFaceMetrics {
    pub units_per_em: u16,
    pub ascender: i16,
    pub capital_height: Option<i16>,
    pub capital_height_source: &'static str,
    pub x_height: Option<i16>,
    pub x_height_source: &'static str,
    pub baseline: i16,
    pub descender: i16,
    pub line_gap: i16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontFaceNames {
    pub full_name: Option<String>,
    pub version: Option<String>,
    pub manufacturer: Option<String>,
    pub designer: Option<String>,
    pub description: Option<String>,
    pub license: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontVariationAxis {
    pub tag: String,
    pub name_id: u16,
    pub minimum: f32,
    pub default: f32,
    pub maximum: f32,
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontEmbeddingProperties {
    pub permissions: Option<String>,
    pub subsetting_allowed: bool,
    pub outline_embedding_allowed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontFaceProperties {
    pub glyph_count: u16,
    pub unicode_codepoint_count: u32,
    pub table_count: u16,
    pub weight: u16,
    pub width: u16,
    pub italic_angle: f32,
    pub traits: Vec<String>,
    pub embedding: FontEmbeddingProperties,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontFaceInspection {
    pub face_id: String,
    pub parser_name: &'static str,
    pub parser_version: &'static str,
    pub metrics: FontFaceMetrics,
    pub names: FontFaceNames,
    pub properties: FontFaceProperties,
    pub variation_axes: Vec<FontVariationAxis>,
    pub unicode_codepoints: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontGlyphVariationValue {
    pub tag: String,
    pub value: f32,
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontGlyphOutlineRequest {
    pub face_id: String,
    pub codepoint: u32,
    pub variations: Vec<FontGlyphVariationValue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontGlyphBounds {
    pub x_min: i16,
    pub y_min: i16,
    pub x_max: i16,
    pub y_max: i16,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontGlyphOutlinePoint {
    pub x: f32,
    pub y: f32,
    pub kind: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontGlyphOutlineHandle {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontGlyphOutline {
    pub face_id: String,
    pub codepoint: u32,
    pub glyph_id: u16,
    pub glyph_name: Option<String>,
    pub units_per_em: u16,
    pub advance_width: Option<u16>,
    pub left_side_bearing: Option<i16>,
    pub bounds: Option<FontGlyphBounds>,
    pub path_data: String,
    pub points: Vec<FontGlyphOutlinePoint>,
    pub handles: Vec<FontGlyphOutlineHandle>,
    pub contour_count: u16,
    pub outline_available: bool,
}

/// How much of one parser-snapshot section made it into the document.
///
/// The snapshot is a bounded diagnostic sample, so every capped section reports what it
/// carries against what the face actually holds; the interface says so rather than letting
/// a partial list read as the whole font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontParserJsonSection {
    pub included: u32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontParserJsonRequest {
    pub face_id: String,
    /// Caller-generated ID for this export, so it can be cancelled while it still runs.
    pub export_id: String,
}

/// Ordered messages for one parser-snapshot export.
///
/// The document arrives in chunks instead of as a single string: a large snapshot never
/// becomes one oversized IPC payload, and the interface can show progress and give up part
/// way through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(
    tag = "event",
    content = "data",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum FontParserJsonEvent {
    Started {
        face_id: String,
        parser_name: &'static str,
        parser_version: &'static str,
        total_bytes: u32,
        chunk_count: u32,
        truncated: bool,
        unicode_mappings: FontParserJsonSection,
        glyphs: FontParserJsonSection,
    },
    Chunk {
        index: u32,
        text: String,
    },
    Finished,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontFamilySummary {
    pub id: String,
    pub name: String,
    pub face_count: u32,
    pub file_count: u32,
    pub styles: Vec<String>,
    pub weights: Vec<u16>,
    pub formats: Vec<String>,
    pub origins: Vec<FontOrigin>,
    pub monospaced: bool,
    /// True when any face in the family carries variation axes.
    pub variable: bool,
    pub has_conflict: bool,
    pub faces: Vec<FontFaceSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontCatalogue {
    pub families: Vec<FontFamilySummary>,
    pub family_count: u32,
    pub face_count: u32,
    pub conflict_count: u32,
    pub scan_duration_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct GoogleFontPageRequest {
    pub query: String,
    pub category: String,
    pub subset: String,
    pub technology: String,
    pub availability: String,
    pub sort: String,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct GoogleFontFamilySummary {
    pub id: String,
    pub family: String,
    pub category: String,
    pub subsets: Vec<String>,
    pub license: String,
    pub artifact_count: u32,
    pub preview_artifact_id: String,
    pub variable: bool,
    pub last_modified: String,
    pub installed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct GoogleFontPage {
    pub families: Vec<GoogleFontFamilySummary>,
    pub total: u32,
    pub offset: u32,
    pub limit: u32,
    pub snapshot: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct GoogleFontArtifactSummary {
    pub id: String,
    pub file_name: String,
    pub style: String,
    pub format: String,
    pub size_bytes: u32,
    pub installed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct GoogleFontFamilyDetails {
    pub id: String,
    pub family: String,
    pub category: String,
    pub subsets: Vec<String>,
    pub license: String,
    pub last_modified: String,
    pub version: String,
    pub preview_artifact_id: String,
    pub artifacts: Vec<GoogleFontArtifactSummary>,
}

/// One glyph of a Google Fonts file that is not installed, named by its artifact ID.
///
/// The answer is a [`FontGlyphOutline`] whose `face_id` carries that artifact ID: the inspector
/// reads an installed face and a provider file through the same shapes.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct GoogleFontGlyphOutlineRequest {
    pub artifact_id: String,
    pub codepoint: u32,
    pub variations: Vec<FontGlyphVariationValue>,
}

/// A parser-snapshot export of a Google Fonts file that is not installed. The events are the
/// ones [`FontParserJsonRequest`] produces, with the artifact ID in `Started.face_id`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct GoogleFontParserJsonRequest {
    pub artifact_id: String,
    /// Caller-generated ID for this export, so it can be cancelled while it still runs.
    pub export_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct GoogleFontPreview {
    pub artifact_id: String,
    pub font_family: String,
    /// `fontnest-preview` URL for the verified bytes. Never a data URL and never a path:
    /// the web view fetches through the internal protocol by opaque handle.
    pub preview_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct InstallGoogleFontRequest {
    pub family_id: String,
    pub artifact_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct GoogleFontInstallResult {
    pub family_id: String,
    pub family_name: String,
    pub installed_artifact_ids: Vec<String>,
    pub already_installed_artifact_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct UninstallGoogleFontRequest {
    pub family_id: String,
    /// The artifacts to remove. An empty list means every artifact of the family that `FontNest`
    /// installed.
    pub artifact_ids: Vec<String>,
}

/// Why `FontNest` would not remove a font it has a record of installing.
///
/// Each value names the check that stopped, because a font somebody replaced and a ledger somebody
/// edited need different things said about them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum FontRemovalRefusal {
    /// The font came from a source this version of `FontNest` no longer knows.
    UnknownSource,
    /// The per-user font folder could not be located.
    LocationUnavailable,
    /// The record disagrees with where the font would have been installed.
    RecordMismatch,
    /// The font is no longer where it was installed.
    Missing,
    /// The path leads somewhere else now, through a link or a second name for the file.
    Redirected,
    /// The file resolved outside the per-user font folder.
    OutsideFontFolder,
    /// The file no longer holds the bytes that were installed.
    Changed,
    /// The font registration no longer points at this file.
    NotRegistered,
    /// The font is protected by the operating system.
    Protected,
    /// The font file could not be read.
    Unreadable,
    /// An earlier operation on the font never finished, and the next launch settles it.
    Unfinished,
}

/// One font a removal left alone, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct RefusedFontRemoval {
    pub artifact_id: String,
    pub display_name: String,
    pub reason: FontRemovalRefusal,
}

/// What removing one managed font did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontRemovalReport {
    /// True when the font was taken out of service and set aside.
    pub removed: bool,
    /// True when an earlier request had already removed it, so there was nothing left to do.
    pub already_removed: bool,
    /// Set when `FontNest` would not remove it, with the check that stopped. The font is still
    /// installed and still registered.
    pub refused: Option<RefusedFontRemoval>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct GoogleFontUninstallResult {
    pub family_id: String,
    pub family_name: String,
    pub removed_artifact_ids: Vec<String>,
    /// Fonts `FontNest` would not remove. They are still installed and still registered.
    pub refused: Vec<RefusedFontRemoval>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct LocalFontFaceSummary {
    pub face_index: u32,
    pub family_name: String,
    pub subfamily_name: String,
    pub full_name: String,
    pub post_script_name: String,
    pub is_variable: bool,
    pub glyph_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ValidatedLocalFont {
    /// Opaque handle the internal preview protocol resolves to validated bytes.
    pub handle: String,
    /// Synthetic family name so a duplicate installed family cannot shadow the preview.
    pub preview_family: String,
    /// Internal-protocol URL the web view loads the validated bytes from.
    pub preview_url: String,
    /// Sanitized display file name. Never an authoritative filesystem path.
    pub file_name: String,
    pub format: String,
    pub face_count: u32,
    pub faces: Vec<LocalFontFaceSummary>,
}

/// Why `FontNest` cannot mutate managed font state right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum ManagedStorageRecovery {
    /// The managed-installation ledger could not be opened, created, or migrated, or it failed
    /// while the operations an earlier run left unfinished were being settled.
    LedgerUnavailable,
    /// The ledger was written by a newer `FontNest` than this one.
    SchemaTooNew,
    /// Another `FontNest` process holds the writer lock for managed font state.
    Locked,
    /// The ledger is there and is not intact: its structure is broken, part of it is missing, or
    /// it holds something this build cannot read. Trying again does not fix this one.
    LedgerDamaged,
    /// The per-user font folder, or the folder removed fonts are set aside in, is not the plain
    /// folder it has to be.
    ManagedFolderUnusable,
}

/// The operating system whose rules this build installs fonts by.
///
/// The interface names the system in a few places ("installed for your Windows account"), and
/// what it names has to be the system the font was really installed on. Only this build knows
/// which that is, so it says, and the interface never guesses from the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum FontPlatform {
    /// Fonts go in the account's font folder and are registered for the account.
    Windows,
    /// Fonts go in `FontNest`'s own folder inside the per-user font folder fontconfig reads.
    Linux,
    /// A system this build shows and previews fonts on, and installs none.
    Unsupported,
}

impl FontPlatform {
    /// The one this build was compiled for.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else {
            Self::Unsupported
        }
    }
}

/// Whether installing, updating, uninstalling, repairing, and restoring fonts are available in
/// this session. Browsing, previewing, and inspecting stay available either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ManagedStorageStatus {
    pub writable: bool,
    pub reason: Option<ManagedStorageRecovery>,
    /// Which system's rules fonts are installed by, for the wording that names it.
    pub platform: FontPlatform,
    /// Interrupted font operations undone during this launch, so the session can say what it
    /// cleaned up instead of the user meeting fonts they never finished installing.
    pub recovered_operations: u32,
    /// Operations `FontNest` has given up undoing, including ones from earlier launches. Their
    /// files are still on the computer.
    pub quarantined_operations: u32,
}

/// One font `FontNest` has installed on this computer, whatever put it there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ManagedFontSummary {
    /// The identifier a removal names it by.
    pub id: String,
    /// Which source put it here: a provider, or this computer.
    pub provider: String,
    pub family_name: String,
    pub display_name: String,
    /// True when the font came from a file somebody imported rather than from a provider.
    pub imported: bool,
}

/// One font a removal set aside, and has not been asked to put back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct QuarantinedFontSummary {
    pub id: String,
    /// Which copy of the font this is. Putting one back or deleting it names the copy as well as
    /// the font, so a request made about this one can never reach another.
    pub copy_id: String,
    pub provider: String,
    pub family_name: String,
    pub display_name: String,
    pub imported: bool,
    /// Seconds since the Unix epoch, so the interface can say how long ago.
    ///
    /// Typed as a number rather than left to the default: this crosses as JSON, where it is a
    /// number, and a binding that said `bigint` would describe something that never arrives.
    #[ts(type = "number")]
    pub removed_at: i64,
    /// What the set-aside file is holding, so the space can be named before it is reclaimed.
    /// Zero when the file is no longer there to measure.
    pub size_bytes: u32,
}

/// What putting one set-aside font back did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontRestoreReport {
    /// True when an earlier request had already put it back, so there was nothing left to do.
    pub already_restored: bool,
}

/// What deleting one set-aside font did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct FontDiscardReport {
    /// The space it freed. Zero when there was nothing left to delete.
    pub freed_bytes: u32,
    /// True when an earlier request had already deleted it.
    pub already_deleted: bool,
}

/// Everything `FontNest` is looking after: what is installed, and what it has set aside.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ManagedFontInventory {
    pub installed: Vec<ManagedFontSummary>,
    pub quarantined: Vec<QuarantinedFontSummary>,
}

/// What rebuilding a damaged font ledger would record, worked out without changing anything.
///
/// Every font counted here was proven against the computer as it is now. The saved copy only
/// suggested which fonts to check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct LedgerRebuildPlan {
    /// Names exactly this plan. Confirming sends it back, and a rebuild that would no longer
    /// record the same thing is refused.
    pub plan_id: String,
    /// When the saved copy the plan starts from was written, in seconds since the Unix epoch.
    /// `None` when no saved copy is a sound ledger, so only the font folder was looked at.
    #[ts(type = "number | null")]
    pub saved_copy_at: Option<i64>,
    /// Fonts the rebuilt ledger will list as installed by `FontNest`.
    pub installed: u32,
    /// How many of those the saved copy did not list: they were found in the font folder, and
    /// the file itself shows `FontNest` installed it.
    pub adopted: u32,
    /// Fonts the saved copy lists that are gone or changed, and so are left out.
    pub left_out: u32,
    /// Files in the font folder that carry a `FontNest` name and could not be shown to be its own.
    pub unproven: u32,
    /// Set-aside copies the rebuilt ledger will still offer to put back.
    pub set_aside: u32,
    /// Set-aside copies the saved copy lists that are gone or changed.
    pub set_aside_left_out: u32,
}

/// What rebuilding the font ledger did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct LedgerRebuildReport {
    /// Fonts the rebuilt ledger lists as installed by `FontNest`.
    pub installed: u32,
    /// Set-aside copies it still offers to put back.
    pub set_aside: u32,
    /// Whether the session may change managed fonts now. The checks a start makes were made
    /// again on the rebuilt ledger, so this can still say no, with the reason.
    pub status: ManagedStorageStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommandError {
    pub code: &'static str,
    pub message: &'static str,
}

impl CommandError {
    pub const fn customization_unavailable() -> Self {
        Self {
            code: "customization_unavailable",
            message: "FontNest could not read its customization folder. The shipped look and layout are still in use.",
        }
    }

    pub const fn invalid_customization_request() -> Self {
        Self {
            code: "invalid_customization_request",
            message: "That theme, layout or mod name is not one FontNest recognizes.",
        }
    }

    pub const fn catalogue_unavailable() -> Self {
        Self {
            code: "catalogue_unavailable",
            message: "FontNest could not read the installed font catalogue. Try scanning again.",
        }
    }

    pub const fn managed_inventory_unavailable() -> Self {
        Self {
            code: "managed_inventory_unavailable",
            message: "FontNest could not read what it has installed.",
        }
    }

    pub const fn font_discard_failed() -> Self {
        Self {
            code: "font_discard_failed",
            message: "FontNest could not delete that set-aside font. It is still there.",
        }
    }

    /// Putting back or deleting a copy that is not set aside any more.
    pub const fn set_aside_copy_missing() -> Self {
        Self {
            code: "set_aside_copy_missing",
            message: "That set-aside copy is no longer there, so FontNest left everything as it is.",
        }
    }

    pub const fn font_already_put_back() -> Self {
        Self {
            code: "font_already_put_back",
            message: "That font has been put back, so there was nothing to delete.",
        }
    }

    /// An operation on this font failed earlier and is waiting for the next launch to settle it.
    pub const fn font_operation_unfinished() -> Self {
        Self {
            code: "font_operation_unfinished",
            message: "An earlier change to this font did not finish. Restart FontNest so it can put things right, then try again.",
        }
    }

    pub const fn invalid_managed_font_request() -> Self {
        Self {
            code: "invalid_managed_font_request",
            message: "That is not a font FontNest has a record of.",
        }
    }

    pub const fn font_restore_conflict() -> Self {
        Self {
            code: "font_restore_conflict",
            message: "Another font is already installed under that name, so FontNest left this one set aside. Remove the other font, then try again.",
        }
    }

    pub const fn font_restore_failed() -> Self {
        Self {
            code: "font_restore_failed",
            message: "FontNest could not put that font back. It is still set aside.",
        }
    }

    pub const fn import_failed() -> Self {
        Self {
            code: "import_failed",
            message: "FontNest could not finish importing those fonts. Nothing was left half installed.",
        }
    }

    pub const fn preferences_unavailable() -> Self {
        Self {
            code: "preferences_unavailable",
            message: "FontNest could not save your settings. They will apply until you quit.",
        }
    }

    pub const fn preferences_from_newer_version() -> Self {
        Self {
            code: "preferences_from_newer_version",
            message: "Your settings were saved by a newer version of FontNest, so this version won't change them. Changes you make now last until you quit.",
        }
    }

    pub const fn update_check_failed() -> Self {
        Self {
            code: "update_check_failed",
            message: "FontNest could not check for updates. Check your connection and try again.",
        }
    }

    pub const fn release_notes_unavailable() -> Self {
        Self {
            code: "release_notes_unavailable",
            message: "FontNest could not fetch the latest release notes. Showing the bundled copy.",
        }
    }

    pub const fn update_unavailable() -> Self {
        Self {
            code: "update_unavailable",
            message: "That FontNest update is no longer available. Check again.",
        }
    }

    pub const fn update_changed() -> Self {
        Self {
            code: "update_changed",
            message: "A newer FontNest update became available. Check again before installing.",
        }
    }

    pub const fn update_install_failed() -> Self {
        Self {
            code: "update_install_failed",
            message: "FontNest could not install the update. Check your connection and try again.",
        }
    }

    pub const fn update_not_in_app() -> Self {
        Self {
            code: "update_not_in_app",
            message: "This copy of FontNest cannot install its own updates. Install the new version the way you installed this one.",
        }
    }

    pub const fn release_page_unavailable() -> Self {
        Self {
            code: "release_page_unavailable",
            message: "FontNest could not open the release page. Open the address shown here in your browser.",
        }
    }

    pub const fn font_face_unavailable() -> Self {
        Self {
            code: "font_face_unavailable",
            message: "That font face is no longer available. Scan your library again.",
        }
    }

    pub const fn font_file_unavailable() -> Self {
        Self {
            code: "font_file_unavailable",
            message: "That font is not stored as a file FontNest can open.",
        }
    }

    pub const fn font_file_reveal_failed() -> Self {
        Self {
            code: "font_file_reveal_failed",
            message: "FontNest could not open that font in your file manager.",
        }
    }

    pub const fn font_parser_unavailable() -> Self {
        Self {
            code: "font_parser_unavailable",
            message: "FontNest could not parse the selected font face.",
        }
    }

    pub const fn invalid_glyph_request() -> Self {
        Self {
            code: "invalid_glyph_request",
            message: "That glyph outline request is not valid.",
        }
    }

    pub const fn invalid_parser_export_request() -> Self {
        Self {
            code: "invalid_parser_export_request",
            message: "That parser export request is not valid.",
        }
    }

    pub const fn too_many_parser_exports() -> Self {
        Self {
            code: "too_many_parser_exports",
            message: "Too many parser exports are already running. Wait for one to finish.",
        }
    }

    pub const fn font_glyph_unavailable() -> Self {
        Self {
            code: "font_glyph_unavailable",
            message: "The selected font does not expose that character as a glyph.",
        }
    }

    pub const fn local_font_unreadable() -> Self {
        Self {
            code: "local_font_unreadable",
            message: "FontNest could not read that font file. Check that it still exists.",
        }
    }

    pub const fn local_font_too_large() -> Self {
        Self {
            code: "local_font_too_large",
            message: "That font file is too large for FontNest to preview.",
        }
    }

    pub const fn local_font_invalid() -> Self {
        Self {
            code: "local_font_invalid",
            message: "That file is not a valid desktop font FontNest can preview.",
        }
    }

    pub const fn online_catalogue_unavailable() -> Self {
        Self {
            code: "online_catalogue_unavailable",
            message: "FontNest could not open the bundled Google Fonts catalogue.",
        }
    }

    pub const fn invalid_google_font_request() -> Self {
        Self {
            code: "invalid_google_font_request",
            message: "That Google Fonts selection is no longer available. Refresh and try again.",
        }
    }

    pub const fn font_download_failed() -> Self {
        Self {
            code: "font_download_failed",
            message: "FontNest could not securely download that font. Check your connection and try again.",
        }
    }

    pub const fn font_validation_failed() -> Self {
        Self {
            code: "font_validation_failed",
            message: "The downloaded file did not match the trusted Google Fonts catalogue.",
        }
    }

    pub const fn font_install_failed() -> Self {
        Self {
            code: "font_install_failed",
            message: if cfg!(windows) {
                "Windows could not install that font for the current user."
            } else {
                "FontNest could not put that font in your font folder."
            },
        }
    }

    pub const fn font_uninstall_failed() -> Self {
        Self {
            code: "font_uninstall_failed",
            message: "FontNest could not finish removing that font. Nothing was deleted.",
        }
    }

    pub const fn managed_storage_unavailable() -> Self {
        Self {
            code: "managed_storage_unavailable",
            message: "FontNest could not open its managed-installation ledger.",
        }
    }

    /// The refusal a managed operation returns while `FontNest` is in read-only recovery mode.
    pub const fn managed_storage_recovery(reason: ManagedStorageRecovery) -> Self {
        match reason {
            ManagedStorageRecovery::LedgerUnavailable => Self {
                code: "managed_storage_recovery",
                message: "FontNest could not open its managed-installation ledger, so installing and removing fonts is switched off until it recovers.",
            },
            ManagedStorageRecovery::SchemaTooNew => Self {
                code: "managed_storage_schema_too_new",
                message: "This font ledger was written by a newer FontNest. Update FontNest to manage fonts again.",
            },
            ManagedStorageRecovery::Locked => Self {
                code: "managed_storage_locked",
                message: "Another FontNest is already running and managing fonts on this computer.",
            },
            ManagedStorageRecovery::LedgerDamaged => Self {
                code: "managed_storage_damaged",
                message: "FontNest's font ledger is damaged, so installing and removing fonts is switched off. Fonts that are already installed stay as they are. You can rebuild the ledger in Settings.",
            },
            ManagedStorageRecovery::ManagedFolderUnusable => Self {
                code: "managed_storage_folder_unusable",
                message: "FontNest cannot use the folder fonts are installed into, or the one removed fonts are set aside in, so installing and removing fonts is switched off.",
            },
        }
    }

    pub const fn invalid_ledger_rebuild_request() -> Self {
        Self {
            code: "invalid_ledger_rebuild_request",
            message: "That is not a rebuild FontNest worked out. Review it again.",
        }
    }

    pub const fn ledger_rebuild_not_needed() -> Self {
        Self {
            code: "ledger_rebuild_not_needed",
            message: "FontNest's font ledger is not damaged, so there is nothing to rebuild.",
        }
    }

    pub const fn ledger_rebuild_changed() -> Self {
        Self {
            code: "ledger_rebuild_changed",
            message: "The fonts on this computer changed after you reviewed the rebuild. Review it again.",
        }
    }

    pub const fn ledger_rebuild_newer_copy() -> Self {
        Self {
            code: "ledger_rebuild_newer_copy",
            message: "A saved copy of the font ledger was written by a newer FontNest. Update FontNest, then rebuild the ledger.",
        }
    }

    pub const fn ledger_rebuild_folder_unusable() -> Self {
        Self {
            code: "ledger_rebuild_folder_unusable",
            message: "FontNest cannot use the folder fonts are installed into, or the one removed fonts are set aside in, so it cannot rebuild the font ledger.",
        }
    }

    pub const fn ledger_rebuild_failed() -> Self {
        Self {
            code: "ledger_rebuild_failed",
            message: "FontNest could not rebuild its font ledger. No font was changed.",
        }
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    pub const fn font_platform_unsupported() -> Self {
        Self {
            code: "font_platform_unsupported",
            message: "FontNest installs fonts on Windows and Linux only.",
        }
    }

    pub const fn untrusted_origin() -> Self {
        Self {
            code: "untrusted_origin",
            message: "FontNest only takes this request from its own window.",
        }
    }
}
