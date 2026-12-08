import { describe, expect, it } from 'vitest';

import type { FontPlatform } from '$lib/bindings/FontPlatform';

import { installsFonts, isFontPlatform, platformCopy, type PlatformCopy } from './platform';

const PLATFORMS: FontPlatform[] = ['windows', 'linux', 'unsupported'];

/** Every sentence a system's copy can produce, for a family and for one file and several. */
function sentences(copy: PlatformCopy): string[] {
	return [
		copy.installed('Inter'),
		copy.removed('Inter'),
		copy.imported('Inter Regular'),
		copy.installHint('Inter'),
		copy.installReview(1),
		copy.installReview(3),
		copy.removeReview(1),
		copy.removeReview(3),
		copy.previewOnly,
		copy.systemOwned,
		...Object.values(copy.kept),
		...Object.values(copy.refused),
		copy.revealedFolder
	];
}

describe('the wording that depends on the operating system', () => {
	it('has every sentence for every system', () => {
		for (const platform of PLATFORMS) {
			for (const sentence of sentences(platformCopy(platform))) {
				expect(sentence.trim().length).toBeGreaterThan(0);
			}
		}
	});

	// The reason this table exists: a person on Linux was told their font was installed for their
	// Windows account.
	it('names Windows only on Windows', () => {
		expect(platformCopy('windows').installed('Inter')).toBe(
			'Inter was installed for your Windows account.'
		);
		for (const platform of ['linux', 'unsupported'] as const) {
			for (const sentence of sentences(platformCopy(platform))) {
				expect(sentence).not.toContain('Windows');
			}
		}
	});

	it('says where the font went on Linux, which has nothing to register it with', () => {
		const copy = platformCopy('linux');

		expect(copy.installed('Inter')).toBe('Inter was installed for your account.');
		expect(copy.installReview(1)).toBe(
			'FontNest will download and verify 1 file, then add it to your font folder.'
		);
		expect(copy.installReview(3)).toBe(
			'FontNest will download and verify 3 files, then add them to your font folder.'
		);
	});

	// Windows tells running programs that the fonts changed. Nothing does on Linux, so a program
	// that is already open can go on not listing the font.
	it('promises an imported font to open applications only where they are told about it', () => {
		expect(platformCopy('windows').imported('Acme Regular')).toBe(
			'Acme Regular is now available to every application on this computer.'
		);
		expect(platformCopy('linux').imported('Acme Regular')).toBe(
			'Acme Regular is now in your font folder. Applications that are already open may need reopening to see it.'
		);
	});

	it('counts the files in the install review', () => {
		expect(platformCopy('windows').installReview(1)).toContain('1 file,');
		expect(platformCopy('windows').installReview(2)).toContain('2 files,');
	});

	// Removing a font on Windows takes its registration away first. On Linux moving the file is
	// the whole of it, so the confirmation promises nothing else.
	it('says what a removal does on the system it is confirmed on', () => {
		expect(platformCopy('windows').removeReview(2)).toBe(
			'FontNest will unregister 2 files and move them out of your font folder. Any file it cannot prove it installed is left where it is.'
		);
		expect(platformCopy('linux').removeReview(1)).toBe(
			'FontNest will move 1 file out of your font folder. Any file it cannot prove it installed is left where it is.'
		);
	});
});

describe('a system named over IPC', () => {
	it('is taken only when this build has wording for it', () => {
		expect(PLATFORMS.every(isFontPlatform)).toBe(true);
		for (const value of [undefined, null, '', 'macos', 'toString', 7]) {
			expect(isFontPlatform(value)).toBe(false);
		}
	});
});

describe('whether this build installs fonts', () => {
	it('does on Windows and Linux, and nowhere else', () => {
		expect(PLATFORMS.filter(installsFonts)).toEqual(['windows', 'linux']);
	});
});
