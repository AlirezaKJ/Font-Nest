<script lang="ts">
	import Icon from './Icon.svelte';

	/**
	 * The dialog a person reads before FontNest changes the fonts on their computer.
	 *
	 * It is one of the surfaces no theme, layout or mod may hide or restyle, so it is one
	 * component: every place that asks before installing or removing shows the same thing. It
	 * takes plain values and draws them itself; nothing from a caller is rendered as markup.
	 */
	let {
		open,
		titleId,
		title,
		message,
		note = '',
		facts,
		confirmLabel,
		busyLabel,
		busy,
		confirmDisabled = false,
		onConfirm,
		onCancel
	}: {
		open: boolean;
		titleId: string;
		title: string;
		/** What will happen, in a sentence or two. */
		message: string;
		/** Something worth a moment's thought before confirming. Left out when there is nothing. */
		note?: string;
		facts: { label: string; value: string }[];
		confirmLabel: string;
		/** What the confirm button says while the operation runs. */
		busyLabel: string;
		/** The operation is running: the dialog cannot be dismissed out from under it. */
		busy: boolean;
		confirmDisabled?: boolean;
		onConfirm: () => void;
		onCancel: () => void;
	} = $props();

	let dialog = $state<HTMLDialogElement>();

	$effect(() => {
		if (!dialog) return;
		if (open && !dialog.open) dialog.showModal();
		else if (!open && dialog.open) dialog.close();
	});
</script>

<dialog
	bind:this={dialog}
	class="review-dialog"
	aria-labelledby={titleId}
	onclose={() => {
		if (open) onCancel();
	}}
	oncancel={(event) => {
		if (busy) event.preventDefault();
		else onCancel();
	}}
	onclick={(event) => {
		if (event.target === dialog && !busy) onCancel();
	}}
>
	<div class="dialog-icon"><Icon name="font" size={20} /></div>
	<h2 id={titleId}>{title}</h2>
	<p>{message}</p>
	{#if note}
		<p class="dialog-note">
			<Icon name="alert" size={15} />
			<span>{note}</span>
		</p>
	{/if}
	<dl>
		{#each facts as fact (fact.label)}
			<div>
				<dt>{fact.label}</dt>
				<dd>{fact.value}</dd>
			</div>
		{/each}
	</dl>
	<div class="dialog-actions">
		<button type="button" disabled={busy} onclick={onCancel}>Cancel</button>
		<button
			type="button"
			class="confirm-action"
			disabled={busy || confirmDisabled}
			onclick={onConfirm}
		>
			{busy ? busyLabel : confirmLabel}
		</button>
	</div>
</dialog>

<style>
	.review-dialog {
		position: fixed;
		top: 50%;
		left: 50%;
		z-index: var(--z-modal);
		width: min(460px, calc(100vw - 32px));
		max-height: calc(100dvh - 32px);
		margin: 0;
		padding: 24px;
		overflow-y: auto;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-lg);
		color: var(--color-text);
		background: var(--color-raised);
		box-shadow: var(--shadow-floating);
		transform: translate(-50%, -50%);
		overscroll-behavior: contain;
	}

	.review-dialog::backdrop {
		background: color-mix(in srgb, var(--color-bg) 72%, transparent);
		backdrop-filter: blur(5px);
	}

	.dialog-icon {
		display: grid;
		width: 40px;
		height: 40px;
		place-items: center;
		margin-bottom: 16px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		background: var(--color-panel);
	}

	.review-dialog h2 {
		margin-bottom: 7px;
		font-size: var(--text-heading-sm);
	}

	.review-dialog > p {
		color: var(--color-muted);
		font-size: var(--text-body-sm);
		line-height: 1.5;
	}

	.review-dialog > .dialog-note {
		display: flex;
		align-items: flex-start;
		gap: var(--space-sm);
		margin: 12px 0 0;
		color: var(--color-warning);
	}

	.dialog-note span {
		color: var(--color-text);
	}

	/* Optically centered on the first line of the note. */
	.dialog-note :global(svg) {
		flex: none;
		margin-top: 2px;
	}

	.review-dialog dl {
		display: grid;
		gap: var(--space-sm);
		margin: 18px 0 0;
		padding: 14px 0;
		border-top: 1px solid var(--color-border);
		border-bottom: 1px solid var(--color-border);
	}

	.review-dialog dl div {
		display: flex;
		justify-content: space-between;
		gap: var(--space-xl);
		font-size: var(--text-body-sm);
	}

	.review-dialog dt {
		color: var(--color-muted);
	}

	.review-dialog dd {
		margin: 0;
		font-weight: 650;
	}

	.dialog-actions {
		display: flex;
		justify-content: flex-end;
		gap: 9px;
		margin-top: 20px;
	}

	.dialog-actions button {
		display: inline-flex;
		min-height: 36px;
		align-items: center;
		justify-content: center;
		padding: 0 12px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-text);
		background: var(--color-control);
		font-size: var(--text-label);
		font-weight: 650;
		cursor: pointer;
	}

	.dialog-actions button:disabled {
		cursor: default;
		opacity: 0.5;
	}

	.dialog-actions button:focus-visible {
		outline: 2px solid var(--color-focus);
		outline-offset: 2px;
	}

	.dialog-actions .confirm-action {
		border-color: var(--color-accent);
		color: var(--color-accent-ink);
		background: var(--color-accent);
	}
</style>
