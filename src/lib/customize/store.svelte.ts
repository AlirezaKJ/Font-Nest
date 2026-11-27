import type { CustomizationSnapshot } from '$lib/bindings/CustomizationSnapshot';
import type { CustomizeOutcome } from '$lib/bindings/CustomizeOutcome';
import {
	customizationSnapshot,
	duplicateLayout,
	duplicateTheme,
	openCustomizationFolder,
	reloadCustomization,
	resetCustomization,
	setActiveLayout,
	setActiveTheme,
	setModEnabled
} from '$lib/tauri/commands';

import { fallbackSnapshot } from './fallback';
import { applyTheme } from './theme';

const isNative = () => typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

/**
 * The web view's copy of what Rust made of the customization folder. Rust owns every decision:
 * this holds the latest snapshot, applies its theme, and forwards the person's choices back.
 */
export class Customization {
	snapshot = $state<CustomizationSnapshot>(fallbackSnapshot());
	/** The last refusal, for the Settings screen to show next to the choice that caused it. */
	refused = $state<string[]>([]);
	busy = $state(false);
	readonly native = isNative();

	#unlisten: (() => void) | null = null;

	/** Loads the snapshot and applies its theme. On the desktop this runs before the window shows. */
	async load(): Promise<void> {
		if (!this.native) return;
		try {
			await this.#accept(await customizationSnapshot());
		} catch {
			// The shipped look stays; Settings says the folder is unavailable.
		}
	}

	/** Follows edits made in the customization folder while the app runs. */
	async listen(onChange: () => void): Promise<void> {
		if (!this.native || this.#unlisten) return;
		const { listen } = await import('@tauri-apps/api/event');
		this.#unlisten = await listen('customization-changed', () => {
			void customizationSnapshot()
				.then((snapshot) => this.#accept(snapshot))
				.then(onChange)
				.catch(() => undefined);
		});
	}

	dispose(): void {
		this.#unlisten?.();
		this.#unlisten = null;
	}

	/** A dark-only or light-only theme decides the appearance; otherwise the person does. */
	forcedAppearance = $derived<'light' | 'dark' | null>(
		this.snapshot.activeTheme.coverage === 'both' ? null : this.snapshot.activeTheme.coverage
	);

	setTheme = (id: string) => this.#run(() => setActiveTheme(id));
	setLayout = (id: string) => this.#run(() => setActiveLayout(id));
	duplicateTheme = (id: string) => this.#run(() => duplicateTheme(id));
	duplicateLayout = (id: string) => this.#run(() => duplicateLayout(id));
	reset = () => this.#run(() => resetCustomization());
	reload = () => this.#run(() => reloadCustomization());
	setModEnabled = (name: string, enabled: boolean) =>
		this.#run(() => setModEnabled(name, enabled));
	openFolder = () => (this.native ? openCustomizationFolder() : Promise.resolve());

	/** The theme or layout after (or before) the active one, wrapping around. */
	cycle(kind: 'theme' | 'layout', step: 1 | -1): Promise<CustomizeOutcome | null> {
		const list = kind === 'theme' ? this.snapshot.themes : this.snapshot.layouts;
		const active =
			kind === 'theme' ? this.snapshot.activeTheme.id : this.snapshot.activeLayout.id;
		if (list.length < 2) return Promise.resolve(null);
		const index = Math.max(
			0,
			list.findIndex((entry) => entry.id === active)
		);
		const next = list[(index + step + list.length) % list.length];
		return kind === 'theme' ? this.setTheme(next.id) : this.setLayout(next.id);
	}

	async #run(action: () => Promise<CustomizeOutcome>): Promise<CustomizeOutcome | null> {
		if (!this.native) return null;
		this.busy = true;
		try {
			const outcome = await action();
			this.refused = outcome.refused;
			await this.#accept(outcome.snapshot);
			return outcome;
		} finally {
			this.busy = false;
		}
	}

	async #accept(snapshot: CustomizationSnapshot): Promise<void> {
		this.snapshot = snapshot;
		await applyTheme(snapshot.activeTheme);
	}
}
