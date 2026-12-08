import { Channel, invoke } from '@tauri-apps/api/core';

import type { AppUpdateEvent } from '$lib/bindings/AppUpdateEvent';
import type { AppUpdateCheck } from '$lib/bindings/AppUpdateCheck';
import type { CustomizationSnapshot } from '$lib/bindings/CustomizationSnapshot';
import type { CustomizeOutcome } from '$lib/bindings/CustomizeOutcome';
import type { FontCatalogue } from '$lib/bindings/FontCatalogue';
import type { FontDiscardReport } from '$lib/bindings/FontDiscardReport';
import type { FontFaceInspection } from '$lib/bindings/FontFaceInspection';
import type { FontGlyphOutline } from '$lib/bindings/FontGlyphOutline';
import type { FontGlyphOutlineRequest } from '$lib/bindings/FontGlyphOutlineRequest';
import type { FontParserJsonEvent } from '$lib/bindings/FontParserJsonEvent';
import type { FontParserJsonRequest } from '$lib/bindings/FontParserJsonRequest';
import type { GoogleFontFamilyDetails } from '$lib/bindings/GoogleFontFamilyDetails';
import type { GoogleFontGlyphOutlineRequest } from '$lib/bindings/GoogleFontGlyphOutlineRequest';
import type { GoogleFontInstallResult } from '$lib/bindings/GoogleFontInstallResult';
import type { GoogleFontPage } from '$lib/bindings/GoogleFontPage';
import type { GoogleFontPageRequest } from '$lib/bindings/GoogleFontPageRequest';
import type { GoogleFontParserJsonRequest } from '$lib/bindings/GoogleFontParserJsonRequest';
import type { GoogleFontPreview } from '$lib/bindings/GoogleFontPreview';
import type { GoogleFontUninstallResult } from '$lib/bindings/GoogleFontUninstallResult';
import type { ImportOutcome } from '$lib/bindings/ImportOutcome';
import type { ImportPlan } from '$lib/bindings/ImportPlan';
import type { FontRemovalReport } from '$lib/bindings/FontRemovalReport';
import type { FontRestoreReport } from '$lib/bindings/FontRestoreReport';
import type { LedgerRebuildPlan } from '$lib/bindings/LedgerRebuildPlan';
import type { LedgerRebuildReport } from '$lib/bindings/LedgerRebuildReport';
import type { ManagedFontInventory } from '$lib/bindings/ManagedFontInventory';
import type { LoadedPreferences } from '$lib/bindings/LoadedPreferences';
import type { ManagedStorageStatus } from '$lib/bindings/ManagedStorageStatus';
import type { ModContext } from '$lib/bindings/ModContext';
import type { ModEvent } from '$lib/bindings/ModEvent';
import type { ModRender } from '$lib/bindings/ModRender';
import type { Preferences } from '$lib/bindings/Preferences';
import type { ValidatedLocalFont } from '$lib/bindings/ValidatedLocalFont';

export function scanInstalledFonts(): Promise<FontCatalogue> {
	return invoke<FontCatalogue>('scan_installed_fonts');
}

export function inspectFontFace(faceId: string): Promise<FontFaceInspection> {
	return invoke<FontFaceInspection>('inspect_font_face', { faceId });
}

export function inspectFontGlyphOutline(
	request: FontGlyphOutlineRequest
): Promise<FontGlyphOutline> {
	return invoke<FontGlyphOutline>('inspect_font_glyph_outline', { request });
}

/**
 * Streams a face's parser snapshot. It arrives as ordered chunks rather than one string,
 * so a large font never becomes a single oversized payload.
 */
export function exportFontFaceParserJson(
	request: FontParserJsonRequest,
	onEvent: (event: FontParserJsonEvent) => void
): Promise<void> {
	const channel = new Channel<FontParserJsonEvent>();
	channel.onmessage = onEvent;
	return invoke<void>('export_font_face_parser_json', { request, onEvent: channel });
}

/** Abandons a running export. Unknown IDs are ignored. */
export function cancelFontFaceParserExport(exportId: string): Promise<void> {
	return invoke<void>('cancel_font_face_parser_export', { exportId });
}

export function fontFaceFilePath(faceId: string): Promise<string> {
	return invoke<string>('font_face_file_path', { faceId });
}

/** Resolves to false when only the containing folder could be opened. */
export function revealFontFaceFile(faceId: string): Promise<boolean> {
	return invoke<boolean>('reveal_font_face_file', { faceId });
}

export function validateFontFile(path: string): Promise<ValidatedLocalFont> {
	return invoke<ValidatedLocalFont>('validate_font_file', { path });
}

/**
 * Registers the exact bytes of one scanned face for preview and resolves to its opaque
 * handle and synthetic family name. Rust reads the file, lifts the face out of its
 * collection, and revalidates it, so the web view renders that face rather than whatever
 * the OS resolves the installed family name to.
 */
export function previewFontFace(faceId: string): Promise<ValidatedLocalFont> {
	return invoke<ValidatedLocalFont>('preview_font_face', { faceId });
}

export function listGoogleFonts(request: GoogleFontPageRequest): Promise<GoogleFontPage> {
	return invoke<GoogleFontPage>('list_google_fonts', { request });
}

export function getGoogleFontDetails(familyId: string): Promise<GoogleFontFamilyDetails> {
	return invoke<GoogleFontFamilyDetails>('get_google_font_details', { familyId });
}

export function prepareGoogleFontPreview(artifactId: string): Promise<GoogleFontPreview> {
	return invoke<GoogleFontPreview>('prepare_google_font_preview', { artifactId });
}

/**
 * Reads the metrics, names, axes and character coverage of a Google Fonts file that is not
 * installed. Rust fetches and verifies the file, or uses the copy the preview already holds; the
 * answer has the shape an installed face gives, with the artifact ID where the face ID would be.
 */
export function inspectGoogleFontFace(artifactId: string): Promise<FontFaceInspection> {
	return invoke<FontFaceInspection>('inspect_google_font_face', { artifactId });
}

export function inspectGoogleFontGlyphOutline(
	request: GoogleFontGlyphOutlineRequest
): Promise<FontGlyphOutline> {
	return invoke<FontGlyphOutline>('inspect_google_font_glyph_outline', { request });
}

/**
 * Streams the parser snapshot of a Google Fonts file that is not installed, in the same ordered
 * chunks as an installed face's. It is cancelled with `cancelFontFaceParserExport`.
 */
export function exportGoogleFontParserJson(
	request: GoogleFontParserJsonRequest,
	onEvent: (event: FontParserJsonEvent) => void
): Promise<void> {
	const channel = new Channel<FontParserJsonEvent>();
	channel.onmessage = onEvent;
	return invoke<void>('export_google_font_parser_json', { request, onEvent: channel });
}

/** Whether this session may install, update, or remove managed fonts, and why not when it may not. */
export function managedStorageStatus(): Promise<ManagedStorageStatus> {
	return invoke<ManagedStorageStatus>('managed_storage_status');
}

export function installGoogleFont(
	familyId: string,
	artifactIds: string[]
): Promise<GoogleFontInstallResult> {
	return invoke<GoogleFontInstallResult>('install_google_font', {
		request: { familyId, artifactIds }
	});
}

/**
 * Removes fonts FontNest installed. Every font is proven against the computer first, so the
 * result can report which ones were left alone and why.
 */
export function uninstallGoogleFont(
	familyId: string,
	artifactIds: string[]
): Promise<GoogleFontUninstallResult> {
	return invoke<GoogleFontUninstallResult>('uninstall_google_font', {
		request: { familyId, artifactIds }
	});
}

export function fetchRemoteChangelog(): Promise<string> {
	return invoke<string>('fetch_remote_changelog');
}

export function checkForAppUpdate(): Promise<AppUpdateCheck> {
	return invoke<AppUpdateCheck>('check_for_app_update');
}

export function installAppUpdate(
	expectedVersion: string,
	onEvent: (event: AppUpdateEvent) => void
): Promise<void> {
	const channel = new Channel<AppUpdateEvent>();
	channel.onmessage = onEvent;
	return invoke<void>('install_app_update', { expectedVersion, onEvent: channel });
}

/** Opens the release page in the browser, for a copy installed from a package there. */
export function openReleasePage(): Promise<void> {
	return invoke<void>('open_release_page');
}

/**
 * Reads the settings FontNest owns. Unreadable settings come back as the defaults with a reason,
 * because an interface that will not start over a stored preference is worse than one that starts
 * fresh and says so. It rejects only for a window that is not FontNest's own, and the preferences
 * store treats that the same way.
 */
export function loadPreferences(): Promise<LoadedPreferences> {
	return invoke<LoadedPreferences>('load_preferences');
}

export function savePreferences(preferences: Preferences): Promise<void> {
	return invoke<void>('save_preferences', { preferences });
}

/**
 * Reviews font files without changing anything. Every verdict comes from the bytes: the paths are
 * what the person chose in a dialog, and they are a question rather than an instruction.
 */
export function preflightFontImport(paths: string[]): Promise<ImportPlan> {
	return invoke<ImportPlan>('preflight_font_import', { paths });
}

/**
 * Imports font files, deciding everything again from the files themselves. Each file stands on its
 * own, so the result says what happened to every one of them rather than only whether it all did.
 */
export function importFontFiles(paths: string[]): Promise<ImportOutcome[]> {
	return invoke<ImportOutcome[]>('import_font_files', { paths });
}

/**
 * Everything FontNest is looking after: what it has installed, and what a removal set aside. A
 * row here is a claim the ledger makes, not a proof; removing one still proves ownership from the
 * file itself first.
 */
export function managedFontInventory(): Promise<ManagedFontInventory> {
	return invoke<ManagedFontInventory>('managed_font_inventory');
}

export function removeManagedFont(id: string): Promise<FontRemovalReport> {
	return invoke<FontRemovalReport>('remove_managed_font', { id });
}

/** Puts one set-aside copy of a font back. The copy is named as well as the font. */
export function restoreManagedFont(id: string, copyId: string): Promise<FontRestoreReport> {
	return invoke<FontRestoreReport>('restore_managed_font', { id, copyId });
}

/**
 * Deletes one set-aside copy of a font for good, and reports the bytes that frees. It deletes the
 * copy named or nothing: a copy set aside after the person was asked is never deleted in its place.
 */
export function discardManagedFont(id: string, copyId: string): Promise<FontDiscardReport> {
	return invoke<FontDiscardReport>('discard_managed_font', { id, copyId });
}

/**
 * Works out what rebuilding a damaged font ledger would record, without rebuilding anything. Rust
 * refuses unless the session is read-only because the ledger is damaged.
 */
export function ledgerRebuildPlan(): Promise<LedgerRebuildPlan> {
	return invoke<LedgerRebuildPlan>('ledger_rebuild_plan');
}

/**
 * Rebuilds the damaged font ledger as the reviewed plan describes. The plan is named, so a
 * rebuild that would no longer record what was reviewed is refused instead of carried out.
 */
export function rebuildLedger(planId: string): Promise<LedgerRebuildReport> {
	return invoke<LedgerRebuildReport>('rebuild_ledger', { planId });
}

// Customization. Rust reads and checks every theme, layout, key binding, template and mod; the
// web view only applies what comes back.

export function customizationSnapshot(): Promise<CustomizationSnapshot> {
	return invoke<CustomizationSnapshot>('customization_snapshot');
}

export function setActiveTheme(id: string): Promise<CustomizeOutcome> {
	return invoke<CustomizeOutcome>('set_active_theme', { id });
}

export function setActiveLayout(id: string): Promise<CustomizeOutcome> {
	return invoke<CustomizeOutcome>('set_active_layout', { id });
}

export function duplicateTheme(id: string): Promise<CustomizeOutcome> {
	return invoke<CustomizeOutcome>('duplicate_theme', { id });
}

export function duplicateLayout(id: string): Promise<CustomizeOutcome> {
	return invoke<CustomizeOutcome>('duplicate_layout', { id });
}

export function resetCustomization(): Promise<CustomizeOutcome> {
	return invoke<CustomizeOutcome>('reset_customization');
}

export function reloadCustomization(): Promise<CustomizeOutcome> {
	return invoke<CustomizeOutcome>('reload_customization');
}

/** Enabling approves exactly the capabilities the mod's manifest asks for now. */
export function setModEnabled(name: string, enabled: boolean): Promise<CustomizeOutcome> {
	return invoke<CustomizeOutcome>('set_mod_enabled', { name, enabled });
}

export function openCustomizationFolder(): Promise<void> {
	return invoke<void>('open_customization_folder');
}

export function renderMod(name: string, context: ModContext): Promise<ModRender> {
	return invoke<ModRender>('render_mod', { name, context });
}

export function dispatchModEvent(
	name: string,
	event: ModEvent,
	context: ModContext
): Promise<ModRender> {
	return invoke<ModRender>('dispatch_mod_event', { name, event, context });
}
