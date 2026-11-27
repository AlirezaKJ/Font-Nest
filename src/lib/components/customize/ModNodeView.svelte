<script lang="ts" module>
	import type { ModEventKind } from '$lib/bindings/ModEventKind';

	export type ModEmit = (
		kind: ModEventKind,
		nodeId: string,
		action: string,
		value: string | boolean | null
	) => void;
</script>

<script lang="ts">
	import type { ModColor } from '$lib/bindings/ModColor';
	import type { ModNode } from '$lib/bindings/ModNode';
	import { safeFontStack } from '$lib/library/specimen';

	import Icon, { type IconName } from '../Icon.svelte';
	import ModNodeView from './ModNodeView.svelte';

	let {
		node,
		appearance,
		previewText,
		familyName,
		emit
	}: {
		node: ModNode;
		appearance: 'light' | 'dark';
		previewText: string;
		familyName: (id: string) => string | null;
		emit: ModEmit;
	} = $props();

	const paint = (color: ModColor | null) => (color ? color[appearance] : null);

	function boxStyle(style: {
		gap: number | null;
		padding: number | null;
		radius: number | null;
		background: ModColor | null;
		border: ModColor | null;
		align: string | null;
		justify: string | null;
	}): string {
		const parts: string[] = [];
		if (style.gap !== null) parts.push(`gap: ${style.gap}px`);
		if (style.padding !== null) parts.push(`padding: ${style.padding}px`);
		if (style.radius !== null) parts.push(`border-radius: ${style.radius}px`);
		const background = paint(style.background);
		if (background) parts.push(`background: ${background}`);
		const border = paint(style.border);
		if (border) parts.push(`border: 1px solid ${border}`);
		const flex = (value: string | null) =>
			value === 'between'
				? 'space-between'
				: value === 'start'
					? 'flex-start'
					: value === 'end'
						? 'flex-end'
						: value;
		if (style.align) parts.push(`align-items: ${flex(style.align)}`);
		if (style.justify) parts.push(`justify-content: ${flex(style.justify)}`);
		return parts.join('; ');
	}

	// A field keeps its own text while someone is typing in it: the panel re-renders after each
	// change, and a slow round trip must never move the caret or drop a keystroke.
	let draft = $state('');
	let editing = $state(false);
	let inputTimer: ReturnType<typeof setTimeout> | undefined;
	$effect(() => {
		if (node.type === 'field' && !editing) draft = node.value;
	});

	function typed(value: string) {
		draft = value;
		if (node.type !== 'field' || !node.onInput) return;
		const { id, onInput } = node;
		clearTimeout(inputTimer);
		inputTimer = setTimeout(() => emit('input', id, onInput, value), 120);
	}

	function submitted(event: KeyboardEvent) {
		if (node.type !== 'field' || !node.onSubmit || node.multiline || event.key !== 'Enter')
			return;
		event.preventDefault();
		clearTimeout(inputTimer);
		emit('submit', node.id, node.onSubmit, draft);
	}
</script>

{#if typeof node === 'string'}
	<p class="mod-text">{node}</p>
{:else if node.type === 'panel'}
	<section class="mod-panel" style={boxStyle(node)}>
		{#if node.title || node.subtitle}
			<header class="mod-panel-head">
				{#if node.title}<h3>{node.title}</h3>{/if}
				{#if node.subtitle}<p>{node.subtitle}</p>{/if}
			</header>
		{/if}
		{#each node.children as child, index (index)}
			<ModNodeView node={child} {appearance} {previewText} {familyName} {emit} />
		{/each}
	</section>
{:else if node.type === 'column'}
	<div class="mod-column" style={boxStyle(node)}>
		{#each node.children as child, index (index)}
			<ModNodeView node={child} {appearance} {previewText} {familyName} {emit} />
		{/each}
	</div>
{:else if node.type === 'row'}
	{#if node.onClick && node.id}
		{@const id = node.id}
		{@const action = node.onClick}
		<button
			type="button"
			class="mod-row interactive"
			class:selected={node.selected}
			aria-pressed={node.selected || undefined}
			style={boxStyle(node)}
			onclick={() => emit('click', id, action, null)}
		>
			{#each node.children as child, index (index)}
				<ModNodeView node={child} {appearance} {previewText} {familyName} {emit} />
			{/each}
		</button>
	{:else}
		<div class="mod-row" class:selected={node.selected} style={boxStyle(node)}>
			{#each node.children as child, index (index)}
				<ModNodeView node={child} {appearance} {previewText} {familyName} {emit} />
			{/each}
		</div>
	{/if}
{:else if node.type === 'list'}
	<ul class="mod-list" aria-label={node.label ?? undefined}>
		{#each node.children as child, index (index)}
			<li><ModNodeView node={child} {appearance} {previewText} {familyName} {emit} /></li>
		{/each}
	</ul>
{:else if node.type === 'text'}
	<p
		class="mod-text size-{node.size}"
		class:mono={node.mono}
		class:truncate={node.truncate}
		style:color={paint(node.color)}
		style:font-weight={node.weight}
	>
		{node.text}
	</p>
{:else if node.type === 'button'}
	{@const id = node.id}
	{@const action = node.onClick}
	<button
		type="button"
		class="mod-button {node.variant}"
		disabled={node.disabled}
		onclick={() => emit('click', id, action, null)}
	>
		{#if node.icon}<Icon name={node.icon as IconName} size={15} />{/if}
		<span>{node.label}</span>
	</button>
{:else if node.type === 'chip'}
	{#if node.onClick && node.id}
		{@const id = node.id}
		{@const action = node.onClick}
		<button
			type="button"
			class="mod-chip"
			aria-pressed={node.selected}
			onclick={() => emit('click', id, action, null)}
		>
			{#if node.selected}<Icon name="check" size={13} />{/if}
			{node.label}
		</button>
	{:else}
		<span class="mod-chip static">{node.label}</span>
	{/if}
{:else if node.type === 'toggle'}
	{@const id = node.id}
	{@const action = node.onChange}
	<label class="mod-toggle">
		<input
			type="checkbox"
			role="switch"
			checked={node.checked}
			onchange={(event) => emit('change', id, action, event.currentTarget.checked)}
		/>
		<span class="switch" aria-hidden="true"></span>
		<span>{node.label}</span>
	</label>
{:else if node.type === 'field'}
	<label class="mod-field">
		<span class="mod-field-label">{node.label}</span>
		{#if node.multiline}
			<textarea
				rows="4"
				value={draft}
				placeholder={node.placeholder ?? undefined}
				onfocus={() => (editing = true)}
				onblur={() => (editing = false)}
				oninput={(event) => typed(event.currentTarget.value)}></textarea>
		{:else}
			<input
				type="text"
				value={draft}
				placeholder={node.placeholder ?? undefined}
				onfocus={() => (editing = true)}
				onblur={() => (editing = false)}
				oninput={(event) => typed(event.currentTarget.value)}
				onkeydown={submitted}
			/>
		{/if}
	</label>
{:else if node.type === 'specimen'}
	{@const name = familyName(node.family)}
	{#if name}
		<p
			class="mod-specimen"
			style={`font-family: ${safeFontStack(name)}; font-size: ${node.size}px; font-weight: ${node.weight ?? 400}; font-style: ${node.italic ? 'italic' : 'normal'};`}
		>
			{node.text ?? (previewText.trim() || name)}
		</p>
	{:else}
		<p class="mod-text size-label muted">This family is no longer installed.</p>
	{/if}
{:else if node.type === 'divider'}
	<hr class="mod-divider" />
{:else if node.type === 'icon'}
	<span class="mod-icon" style:color={paint(node.color)}>
		<Icon name={node.name as IconName} size={node.size} />
	</span>
{:else}
	<div class="mod-spacer" style:height={`${node.size}px`} aria-hidden="true"></div>
{/if}

<style>
	.mod-panel,
	.mod-column {
		display: flex;
		min-width: 0;
		flex-direction: column;
		gap: var(--space-sm);
	}

	.mod-panel-head {
		display: grid;
		gap: 2px;
		margin-bottom: var(--space-xs);
	}

	.mod-panel-head h3 {
		margin: 0;
		color: var(--color-text);
		font-size: var(--text-title);
		font-weight: 600;
		letter-spacing: -0.015em;
		line-height: 1.3;
	}

	.mod-panel-head p {
		margin: 0;
		color: var(--color-muted);
		font-size: var(--text-label);
	}

	.mod-row {
		display: flex;
		min-width: 0;
		align-items: center;
		gap: var(--space-sm);
	}

	.mod-row.interactive {
		width: 100%;
		padding: var(--space-sm);
		border: 1px solid transparent;
		border-radius: var(--radius-md);
		color: inherit;
		background: transparent;
		font: inherit;
		text-align: left;
		cursor: pointer;
		transition: background-color var(--motion-fast);
	}

	.mod-row.interactive:hover {
		background: var(--color-hover);
	}

	.mod-row.selected {
		border-color: var(--color-border);
		background: var(--color-selected);
	}

	.mod-row.interactive:focus-visible,
	.mod-button:focus-visible,
	.mod-chip:focus-visible,
	.mod-toggle input:focus-visible + .switch {
		outline: 2px solid var(--color-focus);
		outline-offset: 2px;
	}

	.mod-list {
		display: grid;
		gap: 2px;
		margin: 0;
		padding: 0;
		list-style: none;
	}

	.mod-text {
		min-width: 0;
		margin: 0;
		color: var(--color-text);
		font-size: var(--text-body);
		line-height: 1.5;
		overflow-wrap: anywhere;
	}

	.mod-text.size-micro {
		font-size: var(--text-micro);
		line-height: 1.35;
	}

	.mod-text.size-label {
		font-size: var(--text-label);
		line-height: 1.35;
	}

	.mod-text.size-title {
		font-size: var(--text-title);
		font-weight: 600;
		line-height: 1.3;
	}

	.mod-text.size-heading {
		font-size: var(--text-heading);
		font-weight: 600;
		letter-spacing: -0.025em;
		line-height: 1.2;
	}

	.mod-text.muted {
		color: var(--color-muted);
	}

	.mod-text.mono {
		font-family: ui-monospace, 'Cascadia Code', monospace;
		font-variant-numeric: tabular-nums;
	}

	.mod-text.truncate {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		overflow-wrap: normal;
	}

	.mod-button {
		display: inline-flex;
		height: 32px;
		padding: 0 var(--space-md);
		align-items: center;
		justify-content: center;
		gap: 6px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-text);
		background: var(--color-raised);
		font: inherit;
		font-size: var(--text-label);
		font-weight: 600;
		cursor: pointer;
		transition:
			background-color var(--motion-fast),
			border-color var(--motion-fast);
	}

	.mod-button:hover:not(:disabled) {
		background: var(--color-hover);
	}

	.mod-button:active:not(:disabled) {
		transform: translateY(1px);
	}

	.mod-button.primary {
		border-color: var(--color-accent);
		color: var(--color-accent-ink);
		background: var(--color-accent);
	}

	.mod-button.primary:hover:not(:disabled) {
		background: var(--color-accent-hover);
	}

	.mod-button.ghost {
		border-color: transparent;
		background: transparent;
	}

	.mod-button.ghost:hover:not(:disabled) {
		background: var(--color-selected);
	}

	.mod-button:disabled {
		opacity: 0.55;
		cursor: not-allowed;
	}

	.mod-chip {
		display: inline-flex;
		height: 24px;
		padding: 0 var(--space-sm);
		align-items: center;
		gap: 4px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-shell);
		color: var(--color-muted);
		background: var(--color-panel);
		font: inherit;
		font-size: var(--text-label);
		font-weight: 600;
		cursor: pointer;
	}

	.mod-chip[aria-pressed='true'] {
		color: var(--color-text);
		background: var(--color-selected);
	}

	.mod-chip.static {
		cursor: default;
	}

	.mod-toggle {
		display: inline-flex;
		align-items: center;
		gap: var(--space-sm);
		color: var(--color-text);
		font-size: var(--text-body-sm);
		cursor: pointer;
	}

	.mod-toggle input {
		position: absolute;
		width: 1px;
		height: 1px;
		opacity: 0;
	}

	.switch {
		position: relative;
		width: 30px;
		height: 18px;
		flex: 0 0 auto;
		border: 1px solid var(--color-border);
		border-radius: 9px;
		background: var(--color-control);
		transition: background-color var(--motion-fast);
	}

	.switch::after {
		position: absolute;
		top: 2px;
		left: 2px;
		width: 12px;
		height: 12px;
		border-radius: 50%;
		background: var(--color-muted);
		content: '';
		transition: transform var(--motion-fast);
	}

	.mod-toggle input:checked + .switch {
		border-color: var(--color-accent);
		background: var(--color-accent);
	}

	.mod-toggle input:checked + .switch::after {
		background: var(--color-accent-ink);
		transform: translateX(12px);
	}

	.mod-field {
		display: grid;
		gap: 6px;
	}

	.mod-field-label {
		color: var(--color-muted);
		font-size: var(--text-label);
		font-weight: 600;
	}

	.mod-field input,
	.mod-field textarea {
		width: 100%;
		min-height: 36px;
		padding: var(--space-sm) var(--space-md);
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-text);
		background: var(--color-raised);
		font: inherit;
		font-size: var(--text-body-sm);
		resize: vertical;
	}

	.mod-field input::placeholder,
	.mod-field textarea::placeholder {
		color: var(--color-muted);
	}

	.mod-field input:focus-visible,
	.mod-field textarea:focus-visible {
		border-color: var(--color-focus);
		outline: 2px solid var(--color-focus);
		outline-offset: 1px;
	}

	.mod-specimen {
		margin: 0;
		color: var(--color-text);
		line-height: 1.15;
		overflow-wrap: anywhere;
	}

	.mod-divider {
		width: 100%;
		margin: var(--space-xs) 0;
		border: 0;
		border-top: 1px solid var(--color-border);
	}

	.mod-icon {
		display: inline-flex;
		color: var(--color-muted);
	}

	@media (prefers-reduced-motion: reduce) {
		.mod-row.interactive,
		.mod-button,
		.switch,
		.switch::after {
			transition: none;
		}
	}
</style>
