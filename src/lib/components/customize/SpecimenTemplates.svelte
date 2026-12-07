<script lang="ts">
	import type { SpecimenBlock } from '$lib/bindings/SpecimenBlock';
	import type { SpecimenTemplate } from '$lib/bindings/SpecimenTemplate';
	import { safeFontStack } from '$lib/library/specimen';

	let {
		templates,
		familyName,
		previewText,
		weight,
		resolveFont,
		onNeedFont
	}: {
		templates: SpecimenTemplate[];
		familyName: string;
		previewText: string;
		/** The tester's weight, used by blocks that do not set their own. */
		weight: number;
		/**
		 * For a family that is not installed, and so cannot be drawn by name: the name the file
		 * for a weight and posture is loaded under, or `null` while it is still on its way.
		 */
		resolveFont?: (weight: number, italic: boolean) => string | null;
		/** Says which weights and postures the chosen template draws, so their files are fetched. */
		onNeedFont?: (weight: number, italic: boolean) => void;
	} = $props();

	let chosenId = $state<string | null>(null);
	let template = $derived(templates.find((entry) => entry.id === chosenId) ?? templates[0]);
	let sample = $derived(previewText.trim() || familyName);

	type Styled = Exclude<SpecimenBlock, { type: 'label' }>;

	function textOf(block: Styled): string {
		if (!block.text) return sample;
		return block.text.replaceAll('{sample}', sample);
	}

	// Only the template on screen asks for its files, and only for the cuts it draws.
	$effect(() => {
		if (!onNeedFont || !template) return;
		for (const block of template.blocks) {
			if (block.type !== 'label') onNeedFont(block.weight ?? weight, Boolean(block.italic));
		}
	});

	function pending(block: Styled): boolean {
		return Boolean(resolveFont) && fontOf(block) === null;
	}

	function fontOf(block: Styled): string | null {
		return resolveFont?.(block.weight ?? weight, Boolean(block.italic)) ?? null;
	}

	// Every value here was range-checked in Rust, and feature tags are four letters or digits.
	function styleOf(block: Styled, size: number): string {
		const loaded = fontOf(block);
		const parts = [
			// A file still loading draws in the fallback stack alone, never under an empty name.
			`font-family: ${resolveFont ? (loaded ? safeFontStack(loaded) : 'system-ui, sans-serif') : safeFontStack(familyName)}`,
			`font-size: ${size}px`,
			`font-weight: ${block.weight ?? weight}`,
			`font-style: ${block.italic ? 'italic' : 'normal'}`
		];
		// One loaded file is drawing this, so the web view must not fake a weight or a slant.
		if (resolveFont) parts.push('font-synthesis: none');
		if (block.tracking !== null) parts.push(`letter-spacing: ${block.tracking}em`);
		if (block.lineHeight !== null) parts.push(`line-height: ${block.lineHeight}`);
		if (block.align) parts.push(`text-align: ${block.align}`);
		if (block.uppercase) parts.push('text-transform: uppercase');
		if (block.features) {
			const features = Object.entries(block.features)
				.map(([tag, value]) => `"${tag}" ${value}`)
				.join(', ');
			if (features) parts.push(`font-feature-settings: ${features}`);
		}
		return parts.join('; ');
	}

	function scaleSizes(base: number, ratio: number, steps: number): number[] {
		return Array.from({ length: steps }, (_, index) =>
			Math.round(base * ratio ** (steps - 1 - index))
		);
	}
</script>

{#if template}
	<section class="templates-section" aria-labelledby="templates-title">
		<div class="templates-head">
			<h2 id="templates-title">Specimens</h2>
			{#if templates.length > 1}
				<div class="segmented" role="group" aria-label="Specimen template">
					{#each templates as entry (entry.id)}
						<button
							type="button"
							class:active={entry.id === template.id}
							aria-pressed={entry.id === template.id}
							onclick={() => (chosenId = entry.id)}
						>
							{entry.name}
						</button>
					{/each}
				</div>
			{/if}
		</div>
		{#if template.description}
			<p class="template-note">{template.description}</p>
		{/if}

		<div class="template-body">
			{#each template.blocks as block, index (index)}
				{#if block.type === 'label'}
					<p class="block-label">{block.text}</p>
				{:else if block.type === 'line'}
					<p
						class="block-line"
						class:font-pending={pending(block)}
						style={styleOf(block, block.size)}
					>
						{textOf(block)}
					</p>
				{:else if block.type === 'paragraph'}
					<p
						class="block-paragraph"
						class:font-pending={pending(block)}
						style={`${styleOf(block, block.size)}; column-count: ${block.columns ?? 1}`}
					>
						{textOf(block)}
					</p>
				{:else}
					{@const sizes =
						block.type === 'waterfall'
							? block.sizes
							: scaleSizes(block.base, block.ratio, block.steps)}
					<ol class="block-sizes" class:font-pending={pending(block)}>
						{#each sizes as size, row (row)}
							<li>
								<span class="size-label">{size}</span>
								<span class="size-sample" style={styleOf(block, size)}
									>{textOf(block)}</span
								>
							</li>
						{/each}
					</ol>
				{/if}
			{/each}
		</div>
	</section>
{/if}

<style>
	.templates-section {
		margin-top: 8px;
		padding-top: 28px;
		border-top: 1px solid var(--color-border);
	}

	.templates-head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-lg);
		margin-bottom: 4px;
	}

	.templates-head h2 {
		margin: 0;
		font-size: var(--text-heading-sm);
		font-weight: 650;
		letter-spacing: -0.015em;
	}

	.segmented {
		display: inline-flex;
		max-width: 100%;
		padding: 2px;
		overflow-x: auto;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		background: var(--color-control);
		scrollbar-width: none;
	}

	.segmented button {
		flex: 0 0 auto;
		height: 28px;
		padding: 0 10px;
		border: 0;
		border-radius: var(--radius-sm);
		color: var(--color-muted);
		background: transparent;
		font: inherit;
		font-size: var(--text-label);
		font-weight: 650;
		white-space: nowrap;
		cursor: pointer;
		transition:
			color var(--motion-fast),
			background var(--motion-fast);
	}

	.segmented button:hover {
		color: var(--color-text);
	}

	.segmented button.active {
		color: var(--color-text);
		background: var(--color-selected);
	}

	.segmented button:focus-visible {
		outline: 2px solid var(--color-focus);
		outline-offset: -2px;
	}

	.template-note {
		max-width: 70ch;
		margin: 0 0 var(--space-lg);
		color: var(--color-muted);
		font-size: var(--text-body-sm);
	}

	.template-body {
		display: grid;
		gap: var(--space-lg);
		padding-top: var(--space-sm);
		color: var(--color-text);
	}

	.block-label {
		margin: var(--space-sm) 0 calc(var(--space-xs) * -1);
		color: var(--color-muted);
		font-size: var(--text-label);
		font-weight: 600;
	}

	.block-line,
	.block-paragraph {
		margin: 0;
		overflow-wrap: anywhere;
	}

	/* A block whose file has not loaded is in the fallback font, so it is held back until the
	   family itself can draw it. */
	.block-line,
	.block-paragraph,
	.block-sizes {
		transition: opacity var(--motion-standard);
	}

	.font-pending {
		opacity: 0.32;
	}

	.block-line {
		line-height: 1.1;
	}

	.block-paragraph {
		max-width: 72ch;
		column-gap: var(--space-3xl);
		line-height: 1.5;
	}

	.block-sizes {
		display: grid;
		gap: var(--space-sm);
		margin: 0;
		padding: 0;
		list-style: none;
	}

	.block-sizes li {
		display: grid;
		grid-template-columns: 36px minmax(0, 1fr);
		align-items: baseline;
		gap: var(--space-md);
	}

	.size-label {
		color: var(--color-subtle);
		font-size: var(--text-micro);
		font-variant-numeric: tabular-nums;
		text-align: right;
	}

	.size-sample {
		overflow: hidden;
		line-height: 1.15;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	@media (prefers-reduced-motion: reduce) {
		.segmented button,
		.block-line,
		.block-paragraph,
		.block-sizes {
			transition: none;
		}
	}
</style>
