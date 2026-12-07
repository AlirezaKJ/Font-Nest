/**
 * The questions the inspector asks about one face, and who answers them.
 *
 * An installed face is read through the scanned catalogue by its face ID. A Discover file is not
 * on this computer's font list, so Rust fetches and verifies it and answers by its artifact ID.
 * Either way the web view names the font by an opaque ID and gets back the same shapes, so the
 * inspector itself does not care which kind it is drawing.
 */

import type { FontFaceInspection } from '$lib/bindings/FontFaceInspection';
import type { FontGlyphOutline } from '$lib/bindings/FontGlyphOutline';
import type { FontGlyphVariationValue } from '$lib/bindings/FontGlyphVariationValue';
import type { FontParserJsonEvent } from '$lib/bindings/FontParserJsonEvent';
import {
	exportFontFaceParserJson,
	exportGoogleFontParserJson,
	inspectFontFace,
	inspectFontGlyphOutline,
	inspectGoogleFontFace,
	inspectGoogleFontGlyphOutline,
	prepareGoogleFontPreview,
	previewFontFace
} from '$lib/tauri/commands';

/** The face's own verified bytes, as the web view may load them: a synthetic name and a URL. */
export type FacePreview = { previewFamily: string; previewUrl: string };

export type GlyphOutlineQuery = {
	faceId: string;
	codepoint: number;
	variations: FontGlyphVariationValue[];
};

export type ParserExportQuery = { faceId: string; exportId: string };

export type FaceInspector = {
	previewFace(faceId: string): Promise<FacePreview>;
	inspectFace(faceId: string): Promise<FontFaceInspection>;
	inspectGlyphOutline(query: GlyphOutlineQuery): Promise<FontGlyphOutline>;
	exportParserJson(
		query: ParserExportQuery,
		onEvent: (event: FontParserJsonEvent) => void
	): Promise<void>;
};

export const installedFaceInspector: FaceInspector = {
	previewFace: (faceId) => previewFontFace(faceId),
	inspectFace: (faceId) => inspectFontFace(faceId),
	inspectGlyphOutline: (query) => inspectFontGlyphOutline(query),
	exportParserJson: (query, onEvent) => exportFontFaceParserJson(query, onEvent)
};

/**
 * Answers for Discover files. The first question about a file is what downloads it, and the
 * inspector asks several at once when a face is selected: draw it, read its tables. They are
 * lined up behind that first one, so a file is fetched once and the rest are answered from the
 * copy Rust then holds.
 */
export function createGoogleFaceInspector(): FaceInspector {
	const firstFetch = new Map<string, Promise<void>>();

	function afterFirstFetch<T>(artifactId: string, ask: () => Promise<T>): Promise<T> {
		const fetching = firstFetch.get(artifactId);
		if (fetching) return fetching.then(ask);

		const answer = ask();
		const settled = answer
			.then(
				() => undefined,
				() => undefined
			)
			.finally(() => {
				if (firstFetch.get(artifactId) === settled) firstFetch.delete(artifactId);
			});
		firstFetch.set(artifactId, settled);
		return answer;
	}

	return {
		previewFace: (faceId) =>
			afterFirstFetch(faceId, async () => {
				const preview = await prepareGoogleFontPreview(faceId);
				return { previewFamily: preview.fontFamily, previewUrl: preview.previewUrl };
			}),
		inspectFace: (faceId) => afterFirstFetch(faceId, () => inspectGoogleFontFace(faceId)),
		inspectGlyphOutline: ({ faceId, codepoint, variations }) =>
			afterFirstFetch(faceId, () =>
				inspectGoogleFontGlyphOutline({ artifactId: faceId, codepoint, variations })
			),
		exportParserJson: ({ faceId, exportId }, onEvent) =>
			afterFirstFetch(faceId, () =>
				exportGoogleFontParserJson({ artifactId: faceId, exportId }, onEvent)
			)
	};
}
