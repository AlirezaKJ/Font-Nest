<script lang="ts">
	import type { Snippet } from 'svelte';

	import type { LayoutNode } from '$lib/bindings/LayoutNode';

	import LayoutNodeView from './LayoutNodeView.svelte';

	type Axis = 'row' | 'column' | 'stack';

	let {
		node,
		axis = 'row',
		navigation,
		view,
		panel,
		labelFor
	}: {
		node: LayoutNode;
		/** The direction of the container this node sits in. */
		axis?: Axis;
		navigation: Snippet;
		view: Snippet;
		panel: Snippet<[string]>;
		/** A stack tab's label for a child. */
		labelFor: (child: LayoutNode) => string;
	} = $props();

	let chosenTab = $state<string | null>(null);

	// Sizes come from Rust as whole pixels and bounded weights; this only turns them into flex.
	let sizing = $derived.by(() => {
		const main = axis === 'column' ? 'height' : 'width';
		const parts: string[] = [];
		if (node.size.px !== null) parts.push(`flex: 0 0 ${node.size.px}px;`);
		else if (node.size.weight !== null) parts.push(`flex: ${node.size.weight} 1 0;`);
		else if (node.type === 'navigation')
			parts.push('flex: 0 0 var(--layout-navigation-width);');
		else parts.push('flex: 1 1 0;');
		if (node.min !== null) parts.push(`min-${main}: ${node.min}px;`);
		if (node.max !== null) parts.push(`max-${main}: ${node.max}px;`);
		return parts.join(' ');
	});

	let activeChild = $derived.by(() => {
		if (node.type !== 'stack') return null;
		const wanted = chosenTab ?? node.active;
		return node.children.find((child) => child.id === wanted) ?? node.children[0] ?? null;
	});

	function moveTab(event: KeyboardEvent) {
		if (node.type !== 'stack' || !activeChild) return;
		const step = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0;
		if (!step) return;
		event.preventDefault();
		const index = node.children.indexOf(activeChild);
		const next = node.children[(index + step + node.children.length) % node.children.length];
		chosenTab = next.id;
		const tablist = event.currentTarget as HTMLElement;
		requestAnimationFrame(() =>
			tablist.querySelector<HTMLButtonElement>(`[data-layout-tab="${next.id}"]`)?.focus()
		);
	}
</script>

{#if node.type === 'row' || node.type === 'column'}
	<div
		class="layout-box layout-{node.type}"
		data-layout-node={node.id}
		style={`${sizing} gap: ${node.gap}px; ${node.style}`}
	>
		{#each node.children as child (child.id)}
			<LayoutNodeView node={child} axis={node.type} {navigation} {view} {panel} {labelFor} />
		{/each}
	</div>
{:else if node.type === 'stack'}
	<div
		class="layout-box layout-stack"
		data-layout-node={node.id}
		style={`${sizing} ${node.style}`}
	>
		<!-- Tabs only when there is something to switch between; a lone panel carries its own title. -->
		{#if node.children.length > 1}
			<div class="stack-tabs" role="tablist" tabindex="-1" onkeydown={moveTab}>
				{#each node.children as child (child.id)}
					{@const selected = child === activeChild}
					<button
						type="button"
						role="tab"
						class="stack-tab"
						data-layout-tab={child.id}
						id={`tab-${node.id}-${child.id}`}
						aria-selected={selected}
						aria-controls={`panel-${node.id}`}
						tabindex={selected ? 0 : -1}
						onclick={() => (chosenTab = child.id)}
					>
						{labelFor(child)}
					</button>
				{/each}
			</div>
		{/if}
		<div
			class="stack-panel"
			role={node.children.length > 1 ? 'tabpanel' : undefined}
			id={`panel-${node.id}`}
			aria-labelledby={node.children.length > 1 && activeChild
				? `tab-${node.id}-${activeChild.id}`
				: undefined}
		>
			{#if activeChild}
				{#key activeChild.id}
					<LayoutNodeView
						node={activeChild}
						axis="stack"
						{navigation}
						{view}
						{panel}
						{labelFor}
					/>
				{/key}
			{/if}
		</div>
	</div>
{:else if node.type === 'navigation'}
	<div class="layout-box layout-leaf layout-navigation" style={`${sizing} ${node.style}`}>
		{@render navigation()}
	</div>
{:else if node.type === 'view'}
	<div class="layout-box layout-leaf layout-view" style={`${sizing} ${node.style}`}>
		{@render view()}
	</div>
{:else}
	<div class="layout-box layout-leaf layout-mod" style={`${sizing} ${node.style}`}>
		{@render panel(node.mod)}
	</div>
{/if}

<style>
	.layout-box {
		display: flex;
		min-width: 0;
		min-height: 0;
	}

	.layout-row {
		flex-direction: row;
	}

	.layout-column,
	.layout-stack {
		flex-direction: column;
	}

	.layout-leaf {
		position: relative;
		flex-direction: column;
	}

	/* The rail sets its own height and sticks; in a row it still fills the column's width. */
	.layout-navigation {
		flex-direction: row;
	}

	.layout-leaf > :global(*) {
		flex: 1 1 auto;
		min-width: 0;
		min-height: 0;
	}

	.stack-tabs {
		display: flex;
		flex: 0 0 auto;
		gap: 2px;
		min-height: 36px;
		padding: 0 var(--space-sm);
		overflow-x: auto;
		align-items: flex-end;
		border-bottom: 1px solid var(--color-border);
		scrollbar-width: none;
	}

	.stack-tab {
		position: relative;
		flex: 0 0 auto;
		height: 34px;
		padding: 0 var(--space-md);
		border: 0;
		border-radius: var(--radius-sm) var(--radius-sm) 0 0;
		color: var(--color-muted);
		background: transparent;
		font: inherit;
		font-size: var(--text-label);
		font-weight: 600;
		cursor: pointer;
		transition:
			color var(--motion-fast),
			background-color var(--motion-fast);
	}

	.stack-tab:hover {
		color: var(--color-text);
		background: var(--color-hover);
	}

	.stack-tab[aria-selected='true'] {
		color: var(--color-text);
	}

	/* The selected tab carries a rule under its label as well as brighter ink, so the
	   selection never rests on color alone. */
	.stack-tab[aria-selected='true']::after {
		position: absolute;
		right: var(--space-md);
		bottom: -1px;
		left: var(--space-md);
		height: 2px;
		border-radius: 1px;
		background: var(--color-accent);
		content: '';
	}

	.stack-tab:focus-visible {
		outline: 2px solid var(--color-focus);
		outline-offset: -2px;
	}

	.stack-panel {
		display: flex;
		flex: 1 1 auto;
		min-height: 0;
		flex-direction: column;
	}

	.stack-panel > :global(.layout-box) {
		flex: 1 1 auto !important;
	}
</style>
