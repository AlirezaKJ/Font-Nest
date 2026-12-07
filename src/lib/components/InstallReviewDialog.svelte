<script lang="ts">
	import { formatDownloadSize } from '$lib/discover/install';

	import ReviewDialog from './ReviewDialog.svelte';

	/**
	 * The install review: what FontNest is about to download, verify and register, read before
	 * it happens. Discover's list and the preview of a Discover family both open this one, so the
	 * review says the same thing wherever Install was pressed.
	 */
	let {
		open,
		familyName,
		license,
		fileCount,
		downloadBytes,
		duplicatesLocalFamily,
		installing,
		canInstall,
		onConfirm,
		onCancel
	}: {
		open: boolean;
		familyName: string;
		license: string;
		fileCount: number;
		downloadBytes: number;
		/** A family by this name is already on this computer, and FontNest did not install it. */
		duplicatesLocalFamily: boolean;
		installing: boolean;
		canInstall: boolean;
		onConfirm: () => void;
		onCancel: () => void;
	} = $props();
</script>

<ReviewDialog
	{open}
	titleId="install-dialog-title"
	title={`Install ${familyName}?`}
	message={`FontNest will download and verify ${fileCount} ${fileCount === 1 ? 'file' : 'files'}, then register them for your Windows account.`}
	note={duplicatesLocalFamily
		? `A family named ${familyName} is already on this computer from another source. Installing adds FontNest’s copy beside it, and apps may pick either one.`
		: ''}
	facts={[
		{ label: 'Source', value: 'Google Fonts' },
		{ label: 'Licence', value: license },
		{ label: 'Scope', value: 'Current user' },
		{ label: 'Download', value: formatDownloadSize(downloadBytes) }
	]}
	confirmLabel="Install font files"
	busyLabel="Installing securely…"
	busy={installing}
	confirmDisabled={!canInstall}
	{onConfirm}
	{onCancel}
/>
