import { get, writable } from 'svelte/store';

import type { AppUpdateEvent } from '$lib/bindings/AppUpdateEvent';
import type { AppUpdateInfo } from '$lib/bindings/AppUpdateInfo';
import type { AppUpdateMethod } from '$lib/bindings/AppUpdateMethod';
import { checkForAppUpdate, installAppUpdate, openReleasePage } from '$lib/tauri/commands';

/** The page Rust opens for a package install, shown as text too in case no browser opens. */
export const RELEASE_PAGE_ADDRESS = 'github.com/AlirezaKJ/Font-Nest/releases/latest';

export type AppUpdaterStatus =
	| 'idle'
	| 'checking'
	| 'current'
	| 'available'
	| 'downloading'
	| 'waiting'
	| 'installing'
	| 'error'
	| 'unsupported'
	/** Installed some other way than from the release page; whatever installed it updates it. */
	| 'elsewhere';

export type AppUpdaterState = {
	status: AppUpdaterStatus;
	/** How this copy takes a new version, once Rust has said. */
	method: AppUpdateMethod | null;
	update: AppUpdateInfo | null;
	error: string;
	downloaded: number;
	total: number | null;
};

const initialState: AppUpdaterState = {
	status: 'idle',
	method: null,
	update: null,
	error: '',
	downloaded: 0,
	total: null
};

export const appUpdater = writable<AppUpdaterState>(initialState);

export function resetAppUpdater() {
	appUpdater.set(initialState);
}

export async function checkForUpdates(): Promise<AppUpdateInfo | null> {
	const current = get(appUpdater);
	if (updateInProgress(current.status)) return current.update;

	if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) {
		appUpdater.set({ ...initialState, status: 'unsupported' });
		return null;
	}

	appUpdater.update((state) => ({ ...state, status: 'checking', error: '' }));
	try {
		const { method, update } = await checkForAppUpdate();
		appUpdater.set({
			...initialState,
			status: method === 'elsewhere' ? 'elsewhere' : update ? 'available' : 'current',
			method,
			update
		});
		return update;
	} catch (error) {
		appUpdater.update((state) => ({
			...state,
			status: 'error',
			error: commandErrorMessage(error)
		}));
		return null;
	}
}

export async function installAvailableUpdate(): Promise<void> {
	const { update } = get(appUpdater);
	if (!update) return;

	appUpdater.update((state) => ({
		...state,
		status: 'downloading',
		error: '',
		downloaded: 0,
		total: null
	}));

	try {
		await installAppUpdate(update.version, handleProgressEvent);
		appUpdater.update((state) => ({ ...state, status: 'installing' }));
	} catch (error) {
		appUpdater.update((state) => ({
			...state,
			status: 'error',
			error: commandErrorMessage(error)
		}));
	}
}

/**
 * Opens the release page for a copy installed from a package there. Rust holds the address and
 * opens it only for such a copy. If no browser opens, the page stays shown as text.
 */
export async function openReleasePageForUpdate(): Promise<void> {
	try {
		await openReleasePage();
	} catch (error) {
		appUpdater.update((state) => ({
			...state,
			status: 'error',
			error: commandErrorMessage(error)
		}));
	}
}

/** Whether FontNest installs a new version itself, rather than the person or another program. */
export function installsInApp(method: AppUpdateMethod | null): boolean {
	return method === 'windowsInstaller' || method === 'appImage';
}

/** The package a copy installed from the release page came from, which the person downloads again. */
export function releasePackage(method: AppUpdateMethod | null): '.deb' | '.rpm' | null {
	if (method === 'debPackage') return '.deb';
	if (method === 'rpmPackage') return '.rpm';
	return null;
}

/** What happens to the running app once the update installs, for the method that installs it. */
function whenInstalled(method: AppUpdateMethod | null): string {
	return method === 'appImage' ? 'FontNest will restart' : 'FontNest will close';
}

/** Where updates come from, said once under the section's heading. */
export function updateSourceText(method: AppUpdateMethod | null): string {
	if (method === 'elsewhere') {
		return 'This copy of FontNest was not installed from the FontNest release page, so it does not check for updates. Whatever installed it, such as your package manager, brings new versions.';
	}
	if (releasePackage(method)) {
		return 'FontNest checks the official FontNest GitHub release feed for new versions. You install the new package yourself, because installing a package needs an administrator.';
	}
	return 'Updates come from the official FontNest GitHub release feed and are verified before installation.';
}

/** The one line that says where the update stands. */
export function updateStatusText(state: AppUpdaterState): string {
	const { status, update, method } = state;
	if (status === 'checking') return 'Checking GitHub Releases…';
	if (status === 'current') return 'FontNest is up to date.';
	if (status === 'available' && update) return `FontNest ${update.version} is available.`;
	if (status === 'downloading') {
		const percent = progressPercent(state.downloaded, state.total);
		return percent === null
			? 'Downloading the verified update…'
			: `Downloading the verified update… ${percent}%`;
	}
	if (status === 'waiting') {
		return `Waiting for a font change to finish. ${whenInstalled(method)} after that.`;
	}
	if (status === 'installing') return `Installing the update. ${whenInstalled(method)} shortly.`;
	if (status === 'unsupported') return 'Update checks are available in the desktop app.';
	if (status === 'elsewhere') return 'Updates come from wherever you installed FontNest.';
	if (status === 'error') return state.error;
	return 'Updates are checked automatically after FontNest starts.';
}

/** What taking the offered version involves, said under the button that starts it. */
export function updateActionNote(method: AppUpdateMethod | null, version: string): string {
	const pkg = releasePackage(method);
	if (pkg) {
		return `Download the ${pkg} for FontNest ${version} from the release page and install it the way you installed this one.`;
	}
	if (method === 'appImage') return 'FontNest will restart once the new version is in place.';
	if (method === 'windowsInstaller')
		return 'FontNest will close while Windows installs the update.';
	return '';
}

/** The notice a check that found a newer version shows outside Settings. */
export function updateAvailableNotice(version: string, method: AppUpdateMethod | null): string {
	const next = releasePackage(method) ? 'download it' : 'install it';
	return `FontNest ${version} is available. Open Settings to ${next}.`;
}

/** Whether an update has been started and has not ended: it must not be started or checked again. */
export function updateInProgress(status: AppUpdaterStatus): boolean {
	return status === 'downloading' || status === 'waiting' || status === 'installing';
}

export function progressPercent(downloaded: number, total: number | null): number | null {
	if (!total || total <= 0) return null;
	return Math.min(100, Math.max(0, Math.round((downloaded / total) * 100)));
}

function handleProgressEvent(event: AppUpdateEvent) {
	if (event.event === 'downloadStarted') {
		appUpdater.update((state) => ({
			...state,
			status: 'downloading',
			downloaded: 0,
			total: event.data.total
		}));
	} else if (event.event === 'downloadProgress') {
		appUpdater.update((state) => ({
			...state,
			status: 'downloading',
			downloaded: event.data.downloaded,
			total: event.data.total
		}));
	} else if (event.event === 'waitingForFonts') {
		appUpdater.update((state) => ({ ...state, status: 'waiting' }));
	} else {
		appUpdater.update((state) => ({ ...state, status: 'installing' }));
	}
}

function commandErrorMessage(error: unknown): string {
	if (typeof error === 'object' && error && 'message' in error) {
		return String(error.message);
	}
	return 'FontNest could not complete the update. Check your connection and try again.';
}
