/**
 * What the inspector reads a family as, whether it is installed on this computer or still sitting
 * in the Discover catalogue.
 *
 * An installed family arrives from the scan and is used as it is. A catalogue family is built
 * here from the manifest's file list, in the same shape, so one inspector draws both. The
 * difference that matters stays visible: a catalogue family carries `catalogue`, its faces have
 * no origin on this computer, and their IDs are provider artifact IDs, not scanned face IDs.
 */

import type { FontFaceSummary } from '$lib/bindings/FontFaceSummary';
import type { FontFamilySummary } from '$lib/bindings/FontFamilySummary';
import type { FontOrigin } from '$lib/bindings/FontOrigin';
import type { GoogleFontArtifactSummary } from '$lib/bindings/GoogleFontArtifactSummary';
import type { GoogleFontFamilyDetails } from '$lib/bindings/GoogleFontFamilyDetails';
import { isItalicStyle, isVariableStyle, styleWeight } from '$lib/discover/preview-weights';

export type InspectedFace = Omit<FontFaceSummary, 'origin' | 'monospaced'> & {
	/** Where an installed face lives. `null` for a catalogue file, which is not installed. */
	origin: FontOrigin | null;
	/** Catalogue files only: how large the download is. */
	sizeBytes?: number;
	/** Catalogue files only: whether FontNest has installed this exact file. */
	installed?: boolean;
};

/** What the catalogue says about a family that the font files themselves do not. */
export type CatalogueFacts = {
	provider: string;
	category: string;
	subsets: string[];
	license: string;
	version: string;
	lastModified: string;
	/** The file the catalogue draws the family's name in. */
	previewFaceId: string;
	/** How many of the family's files FontNest has installed. */
	installedCount: number;
	totalBytes: number;
};

export type InspectedFamily = Omit<FontFamilySummary, 'faces' | 'styles'> & {
	faces: InspectedFace[];
	/** Present when the family was read from the Discover catalogue, not from this computer. */
	catalogue?: CatalogueFacts;
};

const CATEGORY_LABELS: Record<string, string> = {
	'sans-serif': 'Sans serif',
	serif: 'Serif',
	monospace: 'Monospace',
	display: 'Display',
	handwriting: 'Handwriting'
};

export function catalogueCategoryLabel(category: string): string {
	return CATEGORY_LABELS[category] ?? category;
}

function artifactFace(artifact: GoogleFontArtifactSummary): InspectedFace {
	const variable = isVariableStyle(artifact.style);
	return {
		id: artifact.id,
		// The manifest does not carry it. The inspector shows the name the parser reads instead.
		postScriptName: '',
		styleName: artifact.style,
		style: isItalicStyle(artifact.style)
			? 'italic'
			: /oblique/i.test(artifact.style)
				? 'oblique'
				: 'normal',
		// A variable file states its own range once it is parsed; until then it sits at regular.
		weight: styleWeight(artifact.style) ?? 400,
		format: artifact.format,
		origin: null,
		fileName: artifact.fileName,
		// A provider artifact is one font file, never a collection.
		faceIndex: 0,
		variable,
		sizeBytes: artifact.sizeBytes,
		installed: artifact.installed
	};
}

/** Lightest first, and the upright cut of a weight before its italic. */
function byWeightThenPosture(left: InspectedFace, right: InspectedFace): number {
	return (
		left.weight - right.weight ||
		Number(left.style !== 'normal') - Number(right.style !== 'normal')
	);
}

/** Builds the inspector's view of a Discover family from its catalogue details. */
export function inspectDiscoverFamily(details: GoogleFontFamilyDetails): InspectedFamily {
	const faces = details.artifacts.map(artifactFace).sort(byWeightThenPosture);
	const weights = [...new Set(faces.map((face) => face.weight))].sort((a, b) => a - b);
	return {
		id: details.id,
		name: details.family,
		faceCount: faces.length,
		fileCount: faces.length,
		weights,
		formats: [...new Set(faces.map((face) => face.format))],
		origins: [],
		// The catalogue files it under a category; the parser confirms it face by face.
		monospaced: details.category === 'monospace',
		variable: faces.some((face) => face.variable),
		hasConflict: false,
		faces,
		catalogue: {
			provider: 'Google Fonts',
			category: details.category,
			subsets: details.subsets,
			license: details.license,
			version: details.version,
			lastModified: details.lastModified,
			previewFaceId: details.previewArtifactId,
			installedCount: details.artifacts.filter((artifact) => artifact.installed).length,
			totalBytes: details.artifacts.reduce((total, artifact) => total + artifact.sizeBytes, 0)
		}
	};
}

/**
 * The face that stands in for a weight and posture the family was asked to draw.
 *
 * A catalogue family is not installed, so nothing can pick a cut by family name: each file is
 * loaded under its own name and the page has to say which one it wants. Posture is matched
 * first, since a bold upright is a worse stand-in for an italic than a lighter italic is. Then
 * a variable file wins, because it reaches the weight exactly; then the nearest static weight,
 * the heavier one on a tie so a request for 550 between 500 and 600 does not read lighter than
 * asked.
 */
export function nearestFace(
	faces: readonly InspectedFace[],
	weight: number,
	italic = false
): InspectedFace | null {
	const postured = faces.filter((face) => (face.style !== 'normal') === italic);
	const candidates = postured.length ? postured : faces;
	const variable = candidates.find((face) => face.variable);
	if (variable) return variable;

	let best: InspectedFace | null = null;
	for (const face of candidates) {
		if (!best) {
			best = face;
			continue;
		}
		const distance = Math.abs(face.weight - weight);
		const bestDistance = Math.abs(best.weight - weight);
		if (distance < bestDistance || (distance === bestDistance && face.weight > best.weight)) {
			best = face;
		}
	}
	return best;
}

/** How a face has to describe itself to CSS so the web view draws the file and nothing on top. */
export function faceFontDescriptors(face: InspectedFace): { weight: string; style: string } {
	return {
		// A variable face has to advertise a range or the web view treats it as a single 400 cut
		// and fakes the rest; a static face advertises its own weight.
		weight: face.variable ? '1 1000' : String(face.weight),
		style: face.style === 'italic' ? 'italic' : 'normal'
	};
}
