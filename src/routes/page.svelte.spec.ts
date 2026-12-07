import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { beforeEach, describe, expect, it, onTestFinished } from 'vitest';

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

	// Discover lost its own search box, so the title bar's has to search Google Fonts while Discover
	// is open, and hand the library's query back untouched when it is not.
	it('searches Google Fonts while Discover is open', async () => {
		// jsdom has no IntersectionObserver, which Discover uses to load previews as rows scroll in.
		// Only this global is put back afterwards: unstubbing all of them would take matchMedia too.
		const original = Object.getOwnPropertyDescriptor(globalThis, 'IntersectionObserver');
		Object.defineProperty(globalThis, 'IntersectionObserver', {
			configurable: true,
			writable: true,
			value: class {
				observe() {}
				unobserve() {}
				disconnect() {}
			}
		});
		onTestFinished(() => {
			if (original) Object.defineProperty(globalThis, 'IntersectionObserver', original);
			else Reflect.deleteProperty(globalThis, 'IntersectionObserver');
		});
		await app();
		await fireEvent.input(searchBox(), { target: { value: 'consolas' } });

		const primary = within(screen.getByRole('navigation', { name: 'Primary' }));
		await fireEvent.click(primary.getByRole('button', { name: /^Discover/ }));
		await waitFor(() => expect(searchBox().placeholder).toBe('Search Google Fonts'));
		expect(searchBox().value).toBe('');

		await fireEvent.input(searchBox(), { target: { value: 'mono' } });
		const discovered = () =>
			[...document.querySelectorAll('.discover-view .family-line strong')].map(
				(name) => name.textContent
			);
		await waitFor(() => expect(discovered()).toEqual(['JetBrains Mono']));

		await fireEvent.click(primary.getByRole('button', { name: /^Library/ }));
		await waitFor(() => expect(searchBox().value).toBe('consolas'));
	});
});

/**
 * Discover loads previews as rows scroll in and the inspector watches what is under its sticky
 * bar, both with an IntersectionObserver jsdom does not have. Only this global is put back
 * afterwards: unstubbing all of them would take matchMedia too.
 */
function stubIntersectionObserver() {
	const original = Object.getOwnPropertyDescriptor(globalThis, 'IntersectionObserver');
	Object.defineProperty(globalThis, 'IntersectionObserver', {
		configurable: true,
		writable: true,
		value: class {
			observe() {}
			unobserve() {}
			disconnect() {}
		}
	});
	onTestFinished(() => {
		if (original) Object.defineProperty(globalThis, 'IntersectionObserver', original);
		else Reflect.deleteProperty(globalThis, 'IntersectionObserver');
	});
}

/** Opens Discover, opens a family's details there, and presses Open preview. */
async function openDiscoverPreview(familyName: string) {
	const primary = within(screen.getByRole('navigation', { name: 'Primary' }));
	await fireEvent.click(primary.getByRole('button', { name: /^Discover/ }));
	const row = await waitFor(() => {
		const toggle = [...document.querySelectorAll('.discover-view .specimen-toggle')].find(
			(candidate) => candidate.querySelector('strong')?.textContent === familyName
		);
		if (!toggle) throw new Error(`Discover lists no ${familyName}`);
		return toggle;
	});
	await fireEvent.click(row);
	await fireEvent.click(await screen.findByRole('button', { name: 'Open preview' }));
	await screen.findByRole('heading', { level: 1, name: familyName });
}

function savedPreviews() {
	return within(screen.getByRole('navigation', { name: /^Saved font previews/ }));
}

/** The view itself, apart from the sidebar, which has a Discover button of its own. */
function mainView() {
	return within(screen.getByRole('main'));
}

describe('a Discover family as a saved preview', () => {
	// Saved previews are kept between launches, which in a browser means between tests.
	beforeEach(() => localStorage.clear());

	it('opens in the inspector and takes a tab that says it is not installed', async () => {
		stubIntersectionObserver();
		await app();

		await openDiscoverPreview('JetBrains Mono');

		expect(document.querySelector('.fact-chips li')?.textContent?.trim()).toBe('Not installed');
		const tab = await savedPreviews().findByRole('button', {
			name: 'JetBrains Mono, not installed'
		});
		expect(tab.getAttribute('aria-current')).toBe('page');
	});

	it('does not call a family FontNest installed not installed', async () => {
		stubIntersectionObserver();
		await app();

		await openDiscoverPreview('Inter');

		expect(document.querySelector('.fact-chips li')?.textContent?.trim()).toBe('Installed');
		expect(await savedPreviews().findByRole('button', { name: 'Inter' })).toBeTruthy();
		expect(savedPreviews().queryByRole('button', { name: /not installed/ })).toBeNull();
	});

	it('is saved from its row in Discover, which stays where it is', async () => {
		stubIntersectionObserver();
		await app();
		const primary = within(screen.getByRole('navigation', { name: 'Primary' }));
		await fireEvent.click(primary.getByRole('button', { name: /^Discover/ }));

		await fireEvent.click(
			await screen.findByRole('button', { name: 'Save JetBrains Mono to previews' })
		);

		const tab = await savedPreviews().findByRole('button', {
			name: 'JetBrains Mono, not installed'
		});
		expect(tab.getAttribute('aria-current')).toBeNull();
		expect(screen.getByRole('heading', { name: 'Discover' })).toBeTruthy();

		await fireEvent.click(
			screen.getByRole('button', { name: 'Remove JetBrains Mono from saved previews' })
		);

		await waitFor(() =>
			expect(screen.queryByRole('navigation', { name: /^Saved font previews/ })).toBeNull()
		);
	});

	it('goes back to Discover and keeps its tab, which opens it again', async () => {
		stubIntersectionObserver();
		await app();
		await openDiscoverPreview('JetBrains Mono');

		await fireEvent.click(mainView().getByRole('button', { name: 'Discover' }));
		await screen.findByRole('heading', { name: 'Discover' });
		const tab = savedPreviews().getByRole('button', { name: 'JetBrains Mono, not installed' });
		expect(tab.getAttribute('aria-current')).toBeNull();

		await fireEvent.click(tab);

		await screen.findByRole('heading', { level: 1, name: 'JetBrains Mono' });
	});

	it('returns to Discover when its open tab is closed', async () => {
		stubIntersectionObserver();
		await app();
		await openDiscoverPreview('JetBrains Mono');
		await savedPreviews().findByRole('button', { name: 'JetBrains Mono, not installed' });

		await fireEvent.click(
			screen.getByRole('button', { name: 'Close saved preview for JetBrains Mono' })
		);

		await screen.findByRole('heading', { name: 'Discover' });
		expect(screen.queryByRole('navigation', { name: /^Saved font previews/ })).toBeNull();
	});

	it('stays open when Save to sidebar is turned off, and loses only its tab', async () => {
		stubIntersectionObserver();
		await app();
		await openDiscoverPreview('JetBrains Mono');
		await savedPreviews().findByRole('button', { name: 'JetBrains Mono, not installed' });

		await fireEvent.click(screen.getByRole('button', { name: 'Saved' }));

		await waitFor(() =>
			expect(screen.queryByRole('navigation', { name: /^Saved font previews/ })).toBeNull()
		);
		expect(screen.getByRole('heading', { level: 1, name: 'JetBrains Mono' })).toBeTruthy();
		expect(screen.getByRole('button', { name: 'Save to sidebar' })).toBeTruthy();
	});

	it('shares one list with library previews, in the order they were saved', async () => {
		stubIntersectionObserver();
		await app();
		await openDiscoverPreview('JetBrains Mono');

		const primary = within(screen.getByRole('navigation', { name: 'Primary' }));
		await fireEvent.click(primary.getByRole('button', { name: /^Library/ }));
		await fireEvent.input(searchBox(), { target: { value: 'consolas' } });
		await fireEvent.click(await screen.findByRole('button', { name: /^Consolas/ }));
		await fireEvent.click(await screen.findByRole('button', { name: /Open preview/ }));
		await screen.findByRole('heading', { level: 1, name: 'Consolas' });

		const tabs = [...document.querySelectorAll('.preview-nav-open .nav-label')].map(
			(label) => label.textContent
		);
		expect(tabs).toEqual(['JetBrains Mono', 'Consolas']);
		// The library family is the one on screen now, and the only tab marked current.
		expect(
			savedPreviews().getByRole('button', { name: 'Consolas' }).getAttribute('aria-current')
		).toBe('page');
		expect(
			savedPreviews()
				.getByRole('button', { name: 'JetBrains Mono, not installed' })
				.getAttribute('aria-current')
		).toBeNull();
	});

	it('finds the installed copy in the library from an installed family’s preview', async () => {
		stubIntersectionObserver();
		await app();
		await openDiscoverPreview('Inter');

		await fireEvent.click(screen.getByRole('button', { name: 'Show in Library' }));

		await screen.findByRole('heading', { name: 'Your fonts' });
		expect(searchBox().value).toBe('Inter');
	});
});
