import { get } from 'svelte/store';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { AppUpdateMethod } from '$lib/bindings/AppUpdateMethod';
import { checkForAppUpdate, installAppUpdate, openReleasePage } from '$lib/tauri/commands';
import {
	type AppUpdaterState,
	appUpdater,
	checkForUpdates,
	installAvailableUpdate,
	openReleasePageForUpdate,
	progressPercent,
	resetAppUpdater,
	updateActionNote,
	updateAvailableNotice,
	updateSourceText,
	updateStatusText
} from './app-updater';

vi.mock('$lib/tauri/commands', () => ({
	checkForAppUpdate: vi.fn(),
	installAppUpdate: vi.fn(),
	openReleasePage: vi.fn()
}));

const NEWER = { currentVersion: '0.1.0', version: '0.1.1', notes: '', publishedAt: null };

function state(overrides: Partial<AppUpdaterState>): AppUpdaterState {
	return {
		status: 'idle',
		method: null,
		update: null,
		error: '',
		downloaded: 0,
		total: null,
		...overrides
	};
}

describe('app updater state', () => {
	beforeEach(() => {
		resetAppUpdater();
		vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
		vi.mocked(checkForAppUpdate).mockReset();
		vi.mocked(installAppUpdate).mockReset();
		vi.mocked(openReleasePage).mockReset();
	});

	afterEach(() => {
		vi.unstubAllGlobals();
	});

	it('presents an update returned by the trusted Rust command', async () => {
		const update = {
			currentVersion: '0.1.0',
			version: '0.1.1',
			notes: 'Updater ready.',
			publishedAt: null
		};
		vi.mocked(checkForAppUpdate).mockResolvedValue({ method: 'windowsInstaller', update });

		await expect(checkForUpdates()).resolves.toEqual(update);
		expect(get(appUpdater)).toMatchObject({
			status: 'available',
			method: 'windowsInstaller',
			update
		});
	});

	it('says it is current when the feed has nothing newer', async () => {
		vi.mocked(checkForAppUpdate).mockResolvedValue({ method: 'appImage', update: null });

		await expect(checkForUpdates()).resolves.toBeNull();
		expect(get(appUpdater)).toMatchObject({ status: 'current', method: 'appImage' });
	});

	// Rust does not check for a copy the release page did not install, so there is nothing to
	// call current or out of date.
	it('leaves a copy installed elsewhere to whatever installed it', async () => {
		vi.mocked(checkForAppUpdate).mockResolvedValue({ method: 'elsewhere', update: null });

		await checkForUpdates();

		expect(get(appUpdater)).toMatchObject({ status: 'elsewhere', method: 'elsewhere' });
		expect(updateStatusText(get(appUpdater))).toBe(
			'Updates come from wherever you installed FontNest.'
		);
	});

	it('offers the release page, not an install, for a package', async () => {
		vi.mocked(checkForAppUpdate).mockResolvedValue({ method: 'debPackage', update: NEWER });

		await checkForUpdates();
		await openReleasePageForUpdate();

		expect(openReleasePage).toHaveBeenCalledTimes(1);
		expect(installAppUpdate).not.toHaveBeenCalled();
		expect(get(appUpdater).status).toBe('available');
	});

	it('keeps the offer, and says why, when the release page does not open', async () => {
		vi.mocked(checkForAppUpdate).mockResolvedValue({ method: 'rpmPackage', update: NEWER });
		vi.mocked(openReleasePage).mockRejectedValue({
			code: 'release_page_unavailable',
			message:
				'FontNest could not open the release page. Open the address shown here in your browser.'
		});

		await checkForUpdates();
		await openReleasePageForUpdate();

		expect(get(appUpdater)).toMatchObject({
			status: 'error',
			update: NEWER,
			error: 'FontNest could not open the release page. Open the address shown here in your browser.'
		});
	});

	it('tracks download progress and installation state', async () => {
		const update = {
			currentVersion: '0.1.0',
			version: '0.1.1',
			notes: '',
			publishedAt: null
		};
		vi.mocked(checkForAppUpdate).mockResolvedValue({ method: 'windowsInstaller', update });
		vi.mocked(installAppUpdate).mockImplementation(async (_version, onEvent) => {
			onEvent({ event: 'downloadStarted', data: { total: 1000 } });
			onEvent({ event: 'downloadProgress', data: { downloaded: 500, total: 1000 } });
			onEvent({ event: 'installing' });
		});

		await checkForUpdates();
		await installAvailableUpdate();

		expect(installAppUpdate).toHaveBeenCalledWith('0.1.1', expect.any(Function));
		expect(get(appUpdater)).toMatchObject({
			status: 'installing',
			downloaded: 500,
			total: 1000
		});
	});

	// The update ends the process, so Rust holds it behind a font operation that is still running.
	// Saying nothing would leave a finished download sitting there looking stuck.
	it('says it is waiting while a font operation finishes, then installs', async () => {
		const update = {
			currentVersion: '0.1.0',
			version: '0.1.1',
			notes: '',
			publishedAt: null
		};
		const seen: string[] = [];
		vi.mocked(checkForAppUpdate).mockResolvedValue({ method: 'windowsInstaller', update });
		vi.mocked(installAppUpdate).mockImplementation(async (_version, onEvent) => {
			onEvent({ event: 'waitingForFonts' });
			seen.push(get(appUpdater).status);
			onEvent({ event: 'installing' });
			seen.push(get(appUpdater).status);
		});

		await checkForUpdates();
		await installAvailableUpdate();

		expect(seen).toEqual(['waiting', 'installing']);
	});

	it('does not check again while an update is waiting its turn', async () => {
		const update = {
			currentVersion: '0.1.0',
			version: '0.1.1',
			notes: '',
			publishedAt: null
		};
		let finish = () => {};
		vi.mocked(checkForAppUpdate).mockResolvedValue({ method: 'windowsInstaller', update });
		vi.mocked(installAppUpdate).mockImplementation((_version, onEvent) => {
			onEvent({ event: 'waitingForFonts' });
			return new Promise((resolve) => (finish = resolve));
		});

		await checkForUpdates();
		const installing = installAvailableUpdate();
		await checkForUpdates();

		expect(checkForAppUpdate).toHaveBeenCalledTimes(1);
		expect(get(appUpdater).status).toBe('waiting');
		finish();
		await installing;
	});

	it('says what happens to the app once an update installs, for the way it installs', () => {
		for (const [method, outcome] of [
			['windowsInstaller', 'close'],
			['appImage', 'restart']
		] as const) {
			expect(updateStatusText(state({ status: 'installing', method }))).toBe(
				`Installing the update. FontNest will ${outcome} shortly.`
			);
			expect(updateStatusText(state({ status: 'waiting', method }))).toBe(
				`Waiting for a font change to finish. FontNest will ${outcome} after that.`
			);
		}
	});

	it('explains how the offered version is taken', () => {
		expect(updateActionNote('windowsInstaller', '0.2.0')).toBe(
			'FontNest will close while Windows installs the update.'
		);
		expect(updateActionNote('appImage', '0.2.0')).toBe(
			'FontNest will restart once the new version is in place.'
		);
		expect(updateActionNote('debPackage', '0.2.0')).toBe(
			'Download the .deb for FontNest 0.2.0 from the release page and install it the way you installed this one.'
		);
		expect(updateActionNote('rpmPackage', '0.2.0')).toContain('Download the .rpm');
	});

	// Linux was told Windows would install the update before the method was known. No sentence
	// for a Linux build may name Windows.
	it('never names Windows to a copy that is not the Windows installer', () => {
		const linux: AppUpdateMethod[] = ['appImage', 'debPackage', 'rpmPackage', 'elsewhere'];
		for (const method of linux) {
			const sentences = [
				updateSourceText(method),
				updateActionNote(method, '0.2.0'),
				updateAvailableNotice('0.2.0', method),
				updateStatusText(state({ status: 'installing', method })),
				updateStatusText(state({ status: 'waiting', method }))
			];
			for (const sentence of sentences) expect(sentence).not.toMatch(/Windows/);
		}
	});

	it('asks to download a package and to install the rest', () => {
		expect(updateAvailableNotice('0.2.0', 'debPackage')).toBe(
			'FontNest 0.2.0 is available. Open Settings to download it.'
		);
		expect(updateAvailableNotice('0.2.0', 'appImage')).toBe(
			'FontNest 0.2.0 is available. Open Settings to install it.'
		);
	});

	it('says where updates come from for each way FontNest was installed', () => {
		expect(updateSourceText('windowsInstaller')).toMatch(/verified before installation/);
		expect(updateSourceText('appImage')).toMatch(/verified before installation/);
		expect(updateSourceText('debPackage')).toMatch(/You install the new package yourself/);
		expect(updateSourceText('elsewhere')).toMatch(/does not check for updates/);
	});

	it('calculates a bounded percentage only when total size is known', () => {
		expect(progressPercent(250, 1000)).toBe(25);
		expect(progressPercent(2000, 1000)).toBe(100);
		expect(progressPercent(10, null)).toBeNull();
	});
});
