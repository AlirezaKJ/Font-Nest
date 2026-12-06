import type { LedgerRebuildPlan } from '$lib/bindings/LedgerRebuildPlan';
import { ledgerRebuildPlan, rebuildLedger } from '$lib/tauri/commands';

import { rebuiltMessage } from './ledger-rebuild';

/**
 * Where a rebuild of the font ledger stands: not asked for, being worked out, in front of the
 * person to decide, or being carried out.
 */
export type RebuildPhase = 'idle' | 'checking' | 'reviewed' | 'rebuilding';

/** What a rebuild needs from the app around it. */
export interface LedgerRebuildHost {
	toast: (message: string, tone: 'success' | 'error') => void;
	/** Reads again whether fonts can be changed, and what FontNest has installed. */
	refreshStorage: () => Promise<void>;
	refreshCatalogue: () => Promise<void>;
}

/**
 * Rebuilding a damaged font ledger, in two steps on purpose.
 *
 * Nothing is rebuilt until the person has seen what the new ledger would list. Rust works that
 * out and names it, and the confirmation sends the name back, so what is carried out is what was
 * on screen. If the fonts changed in between, Rust refuses and the review starts again.
 */
export class LedgerRebuild {
	phase = $state<RebuildPhase>('idle');
	/** What a rebuild would record, while it is being reviewed or carried out. */
	plan = $state<LedgerRebuildPlan | null>(null);
	/** Why the last step did not happen. It stays until the next one is asked for. */
	problem = $state<string | null>(null);

	readonly #host: LedgerRebuildHost;

	constructor(host: LedgerRebuildHost) {
		this.#host = host;
	}

	/** Works out what a rebuild would record. Rebuilds nothing. */
	async review(): Promise<void> {
		if (this.phase !== 'idle') return;
		this.phase = 'checking';
		this.problem = null;
		try {
			this.plan = await ledgerRebuildPlan();
			this.phase = 'reviewed';
		} catch (error) {
			await this.#refused(error);
		}
	}

	/** Carries out the plan on screen. */
	async confirm(): Promise<void> {
		if (this.phase !== 'reviewed' || !this.plan) return;
		this.phase = 'rebuilding';
		this.problem = null;
		try {
			const report = await rebuildLedger(this.plan.planId);
			const { message, tone } = rebuiltMessage(report);
			this.#host.toast(message, tone);
			// Read before the review is put away, so the list is there by the time it shows.
			await this.#host.refreshStorage();
			this.#putAway();
			// Which fonts are FontNest's comes from the ledger, so the catalogue's labels changed.
			await this.#host.refreshCatalogue();
		} catch (error) {
			await this.#refused(error);
		}
	}

	/** Puts the review away without rebuilding. */
	dismiss(): void {
		if (this.phase !== 'reviewed') return;
		this.#putAway();
	}

	/** Forgets an old review and an old problem, for when Settings is opened afresh. */
	reset(): void {
		if (this.phase === 'checking' || this.phase === 'rebuilding') return;
		this.#putAway();
		this.problem = null;
	}

	#putAway(): void {
		this.plan = null;
		this.phase = 'idle';
	}

	async #refused(error: unknown): Promise<void> {
		const problem = errorMessage(error);
		this.#host.toast(problem, 'error');
		// A refusal is often news about the session: the ledger may have been rebuilt by another
		// FontNest, or turned out to be sound. Either way what Settings shows may be out of date.
		await this.#host.refreshStorage();
		this.#putAway();
		this.problem = problem;
	}
}

function errorMessage(error: unknown): string {
	if (typeof error === 'object' && error && 'message' in error) {
		return String(error.message);
	}
	return 'FontNest could not rebuild its font ledger. No font was changed.';
}
