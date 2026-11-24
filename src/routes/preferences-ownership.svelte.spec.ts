import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { PreferencesRecovery } from '$lib/bindings/PreferencesRecovery';

import Page from './+page.svelte';

/**
 * Settings a newer FontNest saved belong to that version. The desktop side refuses to write over
 * them, and the interface has to say so once and then stop asking, or the person gets a second
 * complaint for every setting they touch.
 */

const stored = vi.hoisted(() => ({
	recovery: null as PreferencesRecovery | null,
	save: vi.fn()
}));

vi.mock('$lib/preferences/store', async (importOriginal) => {
	const actual = await importOriginal<typeof import('$lib/preferences/store')>();
	return {
		...actual,
		load: async () => ({
			preferences: { ...actual.DEFAULT_PREFERENCES },
			recovery: stored.recovery,
			migrated: false
		}),
		save: stored.save
	};
});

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
