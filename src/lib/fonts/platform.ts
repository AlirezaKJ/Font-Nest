import type { FontPlatform } from '$lib/bindings/FontPlatform';

/**
 * The sentences that depend on which operating system FontNest is running on.
 *
 * A font is installed the way its system expects: registered for the account on Windows, a file
 * in the person's own font folder on Linux. A sentence about that has to describe the system it
 * is read on, so each one is written out whole for each system and never assembled around a
 * system's name. Everything else the interface says is the same everywhere and stays where it is
 * used.
 */
export interface PlatformCopy {
	/** A family from Discover was installed. */
	installed: (family: string) => string;
	/** A family was removed. */
	removed: (family: string) => string;
	/** One font file the person chose was imported. */
	imported: (font: string) => string;
	/** What one press of Install on a Discover row does. */
	installHint: (family: string) => string;
	/** What the install review says is about to happen to the files it lists. */
	installReview: (files: number) => string;
	/** What the removal confirmation says is about to happen to a family's files. */
	removeReview: (files: number) => string;
	/** Why a real font can be looked at and not installed. */
	previewOnly: string;
	/** The label for a font the operating system owns. */
	systemOwned: string;
	/** Why a removal left a font alone, as the clause after "because". */
	kept: {
		locationUnavailable: string;
		notRegistered: string;
		protected: string;
	};
	/** The same reasons as sentences of their own. */
	refused: {
		notRegistered: string;
		protected: string;
	};
	/** The file manager opened a font's folder and could not select the file in it. */
	revealedFolder: string;
}

const WINDOWS: PlatformCopy = {
	installed: (family) => `${family} was installed for your Windows account.`,
	removed: (family) => `${family} was removed from your Windows account.`,
	imported: (font) => `${font} is now available to every application on this computer.`,
	installHint: (family) => `Install every style of ${family} for your Windows account`,
	installReview: (files) =>
		`FontNest will download and verify ${files} ${files === 1 ? 'file' : 'files'}, then register them for your Windows account.`,
	removeReview: (files) =>
		`FontNest will unregister ${files} ${files === 1 ? 'file' : 'files'} and move them out of your font folder. Any file it cannot prove it installed is left where it is.`,
	previewOnly:
		'A real font, in a format Windows does not install from a file: collections and web fonts can be looked at but not installed.',
	systemOwned: 'Belongs to Windows',
	kept: {
		locationUnavailable: 'your Windows font folder could not be found',
		notRegistered: 'Windows no longer has it registered to that file',
		protected: 'Windows protects it'
	},
	refused: {
		notRegistered: 'Windows no longer has that font registered to this file.',
		protected: 'Windows protects that font.'
	},
	revealedFolder:
		'Windows does not allow selecting files inside its Fonts folder, so FontNest opened the folder itself.'
};

/**
 * Linux keeps no registry of fonts. Programs find a font because its file is in a font folder, so
 * these say where the file went and name no system doing anything to it.
 */
const LINUX: PlatformCopy = {
	installed: (family) => `${family} was installed for your account.`,
	removed: (family) => `${family} was removed from your account.`,
	// Nothing tells a running program that a font folder changed, the way Windows does.
	imported: (font) =>
		`${font} is now in your font folder. Applications that are already open may need reopening to see it.`,
	installHint: (family) => `Install every style of ${family} for your account`,
	installReview: (files) =>
		files === 1
			? 'FontNest will download and verify 1 file, then add it to your font folder.'
			: `FontNest will download and verify ${files} files, then add them to your font folder.`,
	removeReview: (files) =>
		`FontNest will move ${files} ${files === 1 ? 'file' : 'files'} out of your font folder. Any file it cannot prove it installed is left where it is.`,
	previewOnly:
		'A real font, in a format FontNest does not install: collections and web fonts can be looked at but not installed.',
	systemOwned: 'Belongs to the system',
	kept: {
		locationUnavailable: 'your font folder could not be found',
		notRegistered: 'its record no longer matches the name the font gives itself',
		protected: 'it is not in a folder for your own fonts'
	},
	refused: {
		notRegistered: 'The record of that font no longer matches the name the font gives itself.',
		protected: 'That font is not in a folder for your own fonts, so FontNest left it alone.'
	},
	revealedFolder: 'FontNest opened the folder this font is in.'
};

const COPY: Record<FontPlatform, PlatformCopy> = {
	windows: WINDOWS,
	linux: LINUX,
	// Nothing is installed here, so the sentences that name no system are the true ones.
	unsupported: LINUX
};

export function platformCopy(platform: FontPlatform): PlatformCopy {
	return COPY[platform];
}

/** Whether a value that came over IPC names a system this build has wording for. */
export function isFontPlatform(value: unknown): value is FontPlatform {
	return typeof value === 'string' && Object.hasOwn(COPY, value);
}

/** Whether this build installs fonts at all. Showing and previewing them works everywhere. */
export function installsFonts(platform: FontPlatform): boolean {
	return platform !== 'unsupported';
}

/** Why Discover offers no Install where this build installs nothing. */
export const INSTALLS_NOTHING_NOTICE =
	'This build of FontNest installs fonts on Windows and Linux only';
