import type { FontPlatform } from '$lib/bindings/FontPlatform';

import { isFontPlatform, platformCopy, type PlatformCopy } from './platform';

/**
 * Which operating system this build installs fonts on, as the backend reported it.
 *
 * Only Rust knows, and it says so with the managed storage status. Until that arrives, and on
 * the browser-only development page where it never does, the wording is the Windows wording
 * FontNest has always had.
 */
class CurrentFontPlatform {
	#platform = $state<FontPlatform>('windows');

	get platform(): FontPlatform {
		return this.#platform;
	}

	get copy(): PlatformCopy {
		return platformCopy(this.#platform);
	}

	/**
	 * Takes the answer from any status the backend sent. It is the same in every one. A status
	 * without a system this build knows changes nothing, so the wording can never go missing.
	 */
	note(status: { platform: FontPlatform }): void {
		if (isFontPlatform(status.platform)) this.#platform = status.platform;
	}
}

export const fontPlatform = new CurrentFontPlatform();
