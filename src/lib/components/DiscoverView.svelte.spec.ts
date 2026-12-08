import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import type { ComponentProps } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { GoogleFontFamilyDetails } from '$lib/bindings/GoogleFontFamilyDetails';
import type { GoogleFontFamilySummary } from '$lib/bindings/GoogleFontFamilySummary';
import type { GoogleFontInstallResult } from '$lib/bindings/GoogleFontInstallResult';

import DiscoverView from './DiscoverView.svelte';

/**
 * Install on a Discover row. With Quick install on it installs the whole family there and then;
 * otherwise, and whenever a family by that name is already on the computer, it opens the review.
 */

const ipc = vi.hoisted(() => ({
	installGoogleFont: vi.fn(),
	getGoogleFontDetails: vi.fn(),
	listGoogleFonts: vi.fn()
}));

vi.mock('$lib/tauri/commands', () => ({
	installGoogleFont: ipc.installGoogleFont,
	getGoogleFontDetails: ipc.getGoogleFontDetails,
	listGoogleFonts: ipc.listGoogleFonts,
	managedStorageStatus: async () => ({
		writable: true,
		reason: null,
		platform: 'windows',
		recoveredOperations: 0,
		quarantinedOperations: 0
	}),
	// Previews load as rows scroll into view, which never happens in jsdom.
	prepareGoogleFontPreview: () => new Promise(() => {}),
	uninstallGoogleFont: vi.fn()
}));

// Drawing an installed font in the window needs FontFace, which jsdom does not have.
vi.mock('$lib/fonts/session-fonts', () => ({
	activateInstalledGoogleFont: vi.fn(async () => {}),
	deactivateGoogleFontArtifacts: vi.fn()
}));

function family(name: string): GoogleFontFamilySummary {
	const id = `gf:${name.toLowerCase().replaceAll(' ', '-')}`;
	return {
		id,
		family: name,
		category: 'sans-serif',
		subsets: ['latin'],
		license: 'OFL-1.1',
		artifactCount: 2,
		previewArtifactId: `${id}:regular`,
		variable: true,
		lastModified: '2026-06-18',
		installed: false
	};
}

function details(summary: GoogleFontFamilySummary): GoogleFontFamilyDetails {
	return {
		id: summary.id,
		family: summary.family,
		category: summary.category,
		subsets: summary.subsets,
		license: summary.license,
		lastModified: summary.lastModified,
		version: 'Version 4.0',
		previewArtifactId: summary.previewArtifactId,
		artifacts: ['regular', 'italic'].map((style) => ({
			id: `${summary.id}:${style}`,
			fileName: `${summary.family}-${style}.ttf`,
			style,
			format: 'TrueType',
			sizeBytes: 300_000,
			installed: false
		}))
	};
}

function installed(summary: GoogleFontFamilySummary): GoogleFontInstallResult {
	return {
		familyId: summary.id,
		familyName: summary.family,
		installedArtifactIds: [`${summary.id}:regular`, `${summary.id}:italic`],
		alreadyInstalledArtifactIds: []
	};
}

const INTER = family('Inter');
const LORA = family('Lora');

function mount(overrides: Partial<ComponentProps<typeof DiscoverView>> = {}) {
	const props = {
		search: '',
		onSearch: vi.fn(),
		installedFamilyNames: [],
		savedFamilyIds: [],
		previewText: '',
		onPreviewText: vi.fn(),
		quickInstall: true,
		onInstalled: vi.fn(),
		onOpenPreview: vi.fn(),
		onClosePreview: vi.fn(),
		onToggleSaved: vi.fn(),
		onToast: vi.fn(),
		controlsCollapsed: false,
		onToggleControls: vi.fn(),
		...overrides
	};
	render(DiscoverView, props);
	return props;
}

beforeEach(() => {
	// Discover only offers installing in the desktop app.
	// Rows load their previews as they scroll into view; jsdom has no observer for that. Both are
	// set on the window directly, since unstubbing every global would also take the setup file's.
	Object.assign(window, {
		__TAURI_INTERNALS__: {},
		IntersectionObserver: class {
			observe() {}
			disconnect() {}
		}
	});
	HTMLDialogElement.prototype.showModal = vi.fn(function (this: HTMLDialogElement) {
		this.open = true;
	});
	HTMLDialogElement.prototype.close = vi.fn(function (this: HTMLDialogElement) {
		this.open = false;
	});
	ipc.listGoogleFonts.mockResolvedValue({
		families: [INTER, LORA],
		total: 2,
		offset: 0,
		limit: 40,
		snapshot: 'fixture'
	});
	ipc.getGoogleFontDetails.mockImplementation(async (id: string) =>
		details(id === INTER.id ? INTER : LORA)
	);
	ipc.installGoogleFont.mockReset();
});

afterEach(() => {
	const stubbed = window as { __TAURI_INTERNALS__?: unknown; IntersectionObserver?: unknown };
	delete stubbed.__TAURI_INTERNALS__;
	delete stubbed.IntersectionObserver;
});

describe('Install on a row, with Quick install on', () => {
	it('installs every file of the family without a review', async () => {
		ipc.installGoogleFont.mockResolvedValue(installed(INTER));
		const props = mount();

		await fireEvent.click(await screen.findByRole('button', { name: 'Install Inter' }));

		await screen.findByRole('button', { name: 'Inter installed' });
		expect(ipc.installGoogleFont).toHaveBeenCalledWith(INTER.id, [
			`${INTER.id}:regular`,
			`${INTER.id}:italic`
		]);
		expect(HTMLDialogElement.prototype.showModal).not.toHaveBeenCalled();
		expect(props.onToast).toHaveBeenCalledWith(
			'Inter was installed for your Windows account.',
			'success'
		);
	});

	// A full rescan takes seconds on a large library, so it follows the result instead of holding
	// the button, and a run of installs shares one.
	it('rescans the installed catalogue once for a burst of installs', async () => {
		const pending = new Map<string, (result: GoogleFontInstallResult) => void>();
		ipc.installGoogleFont.mockImplementation(
			(id: string) => new Promise((resolve) => pending.set(id, resolve))
		);
		const props = mount();

		await fireEvent.click(await screen.findByRole('button', { name: 'Install Inter' }));
		await fireEvent.click(screen.getByRole('button', { name: 'Install Lora' }));
		await waitFor(() => expect(pending.size).toBe(2));
		expect(screen.getByRole('button', { name: 'Installing Inter' })).toBeTruthy();

		pending.get(INTER.id)?.(installed(INTER));
		await screen.findByRole('button', { name: 'Inter installed' });
		expect(props.onInstalled).not.toHaveBeenCalled();

		pending.get(LORA.id)?.(installed(LORA));
		await screen.findByRole('button', { name: 'Lora installed' });
		expect(props.onInstalled).toHaveBeenCalledTimes(1);
	});

	it('does not start a second install of a family already installing', async () => {
		ipc.installGoogleFont.mockImplementation(() => new Promise(() => {}));
		mount();

		await fireEvent.click(await screen.findByRole('button', { name: 'Install Inter' }));
		const busy = await screen.findByRole('button', { name: 'Installing Inter' });
		// Still a button, so keyboard focus stays where it was while the family installs.
		expect(busy.getAttribute('aria-disabled')).toBe('true');
		await fireEvent.click(busy);

		expect(ipc.installGoogleFont).toHaveBeenCalledTimes(1);
	});

	it('hands the button back and says why when an install fails', async () => {
		ipc.installGoogleFont.mockRejectedValue({ message: 'The download was interrupted.' });
		const props = mount();

		await fireEvent.click(await screen.findByRole('button', { name: 'Install Inter' }));

		await screen.findByRole('button', { name: 'Install Inter' });
		expect(props.onToast).toHaveBeenCalledWith('The download was interrupted.', 'error');
		expect(props.onInstalled).not.toHaveBeenCalled();
	});

	// A second copy beside one installed some other way is worth a moment's thought, so Quick
	// install stops and shows the review, which says why.
	it('still asks when a family by that name is already on this computer', async () => {
		mount({ installedFamilyNames: ['inter'] });

		await fireEvent.click(await screen.findByRole('button', { name: 'Install Inter…' }));

		await screen.findByRole('heading', { name: 'Install Inter?' });
		expect(screen.getByText(/already on this computer from another source/)).toBeTruthy();
		expect(ipc.installGoogleFont).not.toHaveBeenCalled();
	});
});

describe('Open preview in a family’s details', () => {
	it('asks for the inspector by the family’s catalogue ID, and installs nothing', async () => {
		const props = mount();

		await fireEvent.click(await screen.findByRole('button', { name: /^Inter/ }));
		await fireEvent.click(await screen.findByRole('button', { name: 'Open preview' }));

		expect(props.onOpenPreview).toHaveBeenCalledWith(INTER.id, 'Inter');
		expect(ipc.installGoogleFont).not.toHaveBeenCalled();
	});
});

describe('Save on a row', () => {
	// Saving is one press from the list, so it must not move the person or open anything.
	it('asks to save the family, and neither opens nor installs it', async () => {
		const props = mount();

		await fireEvent.click(
			await screen.findByRole('button', { name: 'Save Inter to previews' })
		);

		expect(props.onToggleSaved).toHaveBeenCalledWith(INTER.id, 'Inter');
		expect(props.onOpenPreview).not.toHaveBeenCalled();
		expect(screen.getByRole('button', { name: /^Inter/ }).getAttribute('aria-expanded')).toBe(
			'false'
		);
		expect(ipc.installGoogleFont).not.toHaveBeenCalled();
	});

	it('says a saved family is saved, and asks to take it out', async () => {
		const props = mount({ savedFamilyIds: [INTER.id] });

		const save = await screen.findByRole('button', {
			name: 'Remove Inter from saved previews'
		});
		expect(save.getAttribute('aria-pressed')).toBe('true');
		expect(
			screen
				.getByRole('button', { name: 'Save Lora to previews' })
				.getAttribute('aria-pressed')
		).toBe('false');
		await fireEvent.click(save);

		expect(props.onToggleSaved).toHaveBeenCalledWith(INTER.id, 'Inter');
	});

	// A family FontNest already manages has no Install on its row, and can still be saved.
	it('is there for a family that has no Install button', async () => {
		ipc.listGoogleFonts.mockResolvedValue({
			families: [{ ...INTER, installed: true }, LORA],
			total: 2,
			offset: 0,
			limit: 40,
			snapshot: 'fixture'
		});
		mount();

		await screen.findByRole('button', { name: 'Save Inter to previews' });
		expect(screen.queryByRole('button', { name: /^Install Inter/ })).toBeNull();
		expect(screen.getByRole('button', { name: 'Install Lora' })).toBeTruthy();
	});
});

describe('Install on a row, with Quick install off', () => {
	it('opens the review with the whole family selected', async () => {
		mount({ quickInstall: false });

		await fireEvent.click(await screen.findByRole('button', { name: 'Install Inter…' }));

		await screen.findByRole('heading', { name: 'Install Inter?' });
		expect(HTMLDialogElement.prototype.showModal).toHaveBeenCalled();
		expect(screen.getByText(/download and verify 2 files/)).toBeTruthy();
		expect(ipc.installGoogleFont).not.toHaveBeenCalled();
	});
});
