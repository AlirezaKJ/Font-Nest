<script lang="ts" module>
	export type ThemePreference = 'system' | 'light' | 'dark';
	export type DensityPreference = 'comfortable' | 'compact';
</script>

<script lang="ts">
	import { tick } from 'svelte';

	import {
		appUpdater,
		checkForUpdates,
		installAvailableUpdate,
		installsInApp,
		openReleasePageForUpdate,
		progressPercent,
		RELEASE_PAGE_ADDRESS,
		releasePackage,
		updateActionNote,
		updateInProgress,
		updateSourceText,
		updateStatusText
	} from '$lib/app-updater';

	import type { ManagedFontInventory } from '$lib/bindings/ManagedFontInventory';
	import type { ManagedFontSummary } from '$lib/bindings/ManagedFontSummary';
	import type { QuarantinedFontSummary } from '$lib/bindings/QuarantinedFontSummary';
	import {
		byFamily,
		formatBytes,
		inventorySummary,
		removedAgo,
		setAsideBytes,
		sourceLabel
	} from '$lib/fonts/managed';
	import { rebuildLines } from '$lib/fonts/ledger-rebuild';
	import type { LedgerRebuild } from '$lib/fonts/ledger-rebuild.svelte';
	import type { ManagedAction } from '$lib/fonts/managed-operations.svelte';

	import type { KeyBinding } from '$lib/bindings/KeyBinding';
	import { COMMANDS } from '$lib/customize/command-titles';
	import { formatChord } from '$lib/customize/keys';
	import type { Customization } from '$lib/customize/store.svelte';

	import CustomizeSettings from './customize/CustomizeSettings.svelte';
	import Icon from './Icon.svelte';

	let {
		theme,
		density,
		focusOutlines,
		quickInstall,
		previewText,
		onTheme,
		onDensity,
		onFocusOutlines,
		onQuickInstall,
		onPreviewText,
		onViewReleaseNotes,
		inventory,
		pending,
		problems,
		onRemove,
		onRestore,
		onDiscard,
		ledgerDamaged,
		rebuild,
		customization,
		bindings,
		onToast
	}: {
		theme: ThemePreference;
		density: DensityPreference;
		focusOutlines: boolean;
		/** Whether Install in Discover installs straight away instead of opening the review. */
		quickInstall: boolean;
		previewText: string;
		onTheme: (value: ThemePreference) => void;
		onDensity: (value: DensityPreference) => void;
		onFocusOutlines: (value: boolean) => void;
		onQuickInstall: (value: boolean) => void;
		onPreviewText: (value: string) => void;
		onViewReleaseNotes: () => void;
		inventory: ManagedFontInventory;
		/** What is happening to each busy font, so its own buttons say so and the rest stay live. */
		pending: ReadonlyMap<string, ManagedAction>;
		/** Why the last thing asked for a font did not happen. */
		problems: ReadonlyMap<string, string>;
		onRemove: (font: ManagedFontSummary) => void;
		onRestore: (font: QuarantinedFontSummary) => void;
		onDiscard: (font: QuarantinedFontSummary) => void;
		/** Whether this session is read-only because the font ledger is damaged. */
		ledgerDamaged: boolean;
		/** The review and confirmation of a rebuild, which is the way out of that. */
		rebuild: LedgerRebuild;
		customization: Customization;
		bindings: KeyBinding[];
		onToast: (message: string, tone: 'success' | 'error') => void;
	} = $props();

	let forcedAppearance = $derived(customization.forcedAppearance);

	// Deleting is the one thing here that cannot be undone, so it asks in place rather than behind
	// a dialog that would make it feel like every other action.
	let confirmingId = $state<string | null>(null);

	// The review takes the place of the button that asked for it, and the button comes back when
	// the review is put away. Focus follows, so the keyboard is never left on something that has
	// gone.
	let returnFocusToReview = false;
	let managedTitle = $state<HTMLElement>();
	let wasDamaged = false;

	function focusOnArrival(node: HTMLElement) {
		node.focus();
	}

	function focusOnReturn(node: HTMLElement) {
		if (!returnFocusToReview) return;
		returnFocusToReview = false;
		node.focus();
	}

	function putReviewAway() {
		returnFocusToReview = true;
		rebuild.dismiss();
	}

	async function confirmRebuild() {
		// If the rebuild is refused the review goes and its button comes back.
		returnFocusToReview = true;
		await rebuild.confirm();
		await tick();
		returnFocusToReview = false;
	}

	// Once the ledger is rebuilt the whole notice goes. The heading of the list that replaces it
	// is where a reader would look next.
	$effect(() => {
		if (wasDamaged && !ledgerDamaged) managedTitle?.focus();
		wasDamaged = ledgerDamaged;
	});

	let updatePercent = $derived(progressPercent($appUpdater.downloaded, $appUpdater.total));
	let updateBusy = $derived(
		$appUpdater.status === 'checking' || updateInProgress($appUpdater.status)
	);

	// An update that was offered and not yet taken, including one whose last step failed.
	let offered = $derived(
		$appUpdater.update && ['available', 'error'].includes($appUpdater.status)
			? $appUpdater.update
			: null
	);
</script>

{#snippet problem(id: string)}
	{@const reason = problems.get(id)}
	{#if reason}
		<p class="problem">
			<Icon name="alert" size={15} />
			<span>{reason}</span>
		</p>
	{/if}
{/snippet}

<section class="settings-view" aria-labelledby="settings-title">
	<header class="view-toolbar">
		<div class="toolbar-row">
			<div class="toolbar-title">
				<h1 id="settings-title">Settings</h1>
			</div>
		</div>
	</header>

	<div class="settings-content">
		<section class="setting-row" aria-labelledby="appearance-title">
			<div>
				<h2 id="appearance-title">Appearance</h2>
				<p>Use light or dark, or follow your operating system.</p>
				{#if forcedAppearance}
					<p>
						{customization.snapshot.activeTheme.name} is {forcedAppearance === 'dark'
							? 'dark'
							: 'light'}
						only, so it stays {forcedAppearance} whatever you choose here.
					</p>
				{/if}
			</div>
			<div class="segmented-control" role="group" aria-label="Theme preference">
				<button
					type="button"
					class:active={theme === 'system'}
					aria-pressed={theme === 'system'}
					onclick={() => onTheme('system')}
				>
					<Icon name="monitor" size={16} /> System
				</button>
				<button
					type="button"
					class:active={theme === 'light'}
					aria-pressed={theme === 'light'}
					onclick={() => onTheme('light')}
				>
					<Icon name="sun" size={16} /> Light
				</button>
				<button
					type="button"
					class:active={theme === 'dark'}
					aria-pressed={theme === 'dark'}
					onclick={() => onTheme('dark')}
				>
					<Icon name="moon" size={16} /> Dark
				</button>
			</div>
		</section>

		<section class="setting-row" aria-labelledby="density-title">
			<div>
				<h2 id="density-title">Catalogue density</h2>
				<p>Compact mode fits more families on screen without shrinking controls.</p>
			</div>
			<div class="segmented-control" role="group" aria-label="Catalogue density">
				<button
					type="button"
					class:active={density === 'comfortable'}
					aria-pressed={density === 'comfortable'}
					onclick={() => onDensity('comfortable')}
				>
					Comfortable
				</button>
				<button
					type="button"
					class:active={density === 'compact'}
					aria-pressed={density === 'compact'}
					onclick={() => onDensity('compact')}
				>
					Compact
				</button>
			</div>
		</section>

		<section class="setting-row" aria-labelledby="accessibility-title">
			<div>
				<h2 id="accessibility-title">Focus outlines</h2>
				<p>
					Draw an outline around whatever has keyboard focus. Useful if you move around
					FontNest with the keyboard.
				</p>
			</div>
			<div class="segmented-control" role="group" aria-label="Focus outlines">
				<button
					type="button"
					class:active={!focusOutlines}
					aria-pressed={!focusOutlines}
					onclick={() => onFocusOutlines(false)}
				>
					Off
				</button>
				<button
					type="button"
					class:active={focusOutlines}
					aria-pressed={focusOutlines}
					onclick={() => onFocusOutlines(true)}
				>
					On
				</button>
			</div>
		</section>

		<section class="setting-row" aria-labelledby="sample-title">
			<div>
				<h2 id="sample-title">Default specimen</h2>
				<p>This text is used in the catalogue and inspector for every family.</p>
			</div>
			<label>
				<span class="sr-only">Default specimen text</span>
				<textarea
					rows="3"
					value={previewText}
					oninput={(event) => onPreviewText(event.currentTarget.value)}></textarea>
			</label>
		</section>

		<section class="setting-row" aria-labelledby="quick-install-title">
			<div>
				<h2 id="quick-install-title">Quick install</h2>
				<p>
					Press Install on a Discover row, or in a Discover family's preview, and the
					whole family installs straight away, with no review step. Every file is still
					verified first, and FontNest still asks when a family with that name is already
					on this computer.
				</p>
			</div>
			<div class="segmented-control" role="group" aria-label="Quick install">
				<button
					type="button"
					class:active={!quickInstall}
					aria-pressed={!quickInstall}
					onclick={() => onQuickInstall(false)}
				>
					Off
				</button>
				<button
					type="button"
					class:active={quickInstall}
					aria-pressed={quickInstall}
					onclick={() => onQuickInstall(true)}
				>
					On
				</button>
			</div>
		</section>

		<section class="setting-row" aria-labelledby="safety-title">
			<div>
				<h2 id="safety-title">Font safety</h2>
				<!-- Says what actually happens, so it changes with Quick install. -->
				<p>
					{quickInstall
						? 'FontNest installs only verified online font files. Quick install skips the review, never the checks.'
						: 'FontNest installs only verified online font files after you review and confirm them.'}
				</p>
			</div>
			<div class="safety-note">
				<Icon name="check" size={17} />
				<span
					>Installs are per-user and recorded by FontNest. System fonts remain protected.</span
				>
			</div>
		</section>

		<section class="setting-row managed-row" aria-labelledby="managed-title">
			<div>
				<h2 id="managed-title" tabindex="-1" bind:this={managedTitle}>
					Fonts FontNest installed
				</h2>
				{#if ledgerDamaged}
					<p>
						FontNest keeps a ledger of the fonts it installed. That ledger is damaged,
						so FontNest cannot list them, and installing and removing fonts are switched
						off.
					</p>
					<p class="managed-note">The fonts themselves are untouched and keep working.</p>
				{:else}
					<p>{inventorySummary(inventory)}</p>
					<p class="managed-note">
						Removing a font takes it out of service and sets the file aside inside
						FontNest’s own data. Nothing is deleted, so a removal can be undone.
					</p>
				{/if}
			</div>

			{#if ledgerDamaged}
				<!-- Only the person, here, rebuilds the ledger. The rebuild is not a command a key,
				     the palette or a mod can name, and nothing is rebuilt before the review. -->
				<div class="rebuild">
					{#if rebuild.plan && (rebuild.phase === 'reviewed' || rebuild.phase === 'rebuilding')}
						{@const busy = rebuild.phase === 'rebuilding'}
						<div
							class="rebuild-review"
							role="group"
							aria-labelledby="rebuild-review-title"
							tabindex="-1"
							use:focusOnArrival
						>
							<h3 id="rebuild-review-title">What a rebuild would record</h3>
							<ul>
								{#each rebuildLines(rebuild.plan) as line (line)}
									<li>{line}</li>
								{/each}
							</ul>
							<p class="rebuild-keeps">
								No font is installed, moved or removed. The damaged ledger is kept,
								untouched, in FontNest’s data folder.
							</p>
							<div class="rebuild-actions">
								<button
									type="button"
									class="secondary-action"
									aria-disabled={busy}
									onclick={putReviewAway}
								>
									Not now
								</button>
								<button
									type="button"
									class="primary-action"
									aria-disabled={busy}
									onclick={() => void confirmRebuild()}
								>
									<span class="label" aria-hidden={busy}
										>Rebuild the font ledger</span
									>
									<span class="label" aria-hidden={!busy}>Rebuilding…</span>
								</button>
							</div>
						</div>
					{:else}
						{@const busy = rebuild.phase === 'checking'}
						<div class="rebuild-note">
							<Icon name="alert" size={17} />
							<span>
								FontNest can rebuild the ledger from the copy it saved and from the
								fonts in your font folder. A font is listed only when the file
								itself shows FontNest installed it.
							</span>
						</div>
						<div class="rebuild-actions">
							<button
								type="button"
								class="secondary-action"
								aria-disabled={busy}
								use:focusOnReturn
								onclick={() => void rebuild.review()}
							>
								<span class="label" aria-hidden={busy}>
									See what a rebuild would record
								</span>
								<span class="label" aria-hidden={!busy}>Checking your fonts…</span>
							</button>
						</div>
					{/if}

					{#if rebuild.problem}
						<p class="problem">
							<Icon name="alert" size={15} />
							<span>{rebuild.problem}</span>
						</p>
					{/if}
				</div>
			{:else}
				<div class="managed-lists">
					{#if inventory.installed.length}
						<ul class="managed-list">
							{#each byFamily(inventory.installed) as [family, fonts] (family)}
								<li class="family">
									<p class="family-name">{family}</p>
									<ul>
										{#each fonts as font (font.id)}
											<li class="managed-font">
												<span class="font-name">{font.displayName}</span>
												<span class="font-source">{sourceLabel(font)}</span>
												<button
													type="button"
													disabled={pending.has(font.id)}
													onclick={() => onRemove(font)}
												>
													{pending.get(font.id) === 'remove'
														? 'Removing…'
														: 'Remove'}
												</button>
												{@render problem(font.id)}
											</li>
										{/each}
									</ul>
								</li>
							{/each}
						</ul>
					{/if}

					{#if inventory.quarantined.length}
						<div class="set-aside">
							<p class="set-aside-title">
								Set aside · {formatBytes(setAsideBytes(inventory.quarantined))}
							</p>
							<ul class="managed-list">
								{#each inventory.quarantined as font (font.id)}
									<li class="managed-font set-aside-font">
										<div class="set-aside-row">
											<span class="font-name">{font.displayName}</span>
											<span class="font-source">
												{sourceLabel(font)} · removed {removedAgo(
													font.removedAt
												)} ·
												{formatBytes(font.sizeBytes)}
											</span>
											<button
												type="button"
												disabled={pending.has(font.id)}
												onclick={() => {
													confirmingId = null;
													onRestore(font);
												}}
											>
												{pending.get(font.id) === 'restore'
													? 'Putting back…'
													: 'Put back'}
											</button>
											<button
												type="button"
												class="discard"
												disabled={pending.has(font.id)}
												onclick={() =>
													(confirmingId =
														confirmingId === font.id ? null : font.id)}
											>
												{pending.get(font.id) === 'discard'
													? 'Deleting…'
													: 'Delete'}
											</button>
										</div>

										{@render problem(font.id)}

										{#if confirmingId === font.id}
											<div
												class="confirm"
												role="group"
												aria-label="Confirm deletion"
											>
												<p>
													Deleting takes {font.displayName} off this computer
													for good. It is the one thing FontNest cannot undo,
													and it frees
													{formatBytes(font.sizeBytes)}.
												</p>
												<div class="confirm-actions">
													<button
														type="button"
														onclick={() => (confirmingId = null)}
													>
														Keep it
													</button>
													<button
														type="button"
														class="discard"
														onclick={() => {
															confirmingId = null;
															onDiscard(font);
														}}
													>
														Delete permanently
													</button>
												</div>
											</div>
										{/if}
									</li>
								{/each}
							</ul>
						</div>
					{/if}
				</div>
			{/if}
		</section>

		<section class="setting-row" aria-labelledby="updates-title">
			<div>
				<h2 id="updates-title">Application updates</h2>
				<p>{updateSourceText($appUpdater.method)}</p>
			</div>
			<div class="update-control" aria-live="polite">
				<div
					class="update-status"
					class:error={$appUpdater.status === 'error'}
					class:available={$appUpdater.status === 'available'}
					class:elsewhere={$appUpdater.status === 'elsewhere'}
				>
					<Icon
						name={$appUpdater.status === 'error'
							? 'alert'
							: $appUpdater.status === 'available'
								? 'upload'
								: $appUpdater.status === 'elsewhere'
									? 'download'
									: 'check'}
						size={17}
					/>
					<div>
						<strong>{updateStatusText($appUpdater)}</strong>
						{#if $appUpdater.update?.notes && $appUpdater.status === 'available'}
							<p class="release-notes">{$appUpdater.update.notes}</p>
						{/if}
					</div>
				</div>

				{#if $appUpdater.status === 'downloading'}
					<progress
						aria-label="Update download progress"
						value={updatePercent ?? undefined}
						max="100"
					></progress>
				{/if}

				{#if $appUpdater.status !== 'elsewhere'}
					<div class="update-actions">
						<button
							type="button"
							class="secondary-action"
							disabled={updateBusy}
							onclick={() => void checkForUpdates()}
						>
							{$appUpdater.status === 'checking' ? 'Checking…' : 'Check for updates'}
						</button>
						{#if offered && releasePackage($appUpdater.method)}
							<button
								type="button"
								class="primary-action"
								onclick={() => void openReleasePageForUpdate()}
							>
								Open the release page
							</button>
						{:else if offered && installsInApp($appUpdater.method)}
							<button
								type="button"
								class="primary-action"
								onclick={() => void installAvailableUpdate()}
							>
								Download and install {offered.version}
							</button>
						{/if}
					</div>
				{/if}
				{#if offered}
					<p class="restart-note">
						{updateActionNote($appUpdater.method, offered.version)}
						{#if releasePackage($appUpdater.method)}
							The page is <span class="address">{RELEASE_PAGE_ADDRESS}</span>.
						{/if}
					</p>
				{/if}
				<button type="button" class="notes-link" onclick={onViewReleaseNotes}>
					<Icon name="sparkle" size={15} />
					<span>See what's new in FontNest</span>
					<Icon name="chevron" size={14} />
				</button>
			</div>
		</section>

		<CustomizeSettings {customization} {onToast} />

		<section class="shortcuts" aria-labelledby="shortcuts-title">
			<h2 id="shortcuts-title">Keyboard shortcuts</h2>
			<p class="shortcuts-note">
				Change these in <code>keys.json</code> in the customization folder.
				{#if customization.snapshot.keys.warnings.length}
					Some of its bindings didn’t apply; the folder section above says which.
				{/if}
			</p>
			<dl>
				{#each bindings as binding (binding.chord)}
					<div>
						<dt>
							{COMMANDS[binding.command].title}
							{#if binding.custom}<span class="custom-binding">Yours</span>{/if}
						</dt>
						<dd><kbd>{formatChord(binding.chord)}</kbd></dd>
					</div>
				{/each}
				<div>
					<dt>Move through families</dt>
					<dd><kbd>↑</kbd> <kbd>↓</kbd></dd>
				</div>
			</dl>
		</section>
	</div>
</section>

<style>
	.settings-view {
		min-width: 0;
		min-height: 100%;
		background: var(--color-surface);
	}

	.settings-content {
		max-width: 880px;
		padding: 0 24px 32px;
	}

	.setting-row {
		display: grid;
		grid-template-columns: minmax(220px, 0.8fr) minmax(280px, 1fr);
		gap: 32px;
		padding: 18px 0;
		border-bottom: 1px solid var(--color-border);
	}

	h2 {
		margin: 0;
		font-size: var(--text-title);
		line-height: 1.3;
		letter-spacing: -0.015em;
	}

	.setting-row p {
		max-width: 48ch;
		margin: 5px 0 0;
		color: var(--color-muted);
		font-size: var(--text-body-sm);
		line-height: 1.5;
	}

	/* As wide as its labels: a choice of two or three words does not need half the window. */
	.segmented-control {
		display: inline-grid;
		grid-auto-columns: minmax(84px, auto);
		grid-auto-flow: column;
		align-self: start;
		justify-self: start;
		padding: 2px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		background: var(--color-panel);
	}

	.segmented-control button {
		display: inline-flex;
		min-height: 28px;
		align-items: center;
		justify-content: center;
		gap: 6px;
		padding: 0 12px;
		border: 0;
		border-radius: var(--radius-sm);
		color: var(--color-muted);
		background: transparent;
		font-size: var(--text-label);
		font-weight: 600;
		cursor: pointer;
	}

	.segmented-control button:hover {
		color: var(--color-text);
	}

	.segmented-control button.active {
		color: var(--color-text);
		background: var(--color-selected);
	}

	textarea {
		width: 100%;
		min-height: 80px;
		padding: 10px 12px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-text);
		background: var(--color-control);
		font: inherit;
		font-size: var(--text-body-sm);
		line-height: 1.5;
		resize: vertical;
	}

	.managed-row {
		align-items: start;
	}

	.managed-note {
		margin-top: var(--space-sm);
		max-width: 56ch;
	}

	.managed-lists {
		display: flex;
		min-width: 0;
		flex-direction: column;
		gap: var(--space-lg);
	}

	.managed-list,
	.managed-list ul {
		display: flex;
		flex-direction: column;
		margin: 0;
		padding: 0;
		gap: var(--space-xs);
		list-style: none;
	}

	.family + .family {
		margin-top: var(--space-md);
	}

	.family-name {
		margin: 0 0 var(--space-xs);
		color: var(--color-muted);
		font-size: var(--text-micro);
		font-weight: 650;
	}

	.managed-font {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-xs) var(--space-md);
		padding: var(--space-xs) var(--space-sm);
		border: 1px solid var(--color-border);
		border-radius: var(--radius-sm);
		background: var(--color-control);
	}

	.font-name {
		min-width: 0;
		flex: 1;
		font-size: var(--text-body-sm);
		overflow-wrap: anywhere;
	}

	.font-source {
		flex: none;
		color: var(--color-subtle);
		font-size: var(--text-micro);
	}

	.managed-font button {
		flex: none;
		padding: 3px 10px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-xs);
		color: var(--color-text);
		background: var(--color-raised);
		font-size: var(--text-micro);
		font-weight: 650;
		cursor: pointer;
	}

	.managed-font button:hover:not(:disabled) {
		background: var(--color-hover);
	}

	.managed-font button:disabled {
		cursor: progress;
		opacity: 0.6;
	}

	.set-aside-font {
		flex-direction: column;
		flex-wrap: nowrap;
		align-items: stretch;
		gap: var(--space-sm);
	}

	.set-aside-row {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-xs) var(--space-md);
	}

	/* Two buttons and where it came from leave a name very little room, so it takes a line of its
	   own rather than breaking in the middle of a word. */
	.set-aside-row .font-name {
		flex-basis: 12rem;
	}

	/* Keeps the two buttons together at the end when they wrap onto a line of their own. */
	.set-aside-row button:first-of-type {
		margin-left: auto;
	}

	.managed-font .problem,
	.rebuild .problem {
		display: flex;
		max-width: 62ch;
		flex-basis: 100%;
		align-items: flex-start;
		gap: var(--space-xs);
		margin: 0;
		color: var(--color-danger);
		line-height: 1.45;
	}

	/* Optically centered on the first line of the reason. */
	.problem :global(svg) {
		flex: none;
		margin-top: 2px;
	}

	.problem span {
		color: var(--color-text);
	}

	.managed-font button.discard {
		border-color: color-mix(in srgb, var(--color-danger) 45%, var(--color-border));
		color: var(--color-danger);
	}

	.managed-font button.discard:hover:not(:disabled) {
		background: color-mix(in srgb, var(--color-danger) 12%, var(--color-raised));
	}

	.confirm {
		padding: var(--space-sm);
		border: 1px solid color-mix(in srgb, var(--color-danger) 45%, var(--color-border));
		border-radius: var(--radius-sm);
		background: color-mix(in srgb, var(--color-danger) 7%, var(--color-panel));
	}

	.confirm p {
		margin: 0 0 var(--space-sm);
		max-width: 58ch;
		font-size: var(--text-micro);
	}

	.confirm-actions {
		display: flex;
		gap: var(--space-sm);
	}

	/* The heading takes focus once the list comes back, and is not a control. */
	#managed-title:focus {
		outline: none;
	}

	.rebuild {
		display: grid;
		min-width: 0;
		align-self: start;
		gap: 12px;
	}

	.rebuild-note {
		display: flex;
		align-items: flex-start;
		gap: 9px;
		padding: 12px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-warning);
		background: var(--color-panel);
		font-size: var(--text-body-sm);
		line-height: 1.45;
	}

	/* Optically centered on the first line of the note. */
	.rebuild-note :global(svg) {
		flex: none;
		margin-top: 1px;
	}

	.rebuild-note span {
		max-width: 56ch;
		color: var(--color-text);
	}

	.rebuild-review {
		padding: 12px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		background: var(--color-panel);
	}

	/* Takes focus when it arrives. The ring follows the Focus outlines setting like every other. */
	.rebuild-review:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}

	.rebuild-review h3 {
		margin: 0;
		font-size: var(--text-body-sm);
		font-weight: 650;
		line-height: 1.4;
	}

	.rebuild-review ul {
		display: grid;
		max-width: 58ch;
		gap: var(--space-xs);
		margin: var(--space-sm) 0 0;
		padding: 0;
		font-size: var(--text-body-sm);
		line-height: 1.5;
		list-style: none;
	}

	.rebuild-review .rebuild-keeps {
		max-width: 58ch;
		margin: var(--space-md) 0 0;
	}

	.rebuild-review .rebuild-actions {
		margin-top: var(--space-md);
	}

	.rebuild-actions {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
	}

	.rebuild .problem {
		font-size: var(--text-body-sm);
	}

	.set-aside-title {
		margin: 0 0 var(--space-xs);
		color: var(--color-muted);
		font-size: var(--text-micro);
		font-weight: 650;
	}

	.safety-note {
		display: flex;
		align-items: flex-start;
		gap: 9px;
		padding: 12px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-success);
		background: var(--color-panel);
		font-size: var(--text-body-sm);
		line-height: 1.45;
	}

	.safety-note span {
		color: var(--color-text);
	}

	.update-control {
		display: grid;
		align-self: start;
		gap: 12px;
	}

	.update-status {
		display: flex;
		align-items: flex-start;
		gap: 9px;
		min-height: 44px;
		padding: 12px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-success);
		background: var(--color-panel);
	}

	.update-status.available {
		color: var(--color-warning);
	}

	.update-status.error {
		color: var(--color-danger);
	}

	.update-status.elsewhere {
		color: var(--color-muted);
	}

	.update-status strong {
		display: block;
		color: var(--color-text);
		font-size: var(--text-body-sm);
		line-height: 1.45;
	}

	.update-status .release-notes {
		margin-top: 5px;
		white-space: pre-line;
	}

	progress {
		width: 100%;
		height: 7px;
		accent-color: var(--color-accent);
	}

	.update-actions {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
	}

	.update-actions button,
	.rebuild-actions button {
		min-height: 36px;
		padding: 0 12px;
		border-radius: var(--radius-md);
		font-size: var(--text-label);
		font-weight: 600;
		cursor: pointer;
	}

	/* Both labels share one cell, so a button is as wide as its longer label and does not
	   jump when it turns busy. Only the one that applies is shown or read out. */
	.rebuild-actions button {
		display: inline-grid;
		place-items: center;
	}

	.rebuild-actions .label {
		grid-area: 1 / 1;
	}

	.rebuild-actions .label[aria-hidden='true'] {
		visibility: hidden;
	}

	/* Busy rather than disabled, so the button keeps the focus it had when it was pressed. */
	.update-actions button:disabled,
	.rebuild-actions button[aria-disabled='true'] {
		cursor: wait;
		opacity: 0.58;
	}

	.secondary-action {
		border: 1px solid var(--color-border);
		color: var(--color-text);
		background: var(--color-control);
	}

	.secondary-action:hover:not(:disabled, [aria-disabled='true']) {
		background: var(--color-selected);
	}

	.primary-action {
		border: 1px solid transparent;
		color: var(--color-accent-ink);
		background: var(--color-accent);
	}

	.primary-action:hover:not([aria-disabled='true']) {
		filter: brightness(1.04);
	}

	.restart-note {
		margin: -3px 0 0;
		color: var(--color-subtle);
		font-size: var(--text-micro);
		line-height: 1.5;
	}

	/* Copied into a browser when none opens, so it reads and selects as one piece. */
	.restart-note .address {
		color: var(--color-muted);
		overflow-wrap: anywhere;
		user-select: all;
	}

	.notes-link {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		align-self: start;
		margin-top: 2px;
		padding: 8px 10px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-text);
		background: var(--color-control);
		font-size: var(--text-label);
		font-weight: 600;
		cursor: pointer;
		transition:
			background var(--motion-fast),
			border-color var(--motion-fast);
	}

	.notes-link:hover {
		background: var(--color-selected);
	}

	.notes-link :global(svg):last-child {
		margin-left: auto;
		color: var(--color-muted);
	}

	.shortcuts {
		padding-top: 24px;
	}

	.shortcuts dl {
		display: grid;
		max-width: 560px;
		gap: 10px;
		margin: 16px 0 0;
	}

	.shortcuts dl div {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 24px;
		font-size: var(--text-body-sm);
	}

	.shortcuts dd {
		margin: 0;
	}

	.shortcuts-note {
		max-width: 60ch;
		margin: 6px 0 0;
		color: var(--color-muted);
		font-size: var(--text-body-sm);
	}

	.shortcuts-note code {
		color: var(--color-text);
		font-size: var(--text-label);
	}

	.custom-binding {
		margin-left: var(--space-sm);
		padding: 1px 7px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-shell);
		color: var(--color-muted);
		font-size: var(--text-micro);
		font-weight: 600;
	}

	kbd {
		display: inline-grid;
		min-width: 28px;
		height: 26px;
		place-items: center;
		padding: 0 7px;
		border: 1px solid var(--color-border);
		border-bottom-width: 2px;
		border-radius: var(--radius-xs);
		background: var(--color-control);
		font: inherit;
		font-size: var(--text-micro);
	}

	@media (max-width: 700px) {
		.settings-content {
			padding-right: 16px;
			padding-left: 16px;
		}

		.setting-row {
			grid-template-columns: 1fr;
			gap: 14px;
		}
	}
</style>
