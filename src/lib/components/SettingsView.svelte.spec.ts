import { fireEvent, render, screen, within } from '@testing-library/svelte';
import type { ComponentProps } from 'svelte';
import { SvelteMap } from 'svelte/reactivity';
import { describe, expect, it, vi } from 'vitest';

import type { ManagedFontSummary } from '$lib/bindings/ManagedFontSummary';
import type { QuarantinedFontSummary } from '$lib/bindings/QuarantinedFontSummary';
import { Customization } from '$lib/customize/store.svelte';
import type { ManagedAction } from '$lib/fonts/managed-operations.svelte';

import SettingsView from './SettingsView.svelte';

/**
 * The list of fonts FontNest looks after. Several of them can be busy at once, so what matters is
 * that each row answers for itself: its own buttons, its own progress and its own problem.
 */

function installed(displayName: string): ManagedFontSummary {
	return {
		id: `google-fonts:${displayName}`,
		provider: 'google-fonts',
		familyName: 'Inter',
		displayName,
		imported: false
	};
}

function setAside(displayName: string): QuarantinedFontSummary {
	return {
		...installed(displayName),
		copyId: `copy:${displayName}`,
		removedAt: 1_790_000_000,
		sizeBytes: 42_000
	};
}

function mount(overrides: Partial<ComponentProps<typeof SettingsView>> = {}) {
	const spies = { onRemove: vi.fn(), onRestore: vi.fn(), onDiscard: vi.fn() };
	render(SettingsView, {
		theme: 'system',
		density: 'comfortable',
		focusOutlines: false,
		quickInstall: false,
		previewText: '',
		onTheme: vi.fn(),
		onDensity: vi.fn(),
		onFocusOutlines: vi.fn(),
		onQuickInstall: vi.fn(),
		onPreviewText: vi.fn(),
		onViewReleaseNotes: vi.fn(),
		inventory: {
			installed: [installed('Inter Bold'), installed('Inter Thin')],
			quarantined: [setAside('Inter Black'), setAside('Inter Light')]
		},
		pending: new SvelteMap<string, ManagedAction>(),
		problems: new SvelteMap<string, string>(),
		customization: new Customization(),
		bindings: [],
		onToast: vi.fn(),
		...spies,
		...overrides
	});
	return spies;
}

/** The row for one font, found by the name on it. */
function row(name: string) {
	const item = screen.getByText(name).closest<HTMLElement>('.managed-font');
	if (!item) throw new Error(`no row for ${name}`);
	return within(item);
}

describe('several fonts busy at once', () => {
	it('says what is happening on the busy rows and leaves the others usable', async () => {
		const spies = mount({
			pending: new SvelteMap<string, ManagedAction>([
				['google-fonts:Inter Bold', 'remove'],
				['google-fonts:Inter Black', 'discard']
			])
		});

		const removing = row('Inter Bold').getByRole('button', { name: 'Removing…' });
		const deleting = row('Inter Black').getByRole('button', { name: 'Deleting…' });
		expect(removing).toHaveProperty('disabled', true);
		expect(deleting).toHaveProperty('disabled', true);
		// The font is being deleted, so the other thing that could be done with it is off too.
		expect(row('Inter Black').getByRole('button', { name: 'Put back' })).toHaveProperty(
			'disabled',
			true
		);

		await fireEvent.click(row('Inter Thin').getByRole('button', { name: 'Remove' }));
		await fireEvent.click(row('Inter Light').getByRole('button', { name: 'Put back' }));

		expect(spies.onRemove).toHaveBeenCalledWith(installed('Inter Thin'));
		expect(spies.onRestore).toHaveBeenCalledWith(setAside('Inter Light'));
	});

	it('says a font is being put back on that row', () => {
		mount({
			pending: new SvelteMap<string, ManagedAction>([['google-fonts:Inter Light', 'restore']])
		});

		expect(row('Inter Light').getByRole('button', { name: 'Putting back…' })).toHaveProperty(
			'disabled',
			true
		);
		expect(row('Inter Light').getByRole('button', { name: 'Delete' })).toHaveProperty(
			'disabled',
			true
		);
	});
});

describe('a font something could not be done to', () => {
	it('shows the reason on its own row and nowhere else', () => {
		mount({
			problems: new SvelteMap([
				['google-fonts:Inter Thin', 'Windows protects that font.'],
				['google-fonts:Inter Light', 'That set-aside copy is no longer there.']
			])
		});

		expect(row('Inter Thin').getByText('Windows protects that font.')).toBeTruthy();
		expect(
			row('Inter Light').getByText('That set-aside copy is no longer there.')
		).toBeTruthy();
		expect(row('Inter Bold').queryByText('Windows protects that font.')).toBeNull();
	});
});

describe('deleting for good', () => {
	it('asks first, and hands over the exact copy that was on screen', async () => {
		const spies = mount();

		await fireEvent.click(row('Inter Black').getByRole('button', { name: 'Delete' }));
		expect(spies.onDiscard).not.toHaveBeenCalled();
		await fireEvent.click(
			row('Inter Black').getByRole('button', { name: 'Delete permanently' })
		);

		expect(spies.onDiscard).toHaveBeenCalledWith(setAside('Inter Black'));
	});

	// The row stays up while the font is put back. A confirmation left open on it would be asking
	// about a font that is on its way back into service.
	it('stops asking when the font is put back instead', async () => {
		mount();

		await fireEvent.click(row('Inter Black').getByRole('button', { name: 'Delete' }));
		await fireEvent.click(row('Inter Black').getByRole('button', { name: 'Put back' }));

		expect(screen.queryByRole('button', { name: 'Delete permanently' })).toBeNull();
	});
});

describe('Quick install', () => {
	it('is off unless turned on, and says so', () => {
		mount();
		const control = within(screen.getByRole('group', { name: 'Quick install' }));

		expect(control.getByRole('button', { name: 'Off' }).getAttribute('aria-pressed')).toBe(
			'true'
		);
		expect(screen.getByText(/after you review and confirm them/)).toBeTruthy();
	});

	it('asks the route to change it', async () => {
		const onQuickInstall = vi.fn();
		mount({ onQuickInstall });

		await fireEvent.click(
			within(screen.getByRole('group', { name: 'Quick install' })).getByRole('button', {
				name: 'On'
			})
		);

		expect(onQuickInstall).toHaveBeenCalledWith(true);
	});

	// The safety copy is a promise about what happens next, so it cannot keep describing a review
	// that Quick install has taken away.
	it('stops promising a review once there is none', () => {
		mount({ quickInstall: true });

		expect(screen.queryByText(/after you review and confirm them/)).toBeNull();
		expect(screen.getByText(/skips the review, never the checks/)).toBeTruthy();
	});
});
