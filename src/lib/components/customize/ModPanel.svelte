<script lang="ts">
	import type { ModContext } from '$lib/bindings/ModContext';
	import type { ModIntent } from '$lib/bindings/ModIntent';
	import type { ModRender } from '$lib/bindings/ModRender';
	import type { ModSummary } from '$lib/bindings/ModSummary';
	import { dispatchModEvent, renderMod } from '$lib/tauri/commands';

	import Icon from '../Icon.svelte';
	import ModNodeView, { type ModEmit } from './ModNodeView.svelte';

	let {
		name,
		summary,
		context,
		revision,
		previewText,
		familyName,
		onIntent,
		onOpenSettings
	}: {
		name: string;
		summary: ModSummary | undefined;
		context: ModContext;
		/** Changes whenever something the panel depends on changes: the catalogue, the theme, a reload. */
		revision: string;
		previewText: string;
		familyName: (id: string) => string | null;
		onIntent: (intent: ModIntent) => void;
		onOpenSettings: () => void;
	} = $props();

	let rendered = $state<ModRender | null>(null);
	let failed = $state<string | null>(null);
	let request = 0;

	let runnable = $derived(Boolean(summary?.enabled && summary.running));

	function take(result: ModRender, ticket: number) {
		if (ticket !== request) return;
		rendered = result;
		failed = result.problem;
		for (const intent of result.intents) onIntent(intent);
	}

	$effect(() => {
		// Read everything the panel depends on before the early return, so the effect tracks it.
		const snapshot = { ...context };
		void revision;
		if (!runnable) return;
		const ticket = ++request;
		renderMod(name, snapshot)
			.then((result) => take(result, ticket))
			.catch(() => {
				if (ticket === request) failed = 'The mod could not be reached.';
			});
	});

	const emit: ModEmit = (kind, nodeId, action, value) => {
		const ticket = ++request;
		dispatchModEvent(name, { kind, nodeId, action, value }, { ...context })
			.then((result) => take(result, ticket))
			.catch(() => {
				if (ticket === request) failed = 'The mod could not be reached.';
			});
	};
</script>

<div class="mod-host" role="region" aria-label={summary?.title ?? name}>
	{#if !summary}
		<div class="mod-state">
			<Icon name="alert" size={18} />
			<p>
				There is no mod called <strong>{name}</strong> in the customization folder. The layout
				that places it can be changed in Settings.
			</p>
		</div>
	{:else if !summary.enabled}
		<div class="mod-state">
			<Icon name="sparkle" size={18} />
			<p><strong>{summary.title}</strong> is installed but not enabled.</p>
			<button type="button" class="state-action" onclick={onOpenSettings}
				>Review in Settings</button
			>
		</div>
	{:else if !summary.running || (failed && !rendered?.tree)}
		<div class="mod-state problem" role="status">
			<Icon name="alert" size={18} />
			<p>
				<strong>{summary.title}</strong> stopped: {failed ??
					summary.problem ??
					'it could not load.'}
			</p>
			<button type="button" class="state-action" onclick={onOpenSettings}
				>Details in Settings</button
			>
		</div>
	{:else if rendered?.tree}
		<div class="mod-scroll">
			<ModNodeView
				node={rendered.tree}
				appearance={context.appearance}
				{previewText}
				{familyName}
				{emit}
			/>
		</div>
		{#if failed}
			<p class="mod-failure" role="status">
				<Icon name="alert" size={14} />
				<span>{failed}</span>
			</p>
		{/if}
	{:else}
		<div class="mod-state" aria-busy="true"><p>Loading {summary.title}…</p></div>
	{/if}
</div>

<style>
	.mod-host {
		display: flex;
		min-height: 0;
		flex-direction: column;
		color: var(--color-text);
		background: var(--color-panel);
	}

	.mod-scroll {
		flex: 1 1 auto;
		min-height: 0;
		padding: var(--space-lg);
		overflow: auto;
	}

	.mod-state {
		display: grid;
		justify-items: start;
		gap: var(--space-sm);
		padding: var(--space-lg);
		color: var(--color-muted);
		font-size: var(--text-body-sm);
		line-height: 1.5;
	}

	.mod-state p {
		margin: 0;
	}

	.mod-state strong {
		color: var(--color-text);
		font-weight: 600;
	}

	.mod-state.problem :global(svg) {
		color: var(--color-danger);
	}

	.state-action {
		height: 32px;
		padding: 0 var(--space-md);
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-text);
		background: var(--color-raised);
		font: inherit;
		font-size: var(--text-label);
		font-weight: 600;
		cursor: pointer;
	}

	.state-action:hover {
		background: var(--color-hover);
	}

	.state-action:focus-visible {
		outline: 2px solid var(--color-focus);
		outline-offset: 2px;
	}

	.mod-failure {
		display: flex;
		margin: 0;
		padding: var(--space-sm) var(--space-lg);
		align-items: center;
		gap: 6px;
		border-top: 1px solid var(--color-border);
		color: var(--color-muted);
		font-size: var(--text-label);
	}

	.mod-failure :global(svg) {
		flex: 0 0 auto;
		color: var(--color-danger);
	}
</style>
