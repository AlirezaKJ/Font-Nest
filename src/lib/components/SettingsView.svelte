<script lang="ts" module>
	export type ThemePreference = 'system' | 'light' | 'dark';
	export type DensityPreference = 'comfortable' | 'compact';
</script>

<script lang="ts">
	import {
		appUpdater,
		checkForUpdates,
		installAvailableUpdate,
		progressPercent,
		updateInProgress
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
		customization,
		bindings,
		onToast
	}: {
		theme: ThemePreference;
		density: DensityPreference;
		focusOutlines: boolean;
		/** Whether Install on a Discover row installs straight away instead of opening the review. */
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
		customization: Customization;
		bindings: KeyBinding[];
		onToast: (message: string, tone: 'success' | 'error') => void;
	} = $props();

	let forcedAppearance = $derived(customization.forcedAppearance);

	// Deleting is the one thing here that cannot be undone, so it asks in place rather than behind
	// a dialog that would make it feel like every other action.
	let confirmingId = $state<string | null>(null);

	let updatePercent = $derived(progressPercent($appUpdater.downloaded, $appUpdater.total));
	let updateBusy = $derived(
		$appUpdater.status === 'checking' || updateInProgress($appUpdater.status)
	);

	function updateStatusText(): string {
		if ($appUpdater.status === 'checking') return 'Checking GitHub Releases…';
		if ($appUpdater.status === 'current') return 'FontNest is up to date.';
		if ($appUpdater.status === 'available' && $appUpdater.update) {
			return `FontNest ${$appUpdater.update.version} is available.`;
		}
		if ($appUpdater.status === 'downloading') {
			return updatePercent === null
				? 'Downloading the verified update…'
				: `Downloading the verified update… ${updatePercent}%`;
		}
		if ($appUpdater.status === 'waiting') {
			return 'Waiting for a font change to finish. FontNest will close after that.';
		}
		if ($appUpdater.status === 'installing') {
			return 'Installing the update. FontNest will close shortly.';
		}
		if ($appUpdater.status === 'unsupported') {
			return 'Update checks are available in the desktop app.';
		}
		if ($appUpdater.status === 'error') return $appUpdater.error;
		return 'Updates are checked automatically after FontNest starts.';
	}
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
					Press Install on a Discover row and the whole family installs straight away,
					with no review step. Every file is still verified first, and FontNest still asks
					when a family with that name is already on this computer.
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
				<h2 id="managed-title">Fonts FontNest installed</h2>
				<p>{inventorySummary(inventory)}</p>
				<p class="managed-note">
					Removing a font takes it out of service and sets the file aside inside
					FontNest’s own data. Nothing is deleted, so a removal can be undone.
				</p>
			</div>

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
												Deleting takes {font.displayName} off this computer for
												good. It is the one thing FontNest cannot undo, and it
												frees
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
		</section>

		<section class="setting-row" aria-labelledby="updates-title">
			<div>
				<h2 id="updates-title">Application updates</h2>
				<p>
					Updates come from the official FontNest GitHub release feed and are verified
					before installation.
				</p>
			</div>
			<div class="update-control" aria-live="polite">
				<div
					class="update-status"
					class:error={$appUpdater.status === 'error'}
					class:available={$appUpdater.status === 'available'}
				>
					<Icon
						name={$appUpdater.status === 'error'
							? 'alert'
							: $appUpdater.status === 'available'
								? 'upload'
								: 'check'}
						size={17}
					/>
					<div>
						<strong>{updateStatusText()}</strong>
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

				<div class="update-actions">
					<button
						type="button"
						class="secondary-action"
						disabled={updateBusy}
						onclick={() => void checkForUpdates()}
					>
						{$appUpdater.status === 'checking' ? 'Checking…' : 'Check for updates'}
					</button>
					{#if $appUpdater.update && ['available', 'error'].includes($appUpdater.status)}
						<button
							type="button"
							class="primary-action"
							onclick={() => void installAvailableUpdate()}
						>
							Download and install {$appUpdater.update.version}
						</button>
					{/if}
				</div>
				{#if $appUpdater.update && ['available', 'error'].includes($appUpdater.status)}
					<p class="restart-note">
						FontNest will close while Windows installs the update.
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

	.managed-font .problem {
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

	.update-actions button {
		min-height: 36px;
		padding: 0 12px;
		border-radius: var(--radius-md);
		font-size: var(--text-label);
		font-weight: 600;
		cursor: pointer;
	}

	.update-actions button:disabled {
		cursor: wait;
		opacity: 0.58;
	}

	.secondary-action {
		border: 1px solid var(--color-border);
		color: var(--color-text);
		background: var(--color-control);
	}

	.secondary-action:hover:not(:disabled) {
		background: var(--color-selected);
	}

	.primary-action {
		border: 1px solid transparent;
		color: var(--color-accent-ink);
		background: var(--color-accent);
	}

	.primary-action:hover {
		filter: brightness(1.04);
	}

	.restart-note {
		margin: -3px 0 0;
		color: var(--color-subtle);
		font-size: var(--text-micro);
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
