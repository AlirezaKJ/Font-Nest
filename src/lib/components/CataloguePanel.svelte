<script lang="ts" module>
	import type { DiscoverFilterOption } from './DiscoverFilterMenu.svelte';
	import type { IconName } from './Icon.svelte';

	export type FilterGroup = {
		key: string;
		label: string;
		value: string;
		options: DiscoverFilterOption[];
	};

	/** A button under the title, such as Import. Also drawn on the rail, so it needs an icon. */
	export type PanelAction = {
		key: string;
		label: string;
		/** A fuller name for assistive technology, when the visible label leans on context. */
		ariaLabel?: string;
		title?: string;
		icon: IconName;
		primary?: boolean;
		onSelect: () => void;
	};

	/** Where the list comes from, when that is a trust signal worth keeping in sight. */
	export type PanelStatus = { label: string; title?: string; trusted: boolean };

	export type SpecimenMode = 'names' | 'custom';
</script>

<script lang="ts">
	import { tick } from 'svelte';

	import { activeFiltersFrom } from '$lib/library/filters';
	import { weightName } from '$lib/fonts/weights';

	import DiscoverFilterMenu from './DiscoverFilterMenu.svelte';
	import Icon from './Icon.svelte';
	import RangeSlider from './RangeSlider.svelte';
	import ViewPanel, { type PanelRailItem } from './ViewPanel.svelte';

	/**
	 * Everything a catalogue view (Your fonts, Discover) is looked at through: its title and counts,
	 * its actions, what it lists and in what order, and how each specimen is drawn. It sits in a
	 * panel on the right that folds down to a rail, so the list keeps the full height of the window.
	 */
	let {
		id,
		title,
		titleId,
		summary,
		summaryTitle,
		actions = [],
		status,
		filterGroups,
		onFilterChange,
		onClearFilters,
		sortValue,
		sortDefault,
		sortOptions,
		onSortChange,
		specimenMode,
		onSpecimenMode,
		previewText,
		onPreviewText,
		size,
		sizeMin,
		sizeMax,
		onSize,
		weight,
		onWeight,
		dirty,
		onReset,
		collapsed,
		onToggleCollapsed
	}: {
		/** Prefixes every id this panel renders, so two views never collide. */
		id: string;
		title: string;
		/** The view's section is labelled by this heading, wherever it is drawn. */
		titleId: string;
		summary: string;
		summaryTitle?: string;
		actions?: PanelAction[];
		status?: PanelStatus;
		filterGroups: FilterGroup[];
		onFilterChange: (key: string, value: string) => void;
		onClearFilters: () => void;
		sortValue: string;
		sortDefault: string;
		sortOptions: DiscoverFilterOption[];
		onSortChange: (value: string) => void;
		specimenMode: SpecimenMode;
		onSpecimenMode: (mode: SpecimenMode) => void;
		previewText: string;
		onPreviewText: (value: string) => void;
		size: number;
		sizeMin: number;
		sizeMax: number;
		onSize: (value: number) => void;
		weight: number;
		onWeight: (value: number) => void;
		/** Whether anything differs from the defaults, which is the only time Reset all is drawn. */
		dirty: boolean;
		onReset: () => void;
		collapsed: boolean;
		onToggleCollapsed: () => void;
	} = $props();

	let previewTextInput = $state<HTMLInputElement>();

	let activeFilters = $derived(activeFiltersFrom(filterGroups));

	let railItems = $derived<PanelRailItem[]>([
		...actions.map((action) => ({
			key: `action:${action.key}`,
			icon: action.icon,
			label: action.ariaLabel ?? action.label,
			onSelect: action.onSelect
		})),
		{
			key: 'filters',
			icon: 'filter',
			// Folded, the rail is the only place left that can say which filters are narrowing
			// the list, so the tooltip names them rather than only counting them.
			label: activeFilters.length
				? `Filters: ${activeFilters.map((filter) => filter.label).join(', ')}`
				: 'Filters',
			count: activeFilters.length,
			section: 'filters',
			divided: actions.length > 0
		},
		{ key: 'sort', icon: 'sort', label: 'Sort', section: 'sort' },
		{ key: 'specimen', icon: 'text', label: 'Specimen', section: 'specimen' }
	]);

	/** The text field only exists in this mode, so choosing it is also asking to type. */
	async function useOwnText() {
		onSpecimenMode('custom');
		await tick();
		previewTextInput?.focus();
	}
</script>

<ViewPanel
	{id}
	label={`${title} controls`}
	{collapsed}
	{railItems}
	onToggle={onToggleCollapsed}
	footer={dirty ? resetFooter : undefined}
>
	<div class="panel-heading">
		<h1 id={titleId}>{title}</h1>
		<p class="catalogue-summary" aria-live="polite" title={summaryTitle}>{summary}</p>
		{#if status}
			<p class:trusted={status.trusted} class="source-status" title={status.title}>
				<span class="source-dot" aria-hidden="true"></span>
				{status.label}
			</p>
		{/if}
		{#if actions.length}
			<div class="panel-actions">
				<!-- Importing is the quieter of the two: previewing a file changes nothing, and
				     installing one should not be the louder invitation of the pair. -->
				{#each actions as action (action.key)}
					<button
						type="button"
						class:primary={action.primary}
						class="panel-action"
						aria-label={action.ariaLabel}
						title={action.title}
						onclick={action.onSelect}
					>
						<Icon name={action.icon} size={15} />
						<span>{action.label}</span>
					</button>
				{/each}
			</div>
		{/if}
	</div>

	<section
		class="panel-section"
		data-panel-section="filters"
		aria-labelledby={`${id}-filters-title`}
	>
		<div class="section-heading">
			<h2 id={`${id}-filters-title`}>Filters</h2>
			{#if activeFilters.length}
				<button
					type="button"
					class="section-link"
					aria-label="Clear filters"
					onclick={onClearFilters}>Clear</button
				>
			{/if}
		</div>
		<div class="panel-rows" data-panel-focus>
			{#each filterGroups as group (group.key)}
				<DiscoverFilterMenu
					id={`${id}-filter-${group.key}`}
					label={group.label}
					value={group.value}
					options={group.options}
					onChange={(value) => onFilterChange(group.key, value)}
				/>
			{/each}
		</div>
	</section>

	<!-- Sorting is one choice, so its row names itself rather than sitting under a heading that
	     would only say the same word again. -->
	<section class="panel-section" data-panel-section="sort" aria-label="Sort">
		<div class="panel-rows" data-panel-focus>
			<DiscoverFilterMenu
				id={`${id}-sort`}
				label="Sort by"
				value={sortValue}
				defaultValue={sortDefault}
				options={sortOptions}
				onChange={onSortChange}
			/>
		</div>
	</section>

	<section
		class="panel-section"
		data-panel-section="specimen"
		aria-labelledby={`${id}-specimen-title`}
	>
		<div class="section-heading">
			<h2 id={`${id}-specimen-title`}>Specimen</h2>
		</div>
		<div class="specimen-modes" role="group" aria-label="Specimen text" data-panel-focus>
			<button
				type="button"
				class:active={specimenMode === 'names'}
				aria-pressed={specimenMode === 'names'}
				onclick={() => onSpecimenMode('names')}>Names</button
			>
			<button
				type="button"
				class:active={specimenMode === 'custom'}
				aria-pressed={specimenMode === 'custom'}
				onclick={() => void useOwnText()}>Your text</button
			>
		</div>
		{#if specimenMode === 'custom'}
			<label class="preview-text-control">
				<span class="sr-only">Preview text</span>
				<input
					bind:this={previewTextInput}
					type="text"
					value={previewText}
					placeholder="Type something to preview"
					oninput={(event) => onPreviewText(event.currentTarget.value)}
				/>
			</label>
		{/if}
		<div class="specimen-sliders">
			<RangeSlider
				stacked
				label="Size"
				value={size}
				min={sizeMin}
				max={sizeMax}
				step={4}
				display={`${size}px`}
				onChange={onSize}
			/>
			<RangeSlider
				stacked
				label="Weight"
				value={weight}
				min={100}
				max={900}
				step={100}
				display={weightName(weight)}
				valueText={`${weightName(weight)} ${weight}`}
				onChange={onWeight}
			/>
		</div>
	</section>
</ViewPanel>

{#snippet resetFooter()}
	<!-- Only there when there is something to put back, and pinned so it never scrolls away:
	     it is the way out of a search or a filter that has gone wrong. -->
	<button type="button" class="reset-action" onclick={onReset}>
		<Icon name="refresh" size={14} />
		Reset all
	</button>
{/snippet}

<style>
	/* Title, counts and actions */
	.panel-heading {
		display: grid;
		gap: 2px;
		padding: 18px 16px 16px;
	}

	/* Room on the right for the close button the floating panel adds on a narrow window. */
	.panel-heading h1 {
		margin: 0;
		padding-right: 32px;
		font-size: var(--text-heading-sm);
		font-weight: 650;
		line-height: 1.25;
		letter-spacing: -0.015em;
		overflow-wrap: anywhere;
	}

	.catalogue-summary {
		margin: 0;
		color: var(--color-muted);
		font-size: var(--text-label);
		font-variant-numeric: tabular-nums;
	}

	.source-status {
		display: flex;
		align-items: center;
		gap: 7px;
		margin: 6px 0 0;
		color: var(--color-muted);
		font-size: var(--text-label);
	}

	.source-dot {
		width: 7px;
		height: 7px;
		flex: none;
		border-radius: 50%;
		background: var(--color-warning);
	}

	.source-status.trusted .source-dot {
		background: var(--color-success);
	}

	.panel-actions {
		display: flex;
		gap: var(--space-sm);
		margin-top: 14px;
	}

	.panel-action {
		display: inline-flex;
		height: 32px;
		min-width: 0;
		flex: none;
		align-items: center;
		justify-content: center;
		gap: 6px;
		padding: 0 12px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-text);
		background: var(--color-control);
		font-size: var(--text-label);
		font-weight: 650;
		white-space: nowrap;
		cursor: pointer;
		transition:
			background var(--motion-fast),
			transform var(--motion-fast);
	}

	.panel-action:hover {
		background: var(--color-hover);
	}

	.panel-action.primary {
		flex: 1 1 auto;
		border-color: var(--color-accent);
		color: var(--color-accent-ink);
		background: var(--color-accent);
	}

	.panel-action.primary:hover {
		background: var(--color-accent-hover);
	}

	.panel-action:active {
		transform: translateY(1px);
	}

	.panel-action span {
		overflow: hidden;
		text-overflow: ellipsis;
	}

	/* Sections */
	.panel-section {
		display: grid;
		gap: 10px;
		padding: 14px 16px 16px;
		border-top: 1px solid var(--color-border);
	}

	.section-heading {
		display: flex;
		min-height: 24px;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-sm);
	}

	.section-heading h2 {
		margin: 0;
		color: var(--color-muted);
		font-size: var(--text-label);
		font-weight: 650;
		line-height: 1.35;
	}

	.section-link {
		height: 24px;
		padding: 0 6px;
		margin-right: -6px;
		border: 0;
		border-radius: var(--radius-sm);
		color: var(--color-muted);
		background: transparent;
		font-size: var(--text-label);
		font-weight: 650;
		cursor: pointer;
		transition:
			color var(--motion-fast),
			background var(--motion-fast);
	}

	.section-link:hover {
		color: var(--color-text);
		background: var(--color-hover);
	}

	/* One filter per row, labels in one column so the values line up down the panel. */
	.panel-rows {
		--filter-label-width: 72px;

		display: grid;
		gap: 6px;
	}

	.specimen-modes {
		display: grid;
		grid-template-columns: 1fr 1fr;
		padding: 2px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		background: var(--color-control);
	}

	.specimen-modes button {
		height: 26px;
		padding: 0 10px;
		border: 0;
		border-radius: var(--radius-sm);
		color: var(--color-muted);
		background: transparent;
		font-size: var(--text-label);
		font-weight: 650;
		cursor: pointer;
		transition:
			color var(--motion-fast),
			background var(--motion-fast);
	}

	.specimen-modes button:hover {
		color: var(--color-text);
	}

	.specimen-modes button.active {
		color: var(--color-text);
		background: var(--color-selected);
	}

	.preview-text-control {
		display: flex;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		background: var(--color-control);
	}

	.preview-text-control:focus-within {
		border-color: var(--focus-ring-border);
	}

	.preview-text-control:has(input:focus-visible) {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}

	.preview-text-control input {
		width: 100%;
		height: 30px;
		min-width: 0;
		padding: 0 10px;
		border: 0;
		outline: 0;
		color: var(--color-text);
		background: transparent;
		font-size: var(--text-label);
	}

	.preview-text-control input::placeholder {
		color: var(--color-muted);
	}

	.specimen-sliders {
		display: grid;
		gap: 14px;
		margin-top: 4px;
	}

	.reset-action {
		display: inline-flex;
		width: 100%;
		height: 32px;
		align-items: center;
		justify-content: center;
		gap: 7px;
		padding: 0 12px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-muted);
		background: transparent;
		font-size: var(--text-label);
		font-weight: 650;
		cursor: pointer;
		transition:
			color var(--motion-fast),
			background var(--motion-fast);
	}

	.reset-action:hover {
		color: var(--color-text);
		background: var(--color-hover);
	}

	@media (prefers-reduced-motion: reduce) {
		.panel-action,
		.section-link,
		.specimen-modes button,
		.reset-action {
			transition: none;
		}
	}
</style>
