<script lang="ts">
	import { tick, untrack } from 'svelte';

	import type { GoogleFontFamilyDetails } from '$lib/bindings/GoogleFontFamilyDetails';
	import type { ManagedStorageStatus } from '$lib/bindings/ManagedStorageStatus';
	import type { SpecimenTemplate } from '$lib/bindings/SpecimenTemplate';
	import {
		asksBeforeInstalling,
		installBlockedNotice,
		installOutcomeMessage,
		livePreviewFailedMessage,
		unreadableStorageStatus
	} from '$lib/discover/install';
	import { sampleDetailsFor } from '$lib/discover/sample-families';
	import { fontPlatform } from '$lib/fonts/platform.svelte';
	import { activateInstalledGoogleFont } from '$lib/fonts/session-fonts';
	import { inspectDiscoverFamily, type InspectedFamily } from '$lib/inspector/family';
	import { createGoogleFaceInspector } from '$lib/inspector/inspectors';
	import {
		getGoogleFontDetails,
		installGoogleFont,
		managedStorageStatus
	} from '$lib/tauri/commands';

	import FontPreviewView from './FontPreviewView.svelte';
	import Icon from './Icon.svelte';
	import InstallReviewDialog from './InstallReviewDialog.svelte';

	/**
	 * The inspector for a family that is still in the Discover catalogue. It reads the family's
	 * file list, hands the inspector a way to ask Rust about each verified file, and adds the one
	 * thing an installed family has no use for: Install.
	 */
	let {
		familyId,
		installedFamilyNames,
		previewText,
		previewSize,
		previewWeight,
		pinned,
		native,
		quickInstall,
		onBack,
		onTogglePinned,
		onPreviewText,
		onPreviewSize,
		onPreviewWeight,
		onCopy,
		onInstalled,
		onShowInLibrary,
		onToast,
		specimenTemplates = []
	}: {
		/** The catalogue's ID for the family. Never a path, and never a font name. */
		familyId: string;
		/** Families already on this computer, to notice a second copy before it is installed. */
		installedFamilyNames: string[];
		previewText: string;
		previewSize: number;
		previewWeight: number;
		pinned: boolean;
		native: boolean;
		/** Whether Install here installs straight away rather than opening the review. */
		quickInstall: boolean;
		onBack: () => void;
		onTogglePinned: () => void;
		onPreviewText: (value: string) => void;
		onPreviewSize: (value: number) => void;
		onPreviewWeight: (value: number) => void;
		onCopy: (label: string, value: string) => void;
		onInstalled: () => void | Promise<void>;
		/** Takes the person to the installed copy of this family in their library. */
		onShowInLibrary: (familyName: string) => void;
		onToast: (message: string, tone: 'success' | 'error') => void;
		specimenTemplates?: SpecimenTemplate[];
	} = $props();

	// The catalogue's own record, kept as it arrived for what an install needs from it.
	let details = $state.raw<GoogleFontFamilyDetails | null>(null);
	// What the inspector draws. Deeply reactive on purpose: an install marks its files installed
	// in place, so the page says Installed without the family being rebuilt underneath a face the
	// person is in the middle of reading.
	let family = $state<InspectedFamily | null>(null);
	let loading = $state(true);
	let loadError = $state('');
	let managedStorage = $state<ManagedStorageStatus | null>(null);
	let installing = $state(false);
	let confirming = $state(false);
	// Bumped by Try again, which starts the inspector over so every file is asked for afresh.
	let attempt = $state(0);
	let libraryButton = $state<HTMLButtonElement>();
	let detailsRequest = 0;

	const inspector = createGoogleFaceInspector();

	let pendingFaces = $derived((family?.faces ?? []).filter((face) => !face.installed));
	let pendingBytes = $derived(
		pendingFaces.reduce((total, face) => total + (face.sizeBytes ?? 0), 0)
	);
	let installedCount = $derived(family?.catalogue?.installedCount ?? 0);
	let localFamilyNames = $derived(
		new Set(installedFamilyNames.map((name) => name.toLocaleLowerCase()))
	);
	let blockedNotice = $derived(installBlockedNotice(managedStorage));
	let canInstall = $derived(native && !blockedNotice);
	let asksFirst = $derived(
		family ? asksBeforeInstalling(quickInstall, family.name, localFamilyNames) : true
	);
	let installLabel = $derived(installedCount > 0 ? 'Install the rest' : 'Install');

	$effect(() => {
		const id = familyId;
		untrack(() => void loadDetails(id));
	});

	$effect(() => {
		if (!native) return;
		let cancelled = false;
		void managedStorageStatus()
			.then((status) => {
				fontPlatform.note(status);
				if (!cancelled) managedStorage = status;
			})
			.catch(() => {
				if (!cancelled) managedStorage = unreadableStorageStatus(fontPlatform.platform);
			});
		return () => {
			cancelled = true;
		};
	});

	/**
	 * Reads the family's file list. It comes from the manifest that ships with FontNest and from
	 * the ledger, so opening a saved tab downloads nothing until a part of the page is shown.
	 */
	async function loadDetails(id: string) {
		const request = ++detailsRequest;
		loading = true;
		loadError = '';
		details = null;
		family = null;
		confirming = false;
		try {
			const response = native ? await getGoogleFontDetails(id) : sampleDetailsFor(id);
			if (request !== detailsRequest) return;
			if (!response) {
				loadError = 'The catalogue FontNest ships with does not list this family.';
				return;
			}
			details = response;
			family = inspectDiscoverFamily(response);
		} catch (error) {
			if (request !== detailsRequest) return;
			loadError = commandErrorMessage(
				error,
				'FontNest could not read this family from the catalogue.'
			);
		} finally {
			if (request === detailsRequest) loading = false;
		}
	}

	/**
	 * Install in the header. The person pressed it, so with Quick install on the whole family
	 * installs at once. With it off, or when a family by that name is already on this computer,
	 * the review opens first. Nothing else calls this: no key, palette entry or mod reaches it.
	 */
	function pressInstall() {
		if (!family || !canInstall || installing || !pendingFaces.length) return;
		if (asksFirst) confirming = true;
		else void install();
	}

	async function install() {
		const current = details;
		if (!current || !family || !canInstall || installing) return;
		installing = true;
		try {
			// Every file is asked for. The backend leaves out what it already installed, so a list
			// this page holds from earlier can never make it skip a file.
			const result = await installGoogleFont(
				current.id,
				current.artifacts.map((artifact) => artifact.id)
			);
			const landed = new Set(result.installedArtifactIds);
			const installedIds = new Set([...landed, ...result.alreadyInstalledArtifactIds]);
			for (const face of family.faces) {
				if (installedIds.has(face.id)) face.installed = true;
			}
			if (family.catalogue) {
				family.catalogue.installedCount = family.faces.filter(
					(face) => face.installed
				).length;
			}
			confirming = false;
			onToast(installOutcomeMessage(result, fontPlatform.platform), 'success');
			// The page says Installed as soon as the computer has the font. Drawing it in this window
			// under its own name follows, and only a failure there is worth interrupting for.
			void activateInstalledGoogleFont(
				result.familyName,
				current.artifacts.filter((artifact) => landed.has(artifact.id))
			).catch(() => onToast(livePreviewFailedMessage(result.familyName), 'error'));
			if (landed.size) void onInstalled();
			// Install has gone from the header. Keyboard focus moves to what took its place
			// instead of dropping to the top of the window.
			await tick();
			if (!document.activeElement || document.activeElement === document.body) {
				libraryButton?.focus();
			}
		} catch (error) {
			onToast(
				commandErrorMessage(error, `FontNest could not install ${current.family}.`),
				'error'
			);
		} finally {
			installing = false;
		}
	}

	function commandErrorMessage(error: unknown, fallback: string): string {
		if (typeof error === 'object' && error && 'message' in error) return String(error.message);
		return fallback;
	}
</script>

{#snippet headerActions()}
	{#if installedCount > 0}
		<button
			bind:this={libraryButton}
			type="button"
			class="header-action"
			title={`Find the installed copy of ${family?.name ?? 'this family'} in your library`}
			onclick={() => family && onShowInLibrary(family.name)}
		>
			<Icon name="library" size={16} />
			<span>Show in Library</span>
		</button>
	{/if}
	<!-- Drawn only where it can work, like every other control. One element while it installs,
	     so keyboard focus stays on it. -->
	{#if canInstall && pendingFaces.length}
		<button
			type="button"
			class="header-action install-action"
			class:installing
			aria-disabled={installing ? 'true' : undefined}
			title={installing
				? undefined
				: asksFirst
					? `Review ${family?.name ?? 'this family'}’s files before installing`
					: fontPlatform.copy.installHint(family?.name ?? 'this family')}
			onclick={pressInstall}
		>
			{#if installing}
				<span class="install-spinner" aria-hidden="true"></span>
				<span>Installing</span>
			{:else}
				<Icon name="download" size={16} />
				<span>{asksFirst ? `${installLabel}…` : installLabel}</span>
			{/if}
		</button>
	{/if}
{/snippet}

{#if family}
	{#key attempt}
		<FontPreviewView
			{family}
			{inspector}
			backLabel="Discover"
			{previewText}
			{previewSize}
			{previewWeight}
			{pinned}
			{native}
			{onBack}
			{onTogglePinned}
			{onPreviewText}
			{onPreviewSize}
			{onPreviewWeight}
			{onCopy}
			onRetry={() => (attempt += 1)}
			{headerActions}
			notice={pendingFaces.length && blockedNotice ? `${blockedNotice}.` : ''}
			{specimenTemplates}
		/>
	{/key}

	<InstallReviewDialog
		open={confirming}
		familyName={family.name}
		license={family.catalogue?.license ?? ''}
		fileCount={pendingFaces.length}
		downloadBytes={pendingBytes}
		duplicatesLocalFamily={installedCount === 0 &&
			localFamilyNames.has(family.name.toLocaleLowerCase())}
		{installing}
		{canInstall}
		onConfirm={() => void install()}
		onCancel={() => (confirming = false)}
	/>
{:else}
	<section class="preview-state" aria-labelledby="discover-preview-title" aria-busy={loading}>
		{#if loading}
			<!-- The file list is read from this computer, so this is on screen for a moment at
			     most. It waits a beat before showing, so a fast read does not flash it. -->
			<p id="discover-preview-title" class="reading" role="status">Reading family files…</p>
		{:else}
			<div class="missing-preview" role="alert">
				<div class="missing-icon"><Icon name="alert" size={24} /></div>
				<h1 id="discover-preview-title">This family could not be opened</h1>
				<p>{loadError}</p>
				<div class="state-actions">
					<button type="button" onclick={() => void loadDetails(familyId)}
						>Try again</button
					>
					<button type="button" onclick={onBack}>Back to Discover</button>
				</div>
			</div>
		{/if}
	</section>
{/if}

<style>
	.header-action {
		display: inline-flex;
		min-height: 32px;
		flex: none;
		align-items: center;
		gap: 7px;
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
			border-color var(--motion-fast),
			transform var(--motion-fast);
	}

	.header-action:hover {
		background: var(--color-hover);
	}

	.header-action:active {
		transform: translateY(1px);
	}

	/* The one primary action on the page. */
	.install-action {
		border-color: var(--color-accent);
		color: var(--color-accent-ink);
		background: var(--color-accent);
	}

	.install-action:hover {
		border-color: color-mix(in srgb, var(--color-accent) 86%, var(--color-text));
		background: color-mix(in srgb, var(--color-accent) 86%, var(--color-text));
	}

	.install-action.installing,
	.install-action.installing:hover {
		border-color: var(--color-border);
		color: var(--color-muted);
		background: var(--color-control);
		cursor: progress;
		transform: none;
	}

	.install-spinner {
		width: 12px;
		height: 12px;
		flex: none;
		border: 1.5px solid currentColor;
		border-right-color: transparent;
		border-radius: 50%;
		animation: install-spin 0.8s linear infinite;
	}

	@keyframes install-spin {
		to {
			transform: rotate(1turn);
		}
	}

	.preview-state {
		min-height: 100%;
		padding: 16px clamp(20px, 3vw, 40px) 56px;
		background: var(--color-surface);
	}

	.reading {
		margin: 12vh 0 0;
		color: var(--color-muted);
		font-size: var(--text-body-sm);
		text-align: center;
		animation: reading-in var(--motion-standard) 240ms both;
	}

	@keyframes reading-in {
		from {
			opacity: 0;
		}
	}

	.missing-preview {
		max-width: 420px;
		margin: 12vh auto 0;
		text-align: center;
	}

	.missing-icon {
		display: grid;
		width: 52px;
		height: 52px;
		margin: 0 auto 18px;
		place-items: center;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-lg);
		color: var(--color-danger);
		background: var(--color-panel);
	}

	.missing-preview h1 {
		margin: 0;
		font-size: var(--text-heading-sm);
	}

	.missing-preview p {
		margin: 7px 0 0;
		color: var(--color-muted);
		font-size: var(--text-body-sm);
	}

	.state-actions {
		display: flex;
		flex-wrap: wrap;
		justify-content: center;
		gap: var(--space-sm);
		margin-top: 20px;
	}

	.state-actions button {
		display: inline-flex;
		min-height: 36px;
		align-items: center;
		padding: 0 12px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-text);
		background: var(--color-control);
		font-size: var(--text-label);
		font-weight: 650;
		cursor: pointer;
		transition: background var(--motion-fast);
	}

	.state-actions button:hover {
		background: var(--color-hover);
	}

	@media (max-width: 600px) {
		.header-action {
			flex: 1 1 auto;
			justify-content: center;
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.header-action,
		.state-actions button {
			transition: none;
		}

		/* Still marked as working; the label carries the rest. */
		.install-spinner {
			animation: none;
			border-right-color: currentColor;
			opacity: 0.55;
		}

		.reading {
			animation-duration: 0s;
		}
	}
</style>
