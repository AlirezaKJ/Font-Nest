<script lang="ts" module>
	import type { IconName } from '../Icon.svelte';

	export type PaletteItem = {
		id: string;
		title: string;
		/** Where the entry comes from, read after the title: "Go to", "Theme", a mod's name. */
		source: string;
		hint?: string | null;
		icon?: IconName;
		run: () => void;
	};
</script>

<script lang="ts">
	import { tick } from 'svelte';

	import Icon from '../Icon.svelte';

	let {
		items,
		families,
		onOpenFamily,
		onClose
	}: {
		items: PaletteItem[];
		families: { id: string; name: string }[];
		onOpenFamily: (id: string) => void;
		onClose: () => void;
	} = $props();

	const MAX_FAMILIES = 6;

	let query = $state('');
	let activeIndex = $state(0);
	let input = $state<HTMLInputElement>();
	let list = $state<HTMLUListElement>();
	const returnFocus = document.activeElement as HTMLElement | null;

	let results = $derived.by(() => {
		const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
		const matches = (text: string) => words.every((word) => text.toLowerCase().includes(word));
		const commands = words.length
			? items.filter((item) => matches(`${item.title} ${item.source}`))
			: items;
		const found: PaletteItem[] =
			words.length && query.trim().length >= 2
				? families
						.filter((family) => matches(family.name))
						.slice(0, MAX_FAMILIES)
						.map((family) => ({
							id: `family:${family.id}`,
							title: family.name,
							source: 'Preview family',
							icon: 'font',
							run: () => onOpenFamily(family.id)
						}))
				: [];
		return [...found, ...commands];
	});

	$effect(() => {
		void query;
		activeIndex = 0;
	});

	$effect(() => {
		void tick().then(() => input?.focus());
		return () => returnFocus?.focus?.();
	});

	function choose(item: PaletteItem | undefined) {
		if (!item) return;
		onClose();
		// Let the palette close before the command moves focus somewhere else.
		requestAnimationFrame(() => item.run());
	}

	async function move(step: number) {
		if (!results.length) return;
		activeIndex = (activeIndex + step + results.length) % results.length;
		await tick();
		list?.querySelector<HTMLElement>(`[data-palette-index="${activeIndex}"]`)?.scrollIntoView({
			block: 'nearest'
		});
	}

	function keydown(event: KeyboardEvent) {
		if (event.key === 'ArrowDown') {
			event.preventDefault();
			void move(1);
		} else if (event.key === 'ArrowUp') {
			event.preventDefault();
			void move(-1);
		} else if (event.key === 'Enter') {
			event.preventDefault();
			choose(results[activeIndex]);
		} else if (event.key === 'Escape') {
			event.preventDefault();
			event.stopPropagation();
			onClose();
		} else if (event.key === 'Tab') {
			// The list is driven from the input; focus has nowhere else to go inside the dialog.
			event.preventDefault();
		}
	}
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="palette-backdrop" onclick={onClose}></div>
<div class="palette" role="dialog" aria-modal="true" aria-label="Command palette">
	<div class="palette-search">
		<Icon name="search" size={16} />
		<input
			bind:this={input}
			bind:value={query}
			type="text"
			role="combobox"
			aria-expanded="true"
			aria-controls="palette-results"
			aria-activedescendant={results.length ? `palette-option-${activeIndex}` : undefined}
			aria-autocomplete="list"
			placeholder="Type a command or a family name"
			spellcheck="false"
			autocomplete="off"
			onkeydown={keydown}
		/>
	</div>
	{#if results.length}
		<ul bind:this={list} id="palette-results" class="palette-results" role="listbox">
			{#each results as item, index (item.id)}
				<!-- svelte-ignore a11y_click_events_have_key_events -->
				<li
					id={`palette-option-${index}`}
					role="option"
					class="palette-option"
					aria-selected={index === activeIndex}
					data-palette-index={index}
					onclick={() => choose(item)}
					onpointermove={() => (activeIndex = index)}
				>
					<span class="option-icon" aria-hidden="true">
						{#if item.icon}<Icon name={item.icon} size={15} />{/if}
					</span>
					<span class="option-title">{item.title}</span>
					<span class="option-source">{item.source}</span>
					{#if item.hint}<kbd>{item.hint}</kbd>{/if}
				</li>
			{/each}
		</ul>
	{:else}
		<p class="palette-empty">Nothing matches “{query.trim()}”.</p>
	{/if}
</div>

<style>
	.palette-backdrop {
		position: fixed;
		inset: 0;
		z-index: var(--z-modal-backdrop);
		background: rgb(0 0 0 / 18%);
	}

	.palette {
		position: fixed;
		top: max(48px, 12vh);
		left: 50%;
		z-index: var(--z-modal);
		display: flex;
		width: min(560px, calc(100vw - 32px));
		max-height: min(480px, calc(100dvh - 96px));
		flex-direction: column;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-lg);
		background: var(--color-raised);
		box-shadow: var(--shadow-floating);
		overflow: hidden;
		transform: translateX(-50%);
		animation: palette-in var(--motion-fast);
	}

	.palette-search {
		display: flex;
		flex: 0 0 auto;
		height: 48px;
		padding: 0 var(--space-lg);
		align-items: center;
		gap: var(--space-md);
		border-bottom: 1px solid var(--color-border);
		color: var(--color-muted);
	}

	.palette-search input {
		flex: 1 1 auto;
		min-width: 0;
		height: 100%;
		border: 0;
		outline: none;
		color: var(--color-text);
		background: transparent;
		font: inherit;
		font-size: var(--text-body);
	}

	.palette-search input::placeholder {
		color: var(--color-muted);
	}

	.palette-results {
		margin: 0;
		padding: var(--space-xs);
		overflow-y: auto;
		list-style: none;
	}

	.palette-option {
		display: grid;
		grid-template-columns: 20px minmax(0, 1fr) auto auto;
		min-height: 36px;
		padding: 0 var(--space-sm);
		align-items: center;
		gap: var(--space-sm);
		border-radius: var(--radius-md);
		color: var(--color-text);
		font-size: var(--text-body-sm);
		cursor: pointer;
	}

	.palette-option[aria-selected='true'] {
		background: var(--color-selected);
	}

	.option-icon {
		display: inline-flex;
		color: var(--color-muted);
	}

	.option-title {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.option-source {
		color: var(--color-muted);
		font-size: var(--text-label);
		white-space: nowrap;
	}

	kbd {
		padding: 2px 6px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-xs);
		color: var(--color-muted);
		background: var(--color-panel);
		font: inherit;
		font-size: var(--text-micro);
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
	}

	.palette-empty {
		margin: 0;
		padding: var(--space-lg);
		color: var(--color-muted);
		font-size: var(--text-body-sm);
	}

	@keyframes palette-in {
		from {
			opacity: 0;
			transform: translate(-50%, -4px);
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.palette {
			animation: none;
		}
	}
</style>
