import { SvelteMap, SvelteSet } from 'svelte/reactivity';

import { KeyedTaskQueue } from '$lib/discover/preview-queue';
import { activateLocalFontPreview, releaseLocalFontPreview } from '$lib/fonts/local-fonts';

import { faceFontDescriptors, type InspectedFace } from './family';
import type { FacePreview } from './inspectors';

/** Files fetched at once. A family can ship eighteen cuts; the page asks for them as they show. */
const LOAD_CONCURRENCY = 3;

type Activate = typeof activateLocalFontPreview;
type Release = typeof releaseLocalFontPreview;

/**
 * The fonts a catalogue family's page is drawn in.
 *
 * Nothing about a Discover family is installed, so the web view cannot ask for it by family
 * name. Each file is loaded on its own, under the synthetic name Rust gave its verified bytes,
 * and only when some part of the page is about to draw it. `family` is reactive: a surface that
 * reads it redraws when its file arrives.
 *
 * Every load takes a hold on the face in the document, and `dispose` gives them all back, so a
 * closed preview does not leave the window carrying every cut it showed.
 */
export class FaceFonts {
	readonly #preview: (faceId: string) => Promise<FacePreview>;
	readonly #activate: Activate;
	readonly #release: Release;
	readonly #loaded = new SvelteMap<string, string>();
	readonly #failed = new SvelteSet<string>();
	// Deliberately a plain Set, not a SvelteSet: `request` is called from effects, and it reads
	// this and then writes to it. A reactive set would make each of those effects depend on its
	// own write and run again. Nothing draws from it.
	// eslint-disable-next-line svelte/prefer-svelte-reactivity
	readonly #requested = new Set<string>();
	readonly #queue = new KeyedTaskQueue<void>(LOAD_CONCURRENCY);
	#disposed = false;

	constructor(
		preview: (faceId: string) => Promise<FacePreview>,
		activate: Activate = activateLocalFontPreview,
		release: Release = releaseLocalFontPreview
	) {
		this.#preview = preview;
		this.#activate = activate;
		this.#release = release;
	}

	/** The name a face is loaded under, or `null` until it has loaded. */
	family(faceId: string): string | null {
		return this.#loaded.get(faceId) ?? null;
	}

	/** True once a face was asked for and could not be fetched, verified or loaded. */
	failed(faceId: string): boolean {
		return this.#failed.has(faceId);
	}

	/** Asks for a face. Asking again while it loads, or once it has, does nothing. */
	request(face: InspectedFace): void {
		if (this.#disposed || this.#requested.has(face.id)) return;
		this.#requested.add(face.id);
		void this.#queue
			.enqueue(face.id, async () => {
				if (this.#disposed) return;
				const preview = await this.#preview(face.id);
				if (this.#disposed) return;
				await this.#activate(preview, faceFontDescriptors(face));
				// The page may have closed while the bytes loaded. Hand the hold straight back.
				if (this.#disposed) {
					this.#release(preview.previewFamily);
					return;
				}
				this.#loaded.set(face.id, preview.previewFamily);
			})
			.catch((error: unknown) => {
				if (this.#disposed) return;
				// The surface says the preview is unavailable and stays calm about it. The reason
				// goes to the console, where someone looking for it will find it.
				console.error(`FontNest could not load ${face.styleName} for preview.`, error);
				this.#failed.add(face.id);
			});
	}

	/** Gives back every face this page loaded. Loads still running hand theirs back as they land. */
	dispose(): void {
		if (this.#disposed) return;
		this.#disposed = true;
		for (const family of this.#loaded.values()) this.#release(family);
		this.#loaded.clear();
		this.#failed.clear();
	}
}
