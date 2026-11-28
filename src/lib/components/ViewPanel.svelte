<script lang="ts" module>
	import type { IconName } from './Icon.svelte';

	/** One button on the collapsed rail: a direct action, or a way into one part of the panel. */
	export type PanelRailItem = {
		key: string;
		icon: IconName;
		label: string;
		/** Drawn over the icon, such as how many filters are on. Zero draws nothing. */
		count?: number;
		/** Opens the panel at the element rendered with this `data-panel-section` value. */
		section?: string;
		/** Runs instead of opening the panel. */
		onSelect?: () => void;
		/** A rule above the item, which sets the view's actions apart from its controls. */
		divided?: boolean;
	};
</script>

<script lang="ts">
	import { tick, type Snippet } from 'svelte';

	import Icon from './Icon.svelte';

	let {
		id,
		label,
		collapsed,
		railItems,
		onToggle,
		children,
		footer
	}: {
		id: string;
		/** Names the rail for assistive technology once the panel's own headings are hidden. */
		label: string;
		collapsed: boolean;
		railItems: PanelRailItem[];
		onToggle: () => void;
		children: Snippet;
		/** Pinned under the scrolling part, for the one action that should never scroll away. */
		footer?: Snippet;
	} = $props();

	// The same reasoning as the left sidebar's rail: below this the list and an open panel cannot
	// share the window, so the panel stays a rail and, when asked, opens over the list instead of
	// squeezing it. The remembered collapse state is left alone for when the window grows again.
	const OVERLAY_QUERY = '(max-width: 999px)';
	let narrow = $state(false);
	let overlayOpen = $state(false);
	let panelElement = $state<HTMLElement>();
	let bodyElement = $state<HTMLElement>();
	let returnFocus: HTMLElement | null = null;

	$effect(() => {
		const query = window.matchMedia(OVERLAY_QUERY);
		narrow = query.matches;
		const handleChange = (event: MediaQueryListEvent) => {
			narrow = event.matches;
			overlayOpen = false;
		};
		query.addEventListener('change', handleChange);
		return () => query.removeEventListener('change', handleChange);
	});

	let rail = $derived(collapsed || narrow);
	let open = $derived(narrow ? overlayOpen : !collapsed);
	let floating = $derived(narrow && overlayOpen);

	// An open overlay closes when the person goes back to the list, the same as a menu would.
	$effect(() => {
		if (!floating) return;
		const handlePointerDown = (event: PointerEvent) => {
			const target = event.target as Node | null;
			if (target && panelElement?.contains(target)) return;
			// A filter's option list is a popover in the top layer, but it still lives in the
			// panel's markup, so contains() above already lets it through.
			closeOverlay(false);
		};
		window.addEventListener('pointerdown', handlePointerDown, true);
		return () => window.removeEventListener('pointerdown', handlePointerDown, true);
	});

	function closeOverlay(restoreFocus: boolean) {
		overlayOpen = false;
		if (restoreFocus) returnFocus?.focus();
		returnFocus = null;
	}

	/** Opens the panel, then puts the cursor on the first control of the part that was asked for. */
	async function reveal(section: string, from: HTMLElement) {
		if (narrow) {
			returnFocus = from;
			overlayOpen = true;
		} else if (collapsed) {
			onToggle();
		}
		await tick();
		const target = bodyElement?.querySelector<HTMLElement>(`[data-panel-section="${section}"]`);
		if (!target) return;
		target.scrollIntoView?.({ block: 'nearest' });
		// The part's own controls come first, ahead of a heading's Clear or the like.
		const control =
			target.querySelector<HTMLElement>(
				'[data-panel-focus] button, [data-panel-focus] input'
			) ?? target.querySelector<HTMLElement>('button, input');
		control?.focus();
	}

	function selectRailItem(item: PanelRailItem, event: MouseEvent) {
		if (item.onSelect) item.onSelect();
		else if (item.section) void reveal(item.section, event.currentTarget as HTMLElement);
	}

	function handleKeydown(event: KeyboardEvent) {
		// A filter menu closes itself on Escape and says so; only a bare Escape closes the overlay,
		// and it must not also reach the window, where Escape clears the search.
		if (event.key !== 'Escape' || event.defaultPrevented || !floating) return;
		event.preventDefault();
		closeOverlay(true);
	}

	function handleFocusOut(event: FocusEvent) {
		if (!floating) return;
		const next = event.relatedTarget as Node | null;
		if (next && !panelElement?.contains(next)) closeOverlay(false);
	}

	// Listened for on the panel rather than declared on it: the header is not a control itself,
	// it only hears Escape and focus leaving from the controls inside it.
	$effect(() => {
		const panel = panelElement;
		if (!panel) return;
		panel.addEventListener('keydown', handleKeydown);
		panel.addEventListener('focusout', handleFocusOut);
		return () => {
			panel.removeEventListener('keydown', handleKeydown);
			panel.removeEventListener('focusout', handleFocusOut);
		};
	});

	function railLabel(item: PanelRailItem): string {
		return item.count ? `${item.label} (${item.count} on)` : item.label;
	}
</script>

<header bind:this={panelElement} class="view-panel" class:rail class:narrow class:floating>
	{#if rail}
		<div class="panel-rail" role="group" aria-label={label}>
			{#each railItems as item (item.key)}
				{#if item.divided}<span class="rail-divider" aria-hidden="true"></span>{/if}
				<button
					type="button"
					class="rail-button"
					aria-label={railLabel(item)}
					aria-controls={item.section ? `${id}-body` : undefined}
					aria-expanded={item.section ? open : undefined}
					title={item.label}
					onclick={(event) => selectRailItem(item, event)}
				>
					<Icon name={item.icon} size={17} />
					{#if item.count}<span class="rail-count" aria-hidden="true">{item.count}</span
						>{/if}
				</button>
			{/each}
		</div>
	{/if}

	<!-- Kept in the document while folded so a control keeps its state and its labels; hidden
	     takes it out of the tab order and the accessibility tree until it opens again. -->
	<div bind:this={bodyElement} id={`${id}-body`} class="panel-body" hidden={!open}>
		<div class="panel-scroll">
			{@render children()}
		</div>
		{#if footer}
			<div class="panel-footer">{@render footer()}</div>
		{/if}
		{#if floating}
			<button
				type="button"
				class="overlay-close"
				aria-label="Close controls"
				title="Close controls"
				onclick={() => closeOverlay(true)}
			>
				<Icon name="close" size={15} />
			</button>
		{/if}
	</div>

	<div class="panel-edge-zone">
		<button
			type="button"
			class="panel-toggle"
			aria-label={collapsed ? 'Expand controls panel' : 'Collapse controls panel'}
			aria-controls={`${id}-body`}
			aria-expanded={!collapsed}
			title={collapsed ? 'Expand controls panel' : 'Collapse controls panel'}
			onclick={onToggle}
		>
			<span class:collapsed class="toggle-icon"><Icon name="chevron" size={14} /></span>
		</button>
	</div>
</header>

<style>
	/* First in the document, so the title and the controls come before thousands of rows in the
	   reading and tab order, as the toolbar above the list did; drawn on the right. */
	.view-panel {
		position: relative;
		z-index: var(--z-sticky);
		order: 2;
		display: flex;
		width: 272px;
		min-width: 0;
		height: 100%;
		min-height: 0;
		flex: none;
		flex-direction: column;
		border-left: 1px solid var(--color-border);
		background: var(--color-panel);
		transition: width var(--motion-standard);
	}

	.view-panel.rail {
		width: 56px;
	}

	.panel-body {
		display: flex;
		min-width: 0;
		min-height: 0;
		flex: 1 1 auto;
		flex-direction: column;
	}

	.panel-body[hidden] {
		display: none;
	}

	.panel-scroll {
		min-height: 0;
		flex: 1 1 auto;
		overflow-x: hidden;
		overflow-y: auto;
	}

	.panel-footer {
		flex: none;
		padding: 10px 16px 12px;
		border-top: 1px solid var(--color-border);
	}

	/* A narrow window: the rail stays in the row and the open panel floats over the list. */
	.view-panel.floating .panel-body {
		position: absolute;
		top: 0;
		right: 0;
		bottom: 0;
		width: min(288px, calc(100vw - 120px));
		border-left: 1px solid var(--color-border);
		background: var(--color-panel);
		box-shadow: var(--shadow-floating);
		animation: overlay-in var(--motion-standard);
	}

	.overlay-close {
		position: absolute;
		top: 12px;
		right: 12px;
		display: grid;
		width: 30px;
		height: 30px;
		place-items: center;
		padding: 0;
		border: 0;
		border-radius: var(--radius-sm);
		color: var(--color-muted);
		background: transparent;
		cursor: pointer;
		transition:
			color var(--motion-fast),
			background var(--motion-fast);
	}

	.overlay-close:hover {
		color: var(--color-text);
		background: var(--color-hover);
	}

	@keyframes overlay-in {
		from {
			opacity: 0;
			transform: translateX(12px);
		}
	}

	/* Rail */
	.panel-rail {
		display: grid;
		align-content: start;
		justify-items: center;
		gap: 3px;
		padding: 16px 8px;
	}

	.rail-divider {
		width: 24px;
		height: 1px;
		margin: 6px 0;
		background: var(--color-border);
	}

	.rail-button {
		position: relative;
		display: grid;
		width: 38px;
		height: 38px;
		place-items: center;
		padding: 0;
		border: 0;
		border-radius: var(--radius-md);
		color: var(--color-muted);
		background: transparent;
		cursor: pointer;
		transition:
			color var(--motion-fast),
			background var(--motion-fast),
			transform var(--motion-fast);
	}

	.rail-button:hover {
		color: var(--color-text);
		background: var(--color-hover);
	}

	.rail-button:active {
		transform: translateY(1px);
	}

	.rail-count {
		position: absolute;
		top: 3px;
		right: 2px;
		display: grid;
		min-width: 16px;
		height: 16px;
		place-items: center;
		padding: 0 4px;
		border: 1.5px solid var(--color-panel);
		border-radius: var(--radius-shell);
		color: var(--color-accent-ink);
		background: var(--color-accent);
		font-size: 0.625rem;
		font-weight: 700;
		font-variant-numeric: tabular-nums;
		line-height: 1;
	}

	/* Edge handle, the mirror of the left sidebar's: it sits on the panel's inner edge and shows
	   itself while the panel is hovered or holds focus. Only the button takes the pointer, so the
	   list's scrollbar beside it stays grabbable. */
	.panel-edge-zone {
		position: absolute;
		top: 0;
		left: 0;
		z-index: 1;
		width: 0;
		height: 100%;
		pointer-events: none;
	}

	.panel-toggle {
		position: absolute;
		top: 50%;
		left: 0;
		display: grid;
		width: 26px;
		height: 38px;
		place-items: center;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-shell);
		color: var(--color-muted);
		background: var(--color-panel);
		box-shadow: 0 4px 16px color-mix(in srgb, var(--color-bg) 72%, transparent);
		cursor: pointer;
		opacity: 0;
		pointer-events: none;
		transform: translate(-50%, -50%) scale(0.9);
		transition:
			opacity var(--motion-fast),
			color var(--motion-fast),
			background var(--motion-fast),
			border-color var(--motion-fast),
			transform var(--motion-fast);
	}

	.view-panel:hover .panel-toggle,
	.view-panel:focus-within .panel-toggle,
	.panel-toggle:focus-visible {
		opacity: 1;
		pointer-events: auto;
		transform: translate(-50%, -50%) scale(1);
	}

	.panel-toggle:hover {
		border-color: var(--color-subtle);
		color: var(--color-text);
		background: var(--color-control);
	}

	.panel-toggle:active {
		transform: translate(-50%, -50%) scale(0.94);
	}

	/* Open, the chevron points the way the panel folds: out to the right edge. */
	.toggle-icon {
		display: flex;
		transition: transform var(--motion-standard);
	}

	.toggle-icon.collapsed {
		transform: rotate(180deg);
	}

	/* The rail is the only shape a narrow window gets, so there is nothing to toggle. */
	.narrow .panel-edge-zone {
		display: none;
	}

	@media (prefers-reduced-motion: reduce) {
		.view-panel,
		.rail-button,
		.toggle-icon,
		.overlay-close {
			transition: none;
		}

		.view-panel.floating .panel-body {
			animation: none;
		}
	}
</style>
