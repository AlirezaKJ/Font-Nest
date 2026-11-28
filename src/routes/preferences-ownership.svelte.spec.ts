import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { PreferencesRecovery } from '$lib/bindings/PreferencesRecovery';
import { currentVersion } from '$lib/release-notes/loader';

import Page from './+page.svelte';

/**
 * Settings a newer FontNest saved belong to that version. The desktop side refuses to write over
 * them, and the interface has to say so once and then stop asking, or the person gets a second
 * complaint for every setting they touch.
 */

const stored = vi.hoisted(() => ({
	recovery: null as PreferencesRecovery | null,
	lastSeenRelease: null as string | null,
	save: vi.fn()
}));

vi.mock('$lib/preferences/store', async (importOriginal) => {
	const actual = await importOriginal<typeof import('$lib/preferences/store')>();
	return {
		...actual,
		load: async () => ({
			preferences: { ...actual.DEFAULT_PREFERENCES, lastSeenRelease: stored.lastSeenRelease },
			recovery: stored.recovery,
			migrated: false
		}),
		save: stored.save
	};
});

// What's new would fetch the changelog from GitHub; these tests are about when it is offered.
vi.mock('$lib/release-notes/loader', async (importOriginal) => {
	const actual = await importOriginal<typeof import('$lib/release-notes/loader')>();
	return { ...actual, loadReleaseNotes: async () => {} };
});

const LEGACY_LAST_SEEN_KEY = 'fontnest.releaseNotes.lastSeenVersion.v1';

async function app() {
	const view = render(Page);
	await screen.findByRole('heading', { name: 'Your fonts' });
	return view;
}

async function collapseTheSidebar() {
	const [button] = await screen.findAllByRole('button', { name: 'Collapse sidebar' });
	await fireEvent.click(button);
}

beforeEach(() => {
	stored.recovery = null;
	stored.lastSeenRelease = null;
	localStorage.removeItem(LEGACY_LAST_SEEN_KEY);
	stored.save.mockReset();
	stored.save.mockResolvedValue(undefined);
});

describe('settings saved by a newer FontNest', () => {
	it('says whose settings they are and that changes last until quitting', async () => {
		stored.recovery = 'newerVersion';
		await app();

		expect(await screen.findByText(/saved by a newer version of FontNest/)).toBeDefined();
		expect(screen.getByText(/last until you quit/)).toBeDefined();
		expect(screen.queryByText(/started fresh/)).toBeNull();
	});

	it('never asks to save over them', async () => {
		stored.recovery = 'newerVersion';
		await app();

		await collapseTheSidebar();
		// Longer than the debounce that writes the session.
		await new Promise((resolve) => setTimeout(resolve, 600));

		expect(stored.save).not.toHaveBeenCalled();
	});

	// The control for the test above: the same click does save when the settings are this
	// version's own, so the silence there is the guard and not a click that did nothing.
	it('still saves ordinary settings when one changes', async () => {
		await app();

		await collapseTheSidebar();

		await waitFor(() => expect(stored.save).toHaveBeenCalled());
	});
});

/**
 * Which release's notes were last shown is one of FontNest's own settings now. It used to sit in
 * web view storage, where clearing that storage made every launch look like the first.
 */
describe('the release notes prompt', () => {
	function savedLastSeenRelease() {
		return stored.save.mock.lastCall?.[0]?.lastSeenRelease;
	}

	it('announces an update, and opening What’s new records it as seen', async () => {
		stored.lastSeenRelease = '0.0.1';
		await app();

		expect(await screen.findByText(/FontNest was updated/)).toBeDefined();
		const [patchNotes] = screen.getAllByRole('button', {
			name: 'Patch notes (new release available)'
		});
		await fireEvent.click(patchNotes);

		await waitFor(() => expect(savedLastSeenRelease()).toBe(currentVersion));
	});

	it('announces nothing on a first launch, and records the version it started on', async () => {
		await app();

		await waitFor(() => expect(savedLastSeenRelease()).toBe(currentVersion));
		expect(screen.queryByText(/FontNest was updated/)).toBeNull();
	});

	it('carries over the version an earlier build kept in web view storage', async () => {
		localStorage.setItem(LEGACY_LAST_SEEN_KEY, '0.0.1');
		await app();

		expect(await screen.findByText(/FontNest was updated/)).toBeDefined();
		// Kept until FontNest's own settings hold a value, so a quit before the first save loses
		// nothing.
		expect(localStorage.getItem(LEGACY_LAST_SEEN_KEY)).toBe('0.0.1');
	});

	it('drops the web view’s copy once the settings hold the version', async () => {
		localStorage.setItem(LEGACY_LAST_SEEN_KEY, '0.0.1');
		stored.lastSeenRelease = currentVersion;
		await app();

		expect(localStorage.getItem(LEGACY_LAST_SEEN_KEY)).toBeNull();
		expect(screen.queryByText(/FontNest was updated/)).toBeNull();
	});
});
