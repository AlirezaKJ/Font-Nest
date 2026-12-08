import { describe, expect, it } from 'vitest';

import {
	asksBeforeInstalling,
	formatDownloadSize,
	installBlockedNotice,
	installOutcomeMessage,
	livePreviewFailedMessage,
	unreadableStorageStatus
} from './install';

describe('installBlockedNotice', () => {
	it('says nothing while the session may install, or before the status is known', () => {
		expect(installBlockedNotice(null)).toBe('');
		expect(
			installBlockedNotice({
				writable: true,
				reason: null,
				platform: 'windows',
				recoveredOperations: 0,
				quarantinedOperations: 0
			})
		).toBe('');
	});

	it('says why installing is off in a read-only session', () => {
		expect(
			installBlockedNotice({
				writable: false,
				reason: 'ledgerDamaged',
				platform: 'linux',
				recoveredOperations: 0,
				quarantinedOperations: 0
			})
		).toMatch(/ledger is damaged/);
		expect(
			installBlockedNotice({
				writable: false,
				reason: 'locked',
				platform: 'windows',
				recoveredOperations: 0,
				quarantinedOperations: 0
			})
		).toMatch(/Another FontNest/);
	});

	it('treats a status it could not read as a reason not to install', () => {
		expect(installBlockedNotice(unreadableStorageStatus('linux'))).not.toBe('');
		expect(unreadableStorageStatus('linux').platform).toBe('linux');
	});

	it('says this build installs nothing where it has no way to', () => {
		expect(
			installBlockedNotice({
				writable: true,
				reason: null,
				platform: 'unsupported',
				recoveredOperations: 0,
				quarantinedOperations: 0
			})
		).toMatch(/Windows and Linux only/);
	});
});

describe('asksBeforeInstalling', () => {
	const none = new Set<string>();

	it('always asks while Quick install is off', () => {
		expect(asksBeforeInstalling(false, 'Inter', none)).toBe(true);
	});

	it('installs straight away with Quick install on', () => {
		expect(asksBeforeInstalling(true, 'Inter', none)).toBe(false);
	});

	it('still asks when a family by that name is already on this computer', () => {
		expect(asksBeforeInstalling(true, 'Inter', new Set(['inter']))).toBe(true);
		expect(asksBeforeInstalling(true, 'INTER', new Set(['inter']))).toBe(true);
	});
});

describe('what an install says afterwards', () => {
	it('says the family was installed when files landed', () => {
		expect(
			installOutcomeMessage(
				{
					familyId: 'gf:inter',
					familyName: 'Inter',
					installedArtifactIds: ['gf:inter:000000000001'],
					alreadyInstalledArtifactIds: []
				},
				'windows'
			)
		).toBe('Inter was installed for your Windows account.');
	});

	it('names Windows only where it installed on Windows', () => {
		expect(
			installOutcomeMessage(
				{
					familyId: 'gf:inter',
					familyName: 'Inter',
					installedArtifactIds: ['gf:inter:000000000001'],
					alreadyInstalledArtifactIds: []
				},
				'linux'
			)
		).toBe('Inter was installed for your account.');
	});

	it('says so when there was nothing left to install', () => {
		expect(
			installOutcomeMessage(
				{
					familyId: 'gf:inter',
					familyName: 'Inter',
					installedArtifactIds: [],
					alreadyInstalledArtifactIds: ['gf:inter:000000000001']
				},
				'linux'
			)
		).toBe('Inter is already managed by FontNest.');
	});

	it('owns up to a font that installed but could not be drawn in this window', () => {
		expect(livePreviewFailedMessage('Inter')).toMatch(/installed, but its live preview/);
	});
});

describe('formatDownloadSize', () => {
	it('never rounds a small file down to nothing', () => {
		expect(formatDownloadSize(200)).toBe('1 KB');
	});

	it('states kilobytes whole and megabytes to one place', () => {
		expect(formatDownloadSize(480_000)).toBe('469 KB');
		expect(formatDownloadSize(2_621_440)).toBe('2.5 MB');
	});
});
