/**
 * What Discover's list and the preview of a Discover family both need to know about installing:
 * whether this session may, why not when it may not, and what to say afterwards.
 */

import type { GoogleFontInstallResult } from '$lib/bindings/GoogleFontInstallResult';
import type { ManagedStorageRecovery } from '$lib/bindings/ManagedStorageRecovery';
import type { ManagedStorageStatus } from '$lib/bindings/ManagedStorageStatus';

// Why FontNest is running as a read-only catalogue this session. The backend refuses managed
// operations in every one of these cases, so the interface explains it up front instead of
// letting the refusal arrive as a failed install.
const MANAGED_STORAGE_NOTICES: Record<ManagedStorageRecovery, string> = {
	ledgerUnavailable:
		'FontNest could not open its font ledger, so installing is off until it recovers',
	schemaTooNew: 'This font ledger comes from a newer FontNest. Update FontNest to install',
	locked: 'Another FontNest is already managing fonts on this computer',
	ledgerDamaged:
		'The font ledger is damaged, so installing is off. You can rebuild it in Settings',
	managedFolderUnusable:
		'FontNest cannot use the folder fonts are installed into or set aside in, so installing is off'
};

/** A status FontNest could not read is itself a reason not to offer installation. */
export const UNREADABLE_STORAGE_STATUS: ManagedStorageStatus = {
	writable: false,
	reason: 'ledgerUnavailable',
	recoveredOperations: 0,
	quarantinedOperations: 0
};

/** Why installing is off this session, or an empty string when it is not. */
export function installBlockedNotice(status: ManagedStorageStatus | null): string {
	return status && !status.writable && status.reason
		? MANAGED_STORAGE_NOTICES[status.reason]
		: '';
}

/** What to say once an install has answered. */
export function installOutcomeMessage(result: GoogleFontInstallResult): string {
	return result.installedArtifactIds.length
		? `${result.familyName} was installed for your Windows account.`
		: `${result.familyName} is already managed by FontNest.`;
}

/** Said when the font is installed but could not be drawn under its own name in this window. */
export function livePreviewFailedMessage(familyName: string): string {
	return `${familyName} was installed, but its live preview could not be activated in this session.`;
}

/**
 * Whether Install has to stop and show the review first. Quick install skips it, except when a
 * family by that name is already on this computer from somewhere else: a second copy beside it
 * is worth a moment's thought.
 */
export function asksBeforeInstalling(
	quickInstall: boolean,
	familyName: string,
	localFamilyNames: ReadonlySet<string>
): boolean {
	return !quickInstall || localFamilyNames.has(familyName.toLocaleLowerCase());
}

/** A download size as the install review and the file lists state it. */
export function formatDownloadSize(bytes: number): string {
	if (bytes < 1024 * 1024) return `${Math.max(1, Math.round(bytes / 1024))} KB`;
	return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}
