<script lang="ts">
	import type { Capability } from '$lib/bindings/Capability';
	import type { ModSummary } from '$lib/bindings/ModSummary';
	import type { Customization } from '$lib/customize/store.svelte';

	import Icon from '../Icon.svelte';

	let {
		customization,
		onToast
	}: {
		customization: Customization;
		onToast: (message: string, tone: 'success' | 'error') => void;
	} = $props();

	const CAPABILITIES: Record<Capability, string> = {
		'catalogue.read': 'Read the font catalogue: names, styles and ids, never file paths',
		'selection.read': 'See which family is selected',
		'selection.write': 'Select a family',
		navigate: 'Switch views and open a family’s preview',
		storage: 'Keep up to 256 KB of its own data',
		request: 'Ask for commands, such as opening the import review'
	};

	let snapshot = $derived(customization.snapshot);
	let refusedFor = $state<'theme' | 'layout' | null>(null);

	async function choose(kind: 'theme' | 'layout', id: string) {
		refusedFor = kind;
		const outcome =
			kind === 'theme' ? await customization.setTheme(id) : await customization.setLayout(id);
		if (outcome && outcome.refused.length === 0) refusedFor = null;
	}

	async function duplicate(kind: 'theme' | 'layout') {
		const id = kind === 'theme' ? snapshot.activeTheme.id : snapshot.activeLayout.id;
		const outcome =
			kind === 'theme'
				? await customization.duplicateTheme(id)
				: await customization.duplicateLayout(id);
		if (outcome?.created) {
			onToast(
				`Copied to the customization folder. Edit the copy and save; FontNest picks it up straight away.`,
				'success'
			);
		} else if (outcome) {
			onToast(outcome.refused[0] ?? 'The copy could not be written.', 'error');
		}
	}

	async function toggleMod(mod: ModSummary) {
		const outcome = await customization.setModEnabled(mod.name, !mod.enabled);
		if (outcome?.refused.length) onToast(outcome.refused[0], 'error');
	}

	async function openFolder() {
		try {
			await customization.openFolder();
		} catch {
			onToast('The customization folder could not be opened.', 'error');
		}
	}

	async function reset() {
		await customization.reset();
		onToast(
			'The shipped theme, layout and keys are back. keys.json was set aside, not deleted.',
			'success'
		);
	}

	function status(mod: ModSummary): string {
		if (!mod.enabled) return 'Not enabled';
		if (mod.problem && mod.running)
			return `Running the last version that worked. ${mod.problem}`;
		if (mod.problem) return `Stopped: ${mod.problem}`;
		if (mod.needsApproval) return 'Running with what you approved; it now asks for more';
		return 'Running';
	}
</script>

<section class="customize-row" aria-labelledby="customize-theme-title">
	<div>
		<h2 id="customize-theme-title">Theme</h2>
		<p>
			A theme can change every color, paint the window with gradients or images, blur what
			shows through, and set the interface fonts. Text always has to stay readable: a theme
			that would make it hard to read is refused, with the reason.
		</p>
	</div>
	<div class="choice-column">
		<div class="choices" role="radiogroup" aria-labelledby="customize-theme-title">
			{#each snapshot.themes as theme (theme.id)}
				{@const active = theme.id === snapshot.activeTheme.id}
				<button
					type="button"
					role="radio"
					class="choice"
					aria-checked={active}
					disabled={customization.busy || !customization.native}
					onclick={() => void choose('theme', theme.id)}
				>
					<span class="choice-mark" aria-hidden="true">
						{#if active}<Icon name="check" size={14} />{/if}
					</span>
					<span class="choice-text">
						<span class="choice-name">
							{theme.name}
							{#if theme.coverage !== 'both'}
								<span class="tag"
									>{theme.coverage === 'dark' ? 'Dark only' : 'Light only'}</span
								>
							{/if}
						</span>
						{#if theme.description}<span class="choice-description"
								>{theme.description}</span
							>{/if}
					</span>
				</button>
			{/each}
		</div>
		{#if refusedFor === 'theme' && customization.refused.length}
			<div class="refusal" role="alert">
				<p><Icon name="alert" size={15} /> That theme was not applied:</p>
				<ul>
					{#each customization.refused as problem, index (index)}<li>{problem}</li>{/each}
				</ul>
			</div>
		{/if}
		<div class="row-actions">
			<button
				type="button"
				class="secondary"
				disabled={!customization.native || customization.busy}
				onclick={() => void duplicate('theme')}
			>
				<Icon name="copy" size={15} /> Duplicate {snapshot.activeTheme.name}
			</button>
		</div>
	</div>
</section>

<section class="customize-row" aria-labelledby="customize-layout-title">
	<div>
		<h2 id="customize-layout-title">Layout</h2>
		<p>
			Layouts arrange the navigation, the view and mod panels. Every layout has to work in the
			smallest window FontNest allows.
		</p>
	</div>
	<div class="choice-column">
		<div class="choices" role="radiogroup" aria-labelledby="customize-layout-title">
			{#each snapshot.layouts as layout (layout.id)}
				{@const active = layout.id === snapshot.activeLayout.id}
				<button
					type="button"
					role="radio"
					class="choice"
					aria-checked={active}
					disabled={customization.busy || !customization.native}
					onclick={() => void choose('layout', layout.id)}
				>
					<span class="choice-mark" aria-hidden="true">
						{#if active}<Icon name="check" size={14} />{/if}
					</span>
					<span class="choice-text">
						<span class="choice-name">{layout.name}</span>
						{#if layout.description}<span class="choice-description"
								>{layout.description}</span
							>{/if}
					</span>
				</button>
			{/each}
		</div>
		{#if refusedFor === 'layout' && customization.refused.length}
			<div class="refusal" role="alert">
				<p><Icon name="alert" size={15} /> That layout was not applied:</p>
				<ul>
					{#each customization.refused as problem, index (index)}<li>{problem}</li>{/each}
				</ul>
			</div>
		{/if}
		<div class="row-actions">
			<button
				type="button"
				class="secondary"
				disabled={!customization.native || customization.busy}
				onclick={() => void duplicate('layout')}
			>
				<Icon name="copy" size={15} /> Duplicate {snapshot.activeLayout.name}
			</button>
		</div>
	</div>
</section>

<section class="customize-row" aria-labelledby="customize-mods-title">
	<div>
		<h2 id="customize-mods-title">Mods</h2>
		<p>
			Mods add panels to the window. They run in a sandbox with no access to your files, the
			network or the rest of FontNest, and they can only do what you allow here. None of them
			can install or remove a font.
		</p>
	</div>
	<div class="choice-column">
		{#if snapshot.mods.length === 0}
			<p class="empty">
				No mods in the customization folder yet. To try one, copy <code
					>examples/mods/family-notes</code
				>
				into the <code>mods</code> folder beside it.
			</p>
		{:else}
			<ul class="mods">
				{#each snapshot.mods as mod (mod.name)}
					{@const asks = mod.enabled
						? mod.requested.filter((c) => !mod.granted.includes(c))
						: mod.requested}
					<li class="mod" class:enabled={mod.enabled}>
						<div class="mod-head">
							<div>
								<p class="mod-name">{mod.title}</p>
								<p class="mod-meta">
									{[mod.author, mod.release].filter(Boolean).join(' · ') ||
										mod.name}
								</p>
							</div>
							<button
								type="button"
								class={mod.enabled ? 'secondary' : 'primary'}
								disabled={!customization.native || customization.busy}
								onclick={() => void toggleMod(mod)}
							>
								{mod.enabled
									? 'Disable'
									: asks.length && mod.needsApproval
										? 'Approve'
										: 'Enable'}
							</button>
						</div>
						{#if mod.description}<p class="mod-description">{mod.description}</p>{/if}
						{#if !mod.enabled || mod.needsApproval}
							{#if asks.length}
								<p class="asks">
									{mod.enabled ? 'It now also asks to:' : 'Enabling lets it:'}
								</p>
								<ul class="capabilities">
									{#each asks as capability (capability)}<li>
											{CAPABILITIES[capability]}
										</li>{/each}
								</ul>
							{:else if !mod.enabled}
								<p class="asks">It asks for nothing beyond drawing its panel.</p>
							{/if}
						{:else if mod.granted.length}
							<ul class="capabilities granted" aria-label="Allowed">
								{#each mod.granted as capability (capability)}<li>
										{CAPABILITIES[capability]}
									</li>{/each}
							</ul>
						{/if}
						<p class="mod-status" class:problem={Boolean(mod.problem)}>
							{#if mod.problem}<Icon name="alert" size={14} />{/if}
							{status(mod)}
						</p>
					</li>
				{/each}
			</ul>
		{/if}
	</div>
</section>

<section class="customize-row" aria-labelledby="customize-folder-title">
	<div>
		<h2 id="customize-folder-title">Customization folder</h2>
		<p>
			Themes, layouts, key bindings, specimen templates and mods are plain files there, with a
			guide and an example of each. Saving a file applies it. <kbd>Ctrl</kbd>+<kbd>Alt</kbd
			>+<kbd>Shift</kbd>+<kbd>Esc</kbd> always puts the shipped look back.
		</p>
		{#if snapshot.readOnly}
			<p class="notice">
				A newer FontNest owns your customization choices, so changes made here last until
				you close the app.
			</p>
		{/if}
	</div>
	<div class="choice-column">
		{#if !customization.native}
			<p class="empty">Customization needs the desktop app.</p>
		{:else if !snapshot.available}
			<p class="empty">
				FontNest could not create its customization folder, so the shipped look is in use.
			</p>
		{/if}
		<div class="row-actions">
			<button
				type="button"
				class="secondary"
				disabled={!snapshot.available}
				onclick={() => void openFolder()}
			>
				<Icon name="folder" size={15} /> Open folder
			</button>
			<button
				type="button"
				class="secondary"
				disabled={!customization.native || customization.busy}
				onclick={() => void customization.reload()}
			>
				<Icon name="refresh" size={15} /> Reload
			</button>
			<button
				type="button"
				class="secondary"
				disabled={!customization.native || customization.busy}
				onclick={() => void reset()}
			>
				<Icon name="restore" size={15} /> Put the shipped look back
			</button>
		</div>
		{#if snapshot.problems.length}
			<div class="problems" role="status">
				<p class="problems-title">
					<Icon name="alert" size={15} />
					{snapshot.problems.length === 1
						? 'One file needs attention'
						: `${snapshot.problems.length} files need attention`}
				</p>
				<ul>
					{#each snapshot.problems as problem (problem.file)}
						<li>
							<code>{problem.file}</code>
							{#if problem.keptLastGood}<span class="kept"
									>Using the last version that worked</span
								>{/if}
							<ul>
								{#each problem.messages as message, index (index)}<li>
										{message}
									</li>{/each}
							</ul>
						</li>
					{/each}
				</ul>
			</div>
		{:else if snapshot.available}
			<p class="all-clear">
				<Icon name="check" size={14} /> Every file in the folder applied cleanly.
			</p>
		{/if}
	</div>
</section>

<style>
	.customize-row {
		display: grid;
		grid-template-columns: minmax(220px, 0.8fr) minmax(280px, 1fr);
		gap: 32px;
		padding: 24px 0;
		border-bottom: 1px solid var(--color-border);
	}

	h2 {
		margin: 0;
		font-size: var(--text-title);
		line-height: 1.3;
		letter-spacing: -0.015em;
	}

	.customize-row > div:first-child p {
		max-width: 48ch;
		margin: 5px 0 0;
		color: var(--color-muted);
		font-size: var(--text-body-sm);
		line-height: 1.5;
	}

	.customize-row .notice {
		color: var(--color-warning);
	}

	.choice-column {
		display: grid;
		align-content: start;
		gap: var(--space-md);
		min-width: 0;
	}

	.choices {
		display: grid;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		background: var(--color-panel);
		overflow: hidden;
	}

	.choice {
		display: grid;
		grid-template-columns: 18px minmax(0, 1fr);
		gap: var(--space-sm);
		padding: 10px var(--space-md);
		border: 0;
		border-top: 1px solid var(--color-border);
		color: var(--color-text);
		background: transparent;
		font: inherit;
		text-align: left;
		cursor: pointer;
		transition: background-color var(--motion-fast);
	}

	.choice:first-child {
		border-top: 0;
	}

	.choice:hover:not(:disabled) {
		background: var(--color-hover);
	}

	.choice[aria-checked='true'] {
		background: var(--color-selected);
	}

	.choice:disabled {
		cursor: default;
	}

	.choice:focus-visible,
	button:focus-visible {
		outline: 2px solid var(--color-focus);
		outline-offset: -2px;
	}

	.choice-mark {
		display: inline-flex;
		padding-top: 2px;
		color: var(--color-text);
	}

	.choice-text {
		display: grid;
		gap: 2px;
		min-width: 0;
	}

	.choice-name {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-sm);
		font-size: var(--text-body-sm);
		font-weight: 600;
	}

	.choice-description {
		color: var(--color-muted);
		font-size: var(--text-label);
		line-height: 1.45;
	}

	.tag {
		padding: 1px 7px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-shell);
		color: var(--color-muted);
		font-size: var(--text-micro);
		font-weight: 600;
	}

	.row-actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-sm);
	}

	.row-actions button,
	.mod-head button {
		display: inline-flex;
		height: 32px;
		padding: 0 var(--space-md);
		align-items: center;
		gap: 6px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-text);
		background: var(--color-raised);
		font: inherit;
		font-size: var(--text-label);
		font-weight: 600;
		white-space: nowrap;
		cursor: pointer;
		transition: background-color var(--motion-fast);
	}

	.row-actions button:hover:not(:disabled),
	.mod-head button.secondary:hover:not(:disabled) {
		background: var(--color-hover);
	}

	.mod-head button.primary {
		border-color: var(--color-accent);
		color: var(--color-accent-ink);
		background: var(--color-accent);
	}

	.mod-head button.primary:hover:not(:disabled) {
		background: var(--color-accent-hover);
	}

	button:disabled {
		opacity: 0.55;
		cursor: not-allowed;
	}

	.refusal,
	.problems {
		padding: var(--space-md);
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		background: var(--color-panel);
		font-size: var(--text-body-sm);
	}

	.refusal p,
	.problems-title {
		display: flex;
		align-items: center;
		gap: 6px;
		margin: 0;
		color: var(--color-text);
		font-weight: 600;
	}

	.refusal :global(svg),
	.problems-title :global(svg),
	.mod-status.problem :global(svg) {
		flex: 0 0 auto;
		color: var(--color-danger);
	}

	.refusal ul,
	.problems ul {
		display: grid;
		gap: 6px;
		margin: var(--space-sm) 0 0;
		padding-left: var(--space-lg);
		color: var(--color-muted);
		line-height: 1.45;
	}

	.problems > ul {
		padding-left: 0;
		list-style: none;
	}

	.problems code,
	.empty code {
		color: var(--color-text);
		font-size: var(--text-label);
	}

	.kept {
		margin-left: var(--space-sm);
		color: var(--color-subtle);
		font-size: var(--text-micro);
	}

	.all-clear {
		display: flex;
		align-items: center;
		gap: 6px;
		margin: 0;
		color: var(--color-muted);
		font-size: var(--text-label);
	}

	.all-clear :global(svg) {
		color: var(--color-success);
	}

	.empty {
		margin: 0;
		color: var(--color-muted);
		font-size: var(--text-body-sm);
		line-height: 1.5;
	}

	.mods {
		display: grid;
		gap: var(--space-sm);
		margin: 0;
		padding: 0;
		list-style: none;
	}

	.mod {
		display: grid;
		gap: 6px;
		padding: var(--space-md);
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		background: var(--color-panel);
	}

	.mod-head {
		display: flex;
		align-items: start;
		justify-content: space-between;
		gap: var(--space-md);
	}

	.mod-name {
		margin: 0;
		font-size: var(--text-body-sm);
		font-weight: 600;
	}

	.mod-meta,
	.mod-description,
	.asks,
	.mod-status {
		margin: 0;
		color: var(--color-muted);
		font-size: var(--text-label);
		line-height: 1.45;
	}

	.asks {
		color: var(--color-text);
		font-weight: 600;
	}

	.capabilities {
		display: grid;
		gap: 3px;
		margin: 0;
		padding-left: var(--space-lg);
		color: var(--color-muted);
		font-size: var(--text-label);
		line-height: 1.45;
	}

	.mod-status {
		display: flex;
		align-items: center;
		gap: 6px;
	}

	kbd {
		padding: 1px 5px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-xs);
		background: var(--color-panel);
		font: inherit;
		font-size: var(--text-micro);
	}

	@media (max-width: 860px) {
		.customize-row {
			grid-template-columns: 1fr;
			gap: var(--space-lg);
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.choice,
		.row-actions button,
		.mod-head button {
			transition: none;
		}
	}
</style>
