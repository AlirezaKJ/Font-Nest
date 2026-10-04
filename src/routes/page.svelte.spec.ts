import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { describe, expect, it } from 'vitest';

import Page from './+page.svelte';

/**
 * The shortcuts and the search box live in different files, joined by a selector string that no
 * compiler reads. A rename broke that join and nothing noticed: the app compiled, every test
 * passed, and pressing the key simply did nothing. These press the keys.
 */

/** Mounts the app and waits for the catalogue to arrive. */
async function app() {
	const view = render(Page);
	await screen.findByRole('heading', { name: 'Your fonts' });
	return view;
}

function searchBox(): HTMLInputElement {
	const box = document.querySelector<HTMLInputElement>('[data-font-search]');
	if (!box) throw new Error('the app rendered no search box');
	return box;
}

describe('the keys that reach the search box', () => {
	it('focuses the search box when / is pressed', async () => {
		await app();
		expect(document.activeElement).not.toBe(searchBox());

		await fireEvent.keyDown(document.body, { key: '/' });

		await waitFor(() => expect(document.activeElement).toBe(searchBox()));
	});

	// Otherwise the shortcut would eat the slash of anyone typing one into a field. Asserting focus
	// is not enough here: the box the shortcut focuses is the box being typed into, so the guard
	// could be gone and focus would look unchanged. What tells them apart is preventDefault, which
	// is what would stop the character being typed; fireEvent reports it by returning false.
	it('leaves / alone while something is being typed into', async () => {
		await app();
		const box = searchBox();
		box.focus();

		const delivered = await fireEvent.keyDown(box, { key: '/' });

		expect(delivered).toBe(true);
		expect(document.activeElement).toBe(box);
	});

	it('clears the search on Escape and puts the cursor back in the box', async () => {
		await app();
		const box = searchBox();
		await fireEvent.input(box, { target: { value: 'mono' } });
		await waitFor(() => expect(box.value).toBe('mono'));

		await fireEvent.keyDown(document.body, { key: 'Escape' });

		await waitFor(() => expect(box.value).toBe(''));
		await waitFor(() => expect(document.activeElement).toBe(box));
	});

	// Escape is also how dialogs close, so it must not fire when there is nothing to clear.
	it('does nothing on Escape when the search is already empty', async () => {
		await app();
		const box = searchBox();
		expect(box.value).toBe('');

		await fireEvent.keyDown(document.body, { key: 'Escape' });

		expect(document.activeElement).not.toBe(box);
	});
});

describe('searching from the title bar', () => {
	it('narrows the library to what was typed', async () => {
		await app();
		const rows = () =>
			[...document.querySelectorAll('.specimen-toggle .family-line strong')].map(
				(name) => name.textContent
			);
		expect(rows().length).toBeGreaterThan(1);

		await fireEvent.input(searchBox(), { target: { value: 'consolas' } });

		await waitFor(() => expect(rows()).toEqual(['Consolas']));
	});

	it('says so rather than emptying the list when nothing matches', async () => {
		await app();

		await fireEvent.input(searchBox(), { target: { value: 'no-such-family' } });

		expect(await screen.findByRole('heading', { name: 'No families match' })).toBeDefined();
	});

	it('clears the search from the button beside it', async () => {
		await app();
		await fireEvent.input(searchBox(), { target: { value: 'consolas' } });

		const clear = await screen.findByRole('button', { name: 'Clear font search' });
		await fireEvent.click(clear);

		await waitFor(() => expect(searchBox().value).toBe(''));
	});
});
