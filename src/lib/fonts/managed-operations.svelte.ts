import { SvelteMap } from 'svelte/reactivity';

import type { ManagedFontSummary } from '$lib/bindings/ManagedFontSummary';
import type { QuarantinedFontSummary } from '$lib/bindings/QuarantinedFontSummary';
import { discardManagedFont, removeManagedFont, restoreManagedFont } from '$lib/tauri/commands';

import { formatBytes, refusalDetail } from './managed';
import { fontPlatform } from './platform.svelte';

/** What somebody asked for one managed font. */
export type ManagedAction = 'remove' | 'restore' | 'discard';

/** What an operation needs from the app around it. */
export interface ManagedOperationsHost {
	toast: (message: string, tone: 'success' | 'error') => void;
	refreshInventory: () => Promise<void>;
	refreshCatalogue: () => Promise<void>;
}

/** What one operation came to: a font that changed, or the reason it did not. */
type Outcome = { message: string; changedCatalogue: boolean } | { problem: string };

/**
 * The managed fonts with something happening to them.
 *
 * Any number can be asked for at once. Rust runs them one at a time, in the order they were asked
 * for, so there is nothing to wait for here: each font is busy from the click until its own answer
 * arrives, and the rest stay usable.
 */
export class ManagedOperations {
	/** What is happening to each busy font, by font ID. */
	readonly pending = new SvelteMap<string, ManagedAction>();
	/**
	 * Why the last thing asked for a font did not happen, by font ID. It stays beside the font,
	 * because with several operations in flight the next answer replaces the toast.
	 */
	readonly problems = new SvelteMap<string, string>();

	readonly #host: ManagedOperationsHost;
	#catalogueIsStale = false;

	constructor(host: ManagedOperationsHost) {
		this.#host = host;
	}

	/** Takes an installed font out of service and sets its file aside. */
	remove(font: ManagedFontSummary): Promise<void> {
		const name = font.displayName;
		return this.#run(font, 'remove', async () => {
			const report = await removeManagedFont(font.id);
			if (report.refused) {
				return { problem: refusalDetail(report.refused.reason, fontPlatform.platform) };
			}
			return {
				message: report.alreadyRemoved
					? `${name} was already removed.`
					: `${name} removed and set aside.`,
				changedCatalogue: true
			};
		});
	}

	/** Puts the set-aside copy somebody is looking at back into service. */
	restore(font: QuarantinedFontSummary): Promise<void> {
		const name = font.displayName;
		return this.#run(font, 'restore', async () => {
			const report = await restoreManagedFont(font.id, font.copyId);
			return {
				message: report.alreadyRestored
					? `${name} was already put back.`
					: `${name} put back.`,
				changedCatalogue: true
			};
		});
	}

	/** Deletes the set-aside copy somebody confirmed, for good. */
	discard(font: QuarantinedFontSummary): Promise<void> {
		const name = font.displayName;
		return this.#run(font, 'discard', async () => {
			const report = await discardManagedFont(font.id, font.copyId);
			return {
				message: report.alreadyDeleted
					? `${name} was already deleted.`
					: `${name} deleted for good. ${formatBytes(report.freedBytes)} freed.`,
				// A set-aside font is not in the catalogue, so deleting one changes nothing there.
				changedCatalogue: false
			};
		});
	}

	/** Puts old problems away, for when the list is opened afresh. */
	forgetProblems(): void {
		this.problems.clear();
	}

	async #run(
		font: { id: string; displayName: string },
		action: ManagedAction,
		work: () => Promise<Outcome>
	): Promise<void> {
		// One thing at a time for one font. A second click on it is the first click again.
		if (this.pending.has(font.id)) return;
		this.pending.set(font.id, action);
		this.problems.delete(font.id);
		try {
			const outcome = await work();
			if ('problem' in outcome) {
				this.#report(font, outcome.problem);
			} else {
				this.#host.toast(outcome.message, 'success');
				this.#catalogueIsStale ||= outcome.changedCatalogue;
			}
		} catch (error) {
			this.#report(font, errorMessage(error));
		}

		// However it ended, the list may be out of date: a refusal is often about a font that is
		// not where the list says it is. The font stays busy until the list has caught up, so its
		// button never offers what was just done.
		await this.#host.refreshInventory();
		this.pending.delete(font.id);

		// The catalogue is read once for a run of operations rather than once for each of them.
		if (this.pending.size === 0 && this.#catalogueIsStale) {
			this.#catalogueIsStale = false;
			await this.#host.refreshCatalogue();
		}
	}

	#report(font: { id: string; displayName: string }, problem: string): void {
		this.problems.set(font.id, problem);
		this.#host.toast(`${font.displayName}: ${problem}`, 'error');
	}
}

function errorMessage(error: unknown): string {
	if (typeof error === 'object' && error && 'message' in error) {
		return String(error.message);
	}
	return 'FontNest could not finish that. Try again.';
}
