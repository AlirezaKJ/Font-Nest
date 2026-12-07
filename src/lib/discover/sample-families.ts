/**
 * The handful of families the browser dev server shows in place of the Google Fonts catalogue.
 * The desktop app never reads these: there the catalogue and every file come from Rust.
 */

import type { GoogleFontFamilyDetails } from '$lib/bindings/GoogleFontFamilyDetails';
import type { GoogleFontFamilySummary } from '$lib/bindings/GoogleFontFamilySummary';

export const SAMPLE_FAMILIES: GoogleFontFamilySummary[] = [
	{
		id: 'gf:inter',
		family: 'Inter',
		category: 'sans-serif',
		subsets: ['latin', 'latin-ext', 'cyrillic'],
		license: 'OFL-1.1',
		artifactCount: 2,
		previewArtifactId: 'gf:inter:preview',
		variable: true,
		lastModified: '2026-06-18',
		installed: true
	},
	{
		id: 'gf:jetbrains-mono',
		family: 'JetBrains Mono',
		category: 'monospace',
		subsets: ['latin', 'latin-ext', 'cyrillic'],
		license: 'OFL-1.1',
		artifactCount: 2,
		previewArtifactId: 'gf:jetbrains-mono:preview',
		variable: true,
		lastModified: '2026-05-22',
		installed: false
	},
	{
		id: 'gf:noto-sans',
		family: 'Noto Sans',
		category: 'sans-serif',
		subsets: ['latin', 'greek', 'cyrillic', 'devanagari'],
		license: 'OFL-1.1',
		artifactCount: 4,
		previewArtifactId: 'gf:noto-sans:preview',
		variable: true,
		lastModified: '2026-04-03',
		installed: false
	},
	{
		id: 'gf:playfair-display',
		family: 'Playfair Display',
		category: 'serif',
		subsets: ['latin', 'latin-ext', 'vietnamese'],
		license: 'OFL-1.1',
		artifactCount: 2,
		previewArtifactId: 'gf:playfair-display:preview',
		variable: true,
		lastModified: '2026-03-14',
		installed: false
	},
	{
		id: 'gf:roboto',
		family: 'Roboto',
		category: 'sans-serif',
		subsets: ['latin', 'greek', 'cyrillic'],
		license: 'Apache-2.0',
		artifactCount: 8,
		previewArtifactId: 'gf:roboto:preview',
		variable: false,
		lastModified: '2026-02-11',
		installed: false
	},
	{
		id: 'gf:source-serif-4',
		family: 'Source Serif 4',
		category: 'serif',
		subsets: ['latin', 'latin-ext', 'vietnamese'],
		license: 'OFL-1.1',
		artifactCount: 2,
		previewArtifactId: 'gf:source-serif-4:preview',
		variable: true,
		lastModified: '2026-01-28',
		installed: false
	}
];

export function sampleDetails(family: GoogleFontFamilySummary): GoogleFontFamilyDetails {
	return {
		id: family.id,
		family: family.family,
		category: family.category,
		subsets: family.subsets,
		license: family.license,
		lastModified: family.lastModified,
		version: 'Browser fixture',
		previewArtifactId: family.previewArtifactId,
		artifacts: [
			{
				id: `${family.id}:regular`,
				fileName: `${family.family.replaceAll(' ', '')}${family.variable ? '[wght]' : '-Regular'}.ttf`,
				style: family.variable ? 'Variable' : 'Regular',
				format: 'TrueType',
				sizeBytes: 480_000,
				installed: family.installed
			},
			{
				id: `${family.id}:italic`,
				fileName: `${family.family.replaceAll(' ', '')}-Italic${family.variable ? '[wght]' : ''}.ttf`,
				style: family.variable ? 'Variable Italic' : 'Italic',
				format: 'TrueType',
				sizeBytes: 510_000,
				installed: family.installed
			}
		]
	};
}

/** The fixture details for a family ID, or `null` when the fixtures do not list it. */
export function sampleDetailsFor(familyId: string): GoogleFontFamilyDetails | null {
	const family = SAMPLE_FAMILIES.find((candidate) => candidate.id === familyId);
	return family ? sampleDetails(family) : null;
}
