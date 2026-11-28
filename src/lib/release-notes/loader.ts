import { writable } from 'svelte/store';

import bundledChangelog from '../../../CHANGELOG.md?raw';
import { fetchRemoteChangelog } from '$lib/tauri/commands';

import { compareVersions, parseChangelog, type Changelog } from './changelog';

/** Raw CHANGELOG.md on the default branch — the live feed for versions newer than installed. */
const REMOTE_CHANGELOG_URL =
	'https://raw.githubusercontent.com/AlirezaKJ/Font-Nest/main/CHANGELOG.md';

/**
 * Where earlier builds kept the version whose notes were last shown. That is FontNest's own setting
 * now (`lastSeenRelease` in the preferences), and this key is only read to carry an existing value
 * across once.
 */
const LEGACY_LAST_SEEN_KEY = 'fontnest.releaseNotes.lastSeenVersion.v1';

export type ReleaseNotesSource = 'remote' | 'bundled';
export type ReleaseNotesStatus = 'idle' | 'loading' | 'ready' | 'error';

export type ReleaseNotesState = {
	status: ReleaseNotesStatus;
	changelog: Changelog | null;
	currentVersion: string | null;
	source: ReleaseNotesSource;
	error: string;
};

const currentVersion = typeof __APP_VERSION__ === 'string' ? __APP_VERSION__ : null;

const initialState: ReleaseNotesState = {
	status: 'idle',
	changelog: null,
	currentVersion,
	source: 'bundled',
	error: ''
};

export const releaseNotes = writable<ReleaseNotesState>(initialState);

function isTauri(): boolean {
	return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

async function fetchRemote(): Promise<string | null> {
	try {
		if (isTauri()) {
			// The webview cannot reach GitHub directly under the app CSP, so the Rust side fetches.
			return await fetchRemoteChangelog();
		}
		if (typeof fetch === 'undefined') return null;
		const response = await fetch(REMOTE_CHANGELOG_URL, {
			headers: { Accept: 'text/plain' },
			cache: 'no-cache'
		});
		return response.ok ? await response.text() : null;
	} catch {
		return null;
	}
}

/**
 * Loads release notes, preferring the freshest copy from GitHub and always falling back to the
 * copy bundled at build time so the view works offline and on first launch.
 */
export async function loadReleaseNotes(force = false): Promise<void> {
	let alreadyReady = false;
	releaseNotes.update((state) => {
		alreadyReady = state.status === 'ready';
		return state.status === 'loading' ? state : { ...state, status: 'loading', error: '' };
	});
	if (alreadyReady && !force) {
		releaseNotes.update((state) => ({ ...state, status: 'ready' }));
		return;
	}

	const bundled = parseChangelog(bundledChangelog);

	const remoteText = await fetchRemote();
	const remote = remoteText ? parseChangelog(remoteText) : null;
	const useRemote = Boolean(remote && remote.entries.length >= bundled.entries.length);

	const changelog = useRemote && remote ? remote : bundled;
	if (changelog.entries.length === 0) {
		releaseNotes.set({
			...initialState,
			status: 'error',
			error: 'FontNest could not read its release notes.'
		});
		return;
	}

	releaseNotes.set({
		status: 'ready',
		changelog,
		currentVersion,
		source: useRemote ? 'remote' : 'bundled',
		error: ''
	});
}

/** The last-seen version an earlier build left in web view storage, if any. */
export function legacyLastSeenVersion(): string | null {
	try {
		return localStorage.getItem(LEGACY_LAST_SEEN_KEY);
	} catch {
		return null;
	}
}

/** Drops the web view's copy once FontNest's own settings hold the value. */
export function forgetLegacyLastSeenVersion(): void {
	try {
		localStorage.removeItem(LEGACY_LAST_SEEN_KEY);
	} catch {
		// Nothing to do: the copy that matters is in FontNest's settings.
	}
}

/**
 * Whether the running version is newer than the last one whose notes were shown. Nothing seen yet
 * is a first launch, not an update, so it is not announced.
 */
export function isNewerThanSeen(seen: string | null): boolean {
	if (!currentVersion || seen === null) return false;
	return compareVersions(currentVersion, seen) > 0;
}

export { currentVersion };
