import { describe, expect, it } from 'vitest';

import type { GoogleFontFamilyDetails } from '$lib/bindings/GoogleFontFamilyDetails';

import {
	catalogueCategoryLabel,
	faceFontDescriptors,
	inspectDiscoverFamily,
	nearestFace,
	type InspectedFace
} from './family';

function details(
	styles: Array<{ style: string; installed?: boolean; sizeBytes?: number }>,
	overrides: Partial<GoogleFontFamilyDetails> = {}
): GoogleFontFamilyDetails {
	return {
		id: 'gf:lora',
		family: 'Lora',
		category: 'serif',
		subsets: ['latin', 'cyrillic'],
		license: 'OFL-1.1',
		lastModified: '2026-06-18',
		version: 'Version 3.008',
		previewArtifactId: 'gf:lora:000000000001',
		artifacts: styles.map(({ style, installed = false, sizeBytes = 100_000 }, index) => ({
			id: `gf:lora:${String(index + 1).padStart(12, '0')}`,
			fileName: `Lora-${style.replaceAll(' ', '')}.ttf`,
			style,
			format: 'TrueType',
			sizeBytes,
			installed
		})),
		...overrides
	};
}

describe('inspectDiscoverFamily', () => {
	it('reads a catalogue family in the shape the inspector reads an installed one', () => {
		const family = inspectDiscoverFamily(
			details([{ style: 'Bold' }, { style: 'Italic' }, { style: 'Regular' }])
		);

		expect(family.id).toBe('gf:lora');
		expect(family.name).toBe('Lora');
		expect(family.faceCount).toBe(3);
		expect(family.fileCount).toBe(3);
		expect(family.weights).toEqual([400, 700]);
		expect(family.formats).toEqual(['TrueType']);
		expect(family.variable).toBe(false);
		expect(family.hasConflict).toBe(false);
	});

	it('claims no place on this computer for a family that is not installed', () => {
		const family = inspectDiscoverFamily(details([{ style: 'Regular' }]));

		expect(family.origins).toEqual([]);
		expect(family.faces[0].origin).toBeNull();
		expect(family.catalogue?.installedCount).toBe(0);
	});

	it('names each face by its artifact ID and never by a file path', () => {
		const family = inspectDiscoverFamily(details([{ style: 'Regular' }, { style: 'Bold' }]));

		expect(family.faces.map((face) => face.id)).toEqual([
			'gf:lora:000000000001',
			'gf:lora:000000000002'
		]);
		expect(family.faces.every((face) => face.faceIndex === 0)).toBe(true);
	});

	it('orders the files lightest first, the upright cut before its italic', () => {
		const family = inspectDiscoverFamily(
			details([
				{ style: 'BoldItalic' },
				{ style: 'Italic' },
				{ style: 'Bold' },
				{ style: 'Regular' }
			])
		);

		expect(family.faces.map((face) => face.styleName)).toEqual([
			'Regular',
			'Italic',
			'Bold',
			'BoldItalic'
		]);
		expect(family.faces.map((face) => face.style)).toEqual([
			'normal',
			'italic',
			'normal',
			'italic'
		]);
	});

	it('knows a variable file from a static one', () => {
		const family = inspectDiscoverFamily(
			details([{ style: 'Variable (wght)' }, { style: 'Variable Italic (wght)' }])
		);

		expect(family.variable).toBe(true);
		expect(family.faces.map((face) => face.variable)).toEqual([true, true]);
		expect(family.faces.map((face) => face.style)).toEqual(['normal', 'italic']);
	});

	it('carries what only the catalogue knows', () => {
		const family = inspectDiscoverFamily(
			details([
				{ style: 'Regular', installed: true, sizeBytes: 120_000 },
				{ style: 'Bold', sizeBytes: 130_000 }
			])
		);

		expect(family.catalogue).toEqual({
			provider: 'Google Fonts',
			category: 'serif',
			subsets: ['latin', 'cyrillic'],
			license: 'OFL-1.1',
			version: 'Version 3.008',
			lastModified: '2026-06-18',
			previewFaceId: 'gf:lora:000000000001',
			installedCount: 1,
			totalBytes: 250_000
		});
		expect(family.faces.map((face) => face.installed)).toEqual([true, false]);
		expect(family.faces.map((face) => face.sizeBytes)).toEqual([120_000, 130_000]);
	});

	it('takes the catalogue’s word that a family is monospaced', () => {
		expect(
			inspectDiscoverFamily(details([{ style: 'Regular' }], { category: 'monospace' }))
				.monospaced
		).toBe(true);
		expect(inspectDiscoverFamily(details([{ style: 'Regular' }])).monospaced).toBe(false);
	});
});

describe('nearestFace', () => {
	function face(weight: number, style: InspectedFace['style'], variable = false): InspectedFace {
		return {
			id: `gf:test:${weight}${style}${variable ? 'v' : ''}`,
			postScriptName: '',
			styleName: `${weight} ${style}`,
			style,
			weight,
			format: 'TrueType',
			origin: null,
			fileName: 'Test.ttf',
			faceIndex: 0,
			variable
		};
	}

	const statics = [
		face(300, 'normal'),
		face(400, 'normal'),
		face(400, 'italic'),
		face(700, 'normal'),
		face(700, 'italic')
	];

	it('has nothing to offer for a family with no files', () => {
		expect(nearestFace([], 400)).toBeNull();
	});

	it('takes the upright cut closest to the weight asked for', () => {
		expect(nearestFace(statics, 320)?.weight).toBe(300);
		expect(nearestFace(statics, 650)?.weight).toBe(700);
		expect(nearestFace(statics, 650)?.style).toBe('normal');
	});

	it('goes heavier on a tie, so the text never reads lighter than asked', () => {
		expect(nearestFace(statics, 550)?.weight).toBe(700);
		expect(nearestFace(statics, 350)?.weight).toBe(400);
	});

	it('matches posture before weight', () => {
		const italic = nearestFace(statics, 300, true);

		expect(italic?.style).toBe('italic');
		expect(italic?.weight).toBe(400);
	});

	it('falls back to an upright cut when the family has no italic', () => {
		const uprights = statics.filter((candidate) => candidate.style === 'normal');

		expect(nearestFace(uprights, 700, true)?.weight).toBe(700);
	});

	it('prefers a variable file, which reaches the weight exactly', () => {
		const withVariable = [...statics, face(400, 'normal', true)];

		expect(nearestFace(withVariable, 650)?.variable).toBe(true);
		// The variable file is upright, so an italic is still drawn by a real italic.
		expect(nearestFace(withVariable, 650, true)?.variable).toBe(false);
	});
});

describe('faceFontDescriptors', () => {
	const base: InspectedFace = {
		id: 'gf:test:1',
		postScriptName: '',
		styleName: 'Bold Italic',
		style: 'italic',
		weight: 700,
		format: 'TrueType',
		origin: null,
		fileName: 'Test.ttf',
		faceIndex: 0,
		variable: false
	};

	it('advertises a static face at its own weight, so nothing is faked on top of it', () => {
		expect(faceFontDescriptors(base)).toEqual({ weight: '700', style: 'italic' });
	});

	it('advertises a variable face across the whole range', () => {
		expect(faceFontDescriptors({ ...base, variable: true, style: 'normal' })).toEqual({
			weight: '1 1000',
			style: 'normal'
		});
	});
});

describe('catalogueCategoryLabel', () => {
	it('names the categories the catalogue uses, and passes on one it does not know', () => {
		expect(catalogueCategoryLabel('sans-serif')).toBe('Sans serif');
		expect(catalogueCategoryLabel('handwriting')).toBe('Handwriting');
		expect(catalogueCategoryLabel('symbols')).toBe('symbols');
	});
});
