import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import type { ComponentProps } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { GoogleFontFamilyDetails } from '$lib/bindings/GoogleFontFamilyDetails';
import type { GoogleFontInstallResult } from '$lib/bindings/GoogleFontInstallResult';
import type { ManagedStorageStatus } from '$lib/bindings/ManagedStorageStatus';

import DiscoverPreviewView from './DiscoverPreviewView.svelte';

/**
 * The inspector for a family that is still in the Discover catalogue: what it says about where
 * the family stands, and Install, which is the one place besides a Discover row where a press
 * may skip the review.
 */

const ipc = vi.hoisted(() => ({
	getGoogleFontDetails: vi.fn(),
	installGoogleFont: vi.fn(),
	managedStorageStatus: vi.fn(),
	// The inspector's own questions about a file never answer here. These tests are about the
	// family's standing and about Install, and a file that never arrives is a state the page has
	// to hold anyway.
	unanswered: () => new Promise<never>(() => {})
}));

vi.mock('$lib/tauri/commands', () => ({
	getGoogleFontDetails: ipc.getGoogleFontDetails,
	installGoogleFont: ipc.installGoogleFont,
	managedStorageStatus: ipc.managedStorageStatus,
	prepareGoogleFontPreview: ipc.unanswered,
	inspectGoogleFontFace: ipc.unanswered,
	inspectGoogleFontGlyphOutline: ipc.unanswered,
	exportGoogleFontParserJson: ipc.unanswered,
	previewFontFace: ipc.unanswered,
	inspectFontFace: ipc.unanswered,
	inspectFontGlyphOutline: ipc.unanswered,
	exportFontFaceParserJson: ipc.unanswered,
	cancelFontFaceParserExport: async () => {}
}));

// Drawing an installed font in the window needs FontFace, which jsdom does not have.
vi.mock('$lib/fonts/session-fonts', () => ({
	activateInstalledGoogleFont: vi.fn(async () => {})
}));

const LORA = 'gf:lora';
const REGULAR = `${LORA}:000000000001`;
const BOLD = `${LORA}:000000000002`;

function details(installed: string[] = []): GoogleFontFamilyDetails {
	return {
		id: LORA,
		family: 'Lora',
		category: 'serif',
		subsets: ['latin'],
		license: 'OFL-1.1',
		lastModified: '2026-06-18',
		version: 'Version 3.008',
		previewArtifactId: REGULAR,
		artifacts: [
			{ id: REGULAR, style: 'Regular' },
			{ id: BOLD, style: 'Bold' }
		].map(({ id, style }) => ({
			id,
			fileName: `Lora-${style}.ttf`,
			style,
			format: 'TrueType',
			sizeBytes: 300_000,
			installed: installed.includes(id)
		}))
	};
}

function result(overrides: Partial<GoogleFontInstallResult> = {}): GoogleFontInstallResult {
	return {
		familyId: LORA,
		familyName: 'Lora',
		installedArtifactIds: [REGULAR, BOLD],
		alreadyInstalledArtifactIds: [],
		...overrides
	};
}

const WRITABLE: ManagedStorageStatus = {
	writable: true,
	reason: null,
	platform: 'windows',
	recoveredOperations: 0,
	quarantinedOperations: 0
};

function mount(overrides: Partial<ComponentProps<typeof DiscoverPreviewView>> = {}) {
	const props = {
		familyId: LORA,
		installedFamilyNames: [],
		previewText: 'Handgloves',
		previewSize: 64,
		previewWeight: 400,
		pinned: true,
		native: true,
		quickInstall: true,
		onBack: vi.fn(),
		onTogglePinned: vi.fn(),
		onPreviewText: vi.fn(),
		onPreviewSize: vi.fn(),
		onPreviewWeight: vi.fn(),
		onCopy: vi.fn(),
		onInstalled: vi.fn(),
		onShowInLibrary: vi.fn(),
		onToast: vi.fn(),
		...overrides
	};
	render(DiscoverPreviewView, props);
	return props;
}

/** What the header says first about the family: whether it is on this computer. */
function standing(): string {
	return document.querySelector('.fact-chips li')?.textContent?.trim() ?? '';
}

beforeEach(() => {
	Object.assign(window, {
		__TAURI_INTERNALS__: {},
		IntersectionObserver: class {
			observe() {}
			unobserve() {}
			disconnect() {}
		}
	});
	HTMLDialogElement.prototype.showModal = vi.fn(function (this: HTMLDialogElement) {
		this.open = true;
	});
	HTMLDialogElement.prototype.close = vi.fn(function (this: HTMLDialogElement) {
		this.open = false;
	});
	ipc.getGoogleFontDetails.mockReset().mockResolvedValue(details());
	ipc.installGoogleFont.mockReset();
	ipc.managedStorageStatus.mockReset().mockResolvedValue(WRITABLE);
});

afterEach(() => {
	const stubbed = window as { __TAURI_INTERNALS__?: unknown; IntersectionObserver?: unknown };
	delete stubbed.__TAURI_INTERNALS__;
	delete stubbed.IntersectionObserver;
});

describe('a Discover family in the inspector', () => {
	it('is read by its catalogue ID and says it is not installed', async () => {
		mount();

		await screen.findByRole('heading', { level: 1, name: 'Lora' });

		expect(ipc.getGoogleFontDetails).toHaveBeenCalledWith(LORA);
		expect(standing()).toBe('Not installed');
		expect(screen.getByRole('button', { name: 'Discover' })).toBeTruthy();
	});

	it('goes back to Discover, not to the library', async () => {
		const props = mount();

		await fireEvent.click(await screen.findByRole('button', { name: 'Discover' }));

		expect(props.onBack).toHaveBeenCalled();
	});

	it('says how much of a partly installed family is on this computer', async () => {
		ipc.getGoogleFontDetails.mockResolvedValue(details([REGULAR]));
		mount();

		await screen.findByRole('heading', { level: 1, name: 'Lora' });

		expect(standing()).toBe('1 of 2 installed');
		expect(screen.getByRole('button', { name: 'Install the rest' })).toBeTruthy();
	});

	it('explains itself when the catalogue cannot produce the family', async () => {
		ipc.getGoogleFontDetails.mockRejectedValueOnce({
			message: 'That family is not in the catalogue.'
		});
		const props = mount();

		await screen.findByRole('heading', { name: 'This family could not be opened' });
		expect(screen.getByText('That family is not in the catalogue.')).toBeTruthy();

		await fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
		await screen.findByRole('heading', { level: 1, name: 'Lora' });

		await waitFor(() => expect(ipc.getGoogleFontDetails).toHaveBeenCalledTimes(2));
		expect(props.onBack).not.toHaveBeenCalled();
	});
});

describe('Install in the inspector, with Quick install on', () => {
	it('installs every file on one press, without a review', async () => {
		ipc.installGoogleFont.mockResolvedValue(result());
		const props = mount();

		await fireEvent.click(await screen.findByRole('button', { name: 'Install' }));

		await waitFor(() => expect(standing()).toBe('Installed'));
		expect(ipc.installGoogleFont).toHaveBeenCalledWith(LORA, [REGULAR, BOLD]);
		expect(HTMLDialogElement.prototype.showModal).not.toHaveBeenCalled();
		expect(props.onToast).toHaveBeenCalledWith(
			'Lora was installed for your Windows account.',
			'success'
		);
		expect(props.onInstalled).toHaveBeenCalledTimes(1);
	});

	it('replaces Install with the way to the installed copy', async () => {
		ipc.installGoogleFont.mockResolvedValue(result());
		const props = mount();

		await fireEvent.click(await screen.findByRole('button', { name: 'Install' }));
		await fireEvent.click(await screen.findByRole('button', { name: 'Show in Library' }));

		expect(screen.queryByRole('button', { name: 'Install' })).toBeNull();
		expect(props.onShowInLibrary).toHaveBeenCalledWith('Lora');
	});

	it('does not start a second install while one is running', async () => {
		ipc.installGoogleFont.mockImplementation(() => new Promise(() => {}));
		mount();

		await fireEvent.click(await screen.findByRole('button', { name: 'Install' }));
		const busy = await screen.findByRole('button', { name: 'Installing' });
		// Still a button, so keyboard focus stays where it was while the family installs.
		expect(busy.getAttribute('aria-disabled')).toBe('true');
		await fireEvent.click(busy);

		expect(ipc.installGoogleFont).toHaveBeenCalledTimes(1);
	});

	it('hands the button back and says why when an install fails', async () => {
		ipc.installGoogleFont.mockRejectedValue({ message: 'The download was interrupted.' });
		const props = mount();

		await fireEvent.click(await screen.findByRole('button', { name: 'Install' }));

		await waitFor(() =>
			expect(props.onToast).toHaveBeenCalledWith('The download was interrupted.', 'error')
		);
		expect(screen.getByRole('button', { name: 'Install' })).toBeTruthy();
		expect(standing()).toBe('Not installed');
		expect(props.onInstalled).not.toHaveBeenCalled();
	});

	it('does not rescan when there was nothing left to install', async () => {
		ipc.installGoogleFont.mockResolvedValue(
			result({ installedArtifactIds: [], alreadyInstalledArtifactIds: [REGULAR, BOLD] })
		);
		const props = mount();

		await fireEvent.click(await screen.findByRole('button', { name: 'Install' }));

		await waitFor(() => expect(standing()).toBe('Installed'));
		expect(props.onToast).toHaveBeenCalledWith(
			'Lora is already managed by FontNest.',
			'success'
		);
		expect(props.onInstalled).not.toHaveBeenCalled();
	});

	// A second copy beside one installed some other way is worth a moment's thought, so Quick
	// install stops and shows the review, which says why.
	it('still asks when a family by that name is already on this computer', async () => {
		mount({ installedFamilyNames: ['LORA'] });

		await fireEvent.click(await screen.findByRole('button', { name: 'Install…' }));

		await screen.findByRole('heading', { name: 'Install Lora?' });
		expect(screen.getByText(/already on this computer from another source/)).toBeTruthy();
		expect(ipc.installGoogleFont).not.toHaveBeenCalled();
	});
});

describe('Install in the inspector, with Quick install off', () => {
	it('opens the review, and installs only once it is confirmed', async () => {
		ipc.installGoogleFont.mockResolvedValue(result());
		mount({ quickInstall: false });

		await fireEvent.click(await screen.findByRole('button', { name: 'Install…' }));

		await screen.findByRole('heading', { name: 'Install Lora?' });
		expect(HTMLDialogElement.prototype.showModal).toHaveBeenCalled();
		expect(screen.getByText(/download and verify 2 files/)).toBeTruthy();
		expect(ipc.installGoogleFont).not.toHaveBeenCalled();

		await fireEvent.click(screen.getByRole('button', { name: 'Install font files' }));

		await waitFor(() => expect(standing()).toBe('Installed'));
		expect(ipc.installGoogleFont).toHaveBeenCalledWith(LORA, [REGULAR, BOLD]);
	});

	it('reviews only the files that are not installed yet', async () => {
		ipc.getGoogleFontDetails.mockResolvedValue(details([REGULAR]));
		mount({ quickInstall: false });

		await fireEvent.click(await screen.findByRole('button', { name: 'Install the rest…' }));

		await screen.findByRole('heading', { name: 'Install Lora?' });
		expect(screen.getByText(/download and verify 1 file,/)).toBeTruthy();
	});

	it('installs nothing when the review is cancelled', async () => {
		mount({ quickInstall: false });

		await fireEvent.click(await screen.findByRole('button', { name: 'Install…' }));
		await screen.findByRole('heading', { name: 'Install Lora?' });
		await fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));

		expect(ipc.installGoogleFont).not.toHaveBeenCalled();
		expect(standing()).toBe('Not installed');
	});
});

describe('where installing is not possible', () => {
	it('offers no Install in a read-only session, and says why', async () => {
		ipc.managedStorageStatus.mockResolvedValue({
			writable: false,
			reason: 'ledgerDamaged',
			platform: 'windows',
			recoveredOperations: 0,
			quarantinedOperations: 0
		});
		mount();

		await screen.findByRole('heading', { level: 1, name: 'Lora' });

		expect(await screen.findByText(/ledger is damaged, so installing is off/)).toBeTruthy();
		expect(screen.queryByRole('button', { name: /^Install/ })).toBeNull();
	});

	it('offers no Install when the session’s standing cannot be read', async () => {
		ipc.managedStorageStatus.mockRejectedValue(new Error('unreachable'));
		mount();

		await screen.findByRole('heading', { level: 1, name: 'Lora' });

		await waitFor(() => expect(screen.queryByRole('button', { name: /^Install/ })).toBeNull());
	});

	it('offers no Install for a family that is already installed', async () => {
		ipc.getGoogleFontDetails.mockResolvedValue(details([REGULAR, BOLD]));
		mount();

		await screen.findByRole('heading', { level: 1, name: 'Lora' });

		expect(standing()).toBe('Installed');
		expect(screen.queryByRole('button', { name: /^Install/ })).toBeNull();
		expect(screen.getByRole('button', { name: 'Show in Library' })).toBeTruthy();
	});
});
