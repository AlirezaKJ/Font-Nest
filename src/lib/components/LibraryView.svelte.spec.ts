import { fireEvent, render, screen, within } from '@testing-library/svelte';
import { tick } from 'svelte';
import type { ComponentProps } from 'svelte';
import { describe, expect, it, vi } from 'vitest';

import type { FontCatalogue } from '$lib/bindings/FontCatalogue';
import type { FontFamilySummary } from '$lib/bindings/FontFamilySummary';
import { NO_FILTERS, filterFamilies } from '$lib/library/filters';
import { LibrarySettings } from '$lib/library/settings.svelte';

import LibraryView from './LibraryView.svelte';

/**
 * The library is the view FontNest opens on, and it was 400 lines of markup inside the route with
 * nothing covering it. These check what it shows for a given catalogue, and that each of its empty
 * states says something a person can act on rather than nothing at all.
 */

function family(name: string, overrides: Partial<FontFamilySummary> = {}): FontFamilySummary {
	return {
		id: `family:${name}`,
		name,
		faceCount: 2,
		fileCount: 2,
		styles: ['Regular', 'Bold'],
		weights: [400, 700],
		formats: ['TrueType'],
		origins: ['userInstalled'],
		monospaced: false,
		variable: false,
		hasConflict: false,
		faces: [],
		...overrides
	};
}

function catalogue(families: FontFamilySummary[]): FontCatalogue {
	return {
		families,
		familyCount: families.length,
		faceCount: families.reduce((total, entry) => total + entry.faceCount, 0),
		conflictCount: 0,
		scanDurationMs: 42
	};
}

const FAMILIES = [family('Cardo'), family('Inter'), family('Roboto Mono', { monospaced: true })];

function mount(
	overrides: Partial<ComponentProps<typeof LibraryView>> = {},
	settings: LibrarySettings = new LibrarySettings()
) {
	const spies = {
		onClearFilter: vi.fn(),
		onClearFilters: vi.fn(),
		onResetAll: vi.fn(),
		onUpdateFilter: vi.fn(),
		onUpdateSearch: vi.fn(),
		onSetPreviewText: vi.fn(),
		onRefreshCatalogue: vi.fn(),
		onImport: vi.fn(),
		onPreviewFile: vi.fn(),
		onOpenFamilyPreview: vi.fn(),
		onToggleFamily: vi.fn(),
		onTogglePinned: vi.fn(),
		onReviewConflict: vi.fn(),
		onToggleControls: vi.fn()
	};
	const result = render(LibraryView, {
		library: settings,
		catalogue: catalogue(FAMILIES),
		catalogueMode: 'native',
		loading: false,
		errorMessage: null,
		prefersReducedMotion: true,
		density: 'comfortable',
		previewText: '',
		pinnedFamilyIds: [],
		selectedFamilyId: null,
		filteredFamilies: filterFamilies(FAMILIES, '', NO_FILTERS, 'name-asc'),
		controlsCollapsed: false,
		libraryScrollElement: undefined,
		familyMenu: () => ({ entries: [] }),
		faceMenu: () => ({ entries: [] }),
		...spies,
		...overrides
	});
	return { ...spies, container: result.container, settings };
}

describe('the library view', () => {
	it('lists every family it was given, in the order it was given them', () => {
		const { container } = mount();

		const names = [...container.querySelectorAll('.specimen-toggle .family-line strong')].map(
			(name) => name.textContent
		);
		expect(names).toEqual(['Cardo', 'Inter', 'Roboto Mono']);
	});

	it('says how much is installed, and how much of it is being shown', () => {
		const { container } = mount();

		expect(screen.getByRole('heading', { name: 'Your fonts' })).toBeDefined();
		expect(container.querySelector('.catalogue-summary')?.textContent).toContain('3 families');
	});

	// The search box is the title bar's, so this line is what tells somebody a search or a filter is
	// hiding part of the library.
	it('says how much of the library a search or filter is showing', () => {
		const { container } = mount({ filteredFamilies: [FAMILIES[2]] });

		expect(
			container.querySelector('.catalogue-summary')?.textContent?.replace(/\s+/g, ' ')
		).toContain('1 of 3 families');
	});

	// Showing nothing with no explanation is the one outcome none of these states may produce.
	it('explains an empty catalogue and offers a way on', () => {
		const spies = mount({ catalogue: catalogue([]), filteredFamilies: [] });

		expect(screen.getByRole('heading', { name: 'No installed fonts found' })).toBeDefined();
		screen.getByRole('button', { name: 'Preview a font file' }).click();
		expect(spies.onPreviewFile).toHaveBeenCalledOnce();
	});

	it('tells a failed scan apart from an empty one, and offers to scan again', () => {
		const spies = mount({ errorMessage: 'the font folder could not be read' });

		expect(screen.getByRole('alert').textContent).toContain(
			'the font folder could not be read'
		);
		screen.getByRole('button', { name: 'Scan again' }).click();
		expect(spies.onRefreshCatalogue).toHaveBeenCalledOnce();
	});

	// A search that matches nothing is not the same as owning no fonts, and the wording is the only
	// thing telling somebody how to get back. A rename once replaced the word "search" here with a
	// property path and nothing noticed, because this state only renders when a search fails.
	it('says when a search has hidden everything, and how to undo it', () => {
		const searched = new LibrarySettings();
		searched.setSearch('nothing-matches-this');
		searched.setFilter('format', 'WOFF2');
		mount({ filteredFamilies: [] }, searched);

		expect(screen.getByRole('heading', { name: 'No families match' })).toBeDefined();
		expect(
			screen.getByText('Try a shorter search, or remove one of the active filters.')
		).toBeDefined();

		screen.getByRole('button', { name: 'Clear search and filters' }).click();
		expect(searched.search).toBe('');
		expect(searched.filters.format).toBe('all');
	});

	it('shows only as much of a long list as the display limit allows', () => {
		const many = Array.from({ length: 30 }, (_, index) =>
			family(`Family ${String(index).padStart(2, '0')}`)
		);
		const limited = new LibrarySettings();
		limited.displayLimit = 10;
		mount({ catalogue: catalogue(many), filteredFamilies: many }, limited);

		expect(screen.getAllByRole('button', { name: /^Family \d\d/ })).toHaveLength(10);
		// The row that offers the rest has to say how many are left, or the list looks truncated.
		expect(screen.getByText(/of 30/)).toBeDefined();
	});

	it('asks the route to open a family rather than deciding by itself', () => {
		const spies = mount();

		screen.getAllByRole('button', { name: /Cardo/ })[0].click();
		expect(spies.onToggleFamily).toHaveBeenCalledWith('family:Cardo');
	});
});

describe('the controls the library is driven by', () => {
	function control(name: string): HTMLElement {
		return screen.getByRole('button', { name });
	}

	// Two boxes that did the same thing was the clutter; the title bar's is the one that stays.
	it('leaves searching to the title bar', () => {
		const { container } = mount();

		expect(container.querySelector('[data-font-search]')).toBeNull();
		expect(container.querySelector('input[type="search"]')).toBeNull();
	});

	it('switches the specimen between family names and the typed text', async () => {
		const { settings } = mount();
		expect(settings.specimenMode).toBe('names');

		control('Your text').click();
		expect(settings.specimenMode).toBe('custom');

		control('Names').click();
		expect(settings.specimenMode).toBe('names');
	});

	// A greyed-out field that cannot be typed into was most of a row, so it is only there when the
	// text it holds is the one being drawn, and choosing that mode puts the cursor in it.
	it('shows the preview text field only for your own text, ready to type', async () => {
		const spies = mount();
		expect(screen.queryByRole('textbox', { name: 'Preview text' })).toBeNull();

		control('Your text').click();
		const field = await screen.findByRole('textbox', { name: 'Preview text' });
		await tick();
		expect(document.activeElement).toBe(field);

		await fireEvent.input(field, { target: { value: 'Hamburgefonstiv' } });
		expect(spies.onSetPreviewText).toHaveBeenCalledWith('Hamburgefonstiv');
	});

	// Reset is the way out of a search that has gone wrong, so it has to be there exactly when
	// there is something to undo, and not sit greyed out the rest of the time.
	it('offers Reset all only once something has been changed', async () => {
		const settings = new LibrarySettings();
		mount({}, settings);
		expect(screen.queryByRole('button', { name: 'Reset all' })).toBeNull();

		settings.setSearch('inter');
		await tick();

		control('Reset all').click();
		expect(settings.search).toBe('');
		expect(settings.isDirty).toBe(false);
		await tick();
		expect(screen.queryByRole('button', { name: 'Reset all' })).toBeNull();
	});

	// Each filter is its own row now, so the row is what names an active choice, and Clear is only
	// offered while there is something to clear.
	it('names an active filter on its own row and clears it from the panel', () => {
		const settings = new LibrarySettings();
		settings.setFilter('origin', 'userInstalled');
		mount({}, settings);

		expect(screen.getByRole('button', { name: 'Origin Installed' })).toBeDefined();
		screen.getByRole('button', { name: 'Clear filters' }).click();

		expect(settings.filters.origin).toBe('all');
	});

	it('offers Clear only while a filter is on', () => {
		mount();

		expect(screen.queryByRole('button', { name: 'Clear filters' })).toBeNull();
	});

	it('shows more of the list when asked, and says how much is left', () => {
		const many = Array.from({ length: 300 }, (_, index) =>
			family(`Family ${String(index).padStart(3, '0')}`)
		);
		const settings = new LibrarySettings();
		mount({ catalogue: catalogue(many), filteredFamilies: many }, settings);
		expect(settings.displayLimit).toBe(120);

		screen.getByRole('button', { name: /more$/ }).click();

		expect(settings.displayLimit).toBe(240);
	});
});

describe('moving through the rows from the keyboard', () => {
	// The row to focus is found with document.querySelectorAll('.specimen-toggle'), the same shape
	// of string contract that broke the / shortcut twice. Nothing but pressing the keys checks it.
	function rows(): HTMLButtonElement[] {
		return [...document.querySelectorAll<HTMLButtonElement>('.specimen-toggle')];
	}

	it('walks down and back up with the arrow keys', async () => {
		mount();
		const [first, second] = rows();
		first.focus();

		await fireEvent.keyDown(first, { key: 'ArrowDown' });
		expect(document.activeElement).toBe(second);

		await fireEvent.keyDown(second, { key: 'ArrowUp' });
		expect(document.activeElement).toBe(first);
	});

	it('jumps to the last row and back to the first', async () => {
		mount();
		const all = rows();
		all[0].focus();

		await fireEvent.keyDown(all[0], { key: 'End' });
		expect(document.activeElement).toBe(all[all.length - 1]);

		await fireEvent.keyDown(all[all.length - 1], { key: 'Home' });
		expect(document.activeElement).toBe(all[0]);
	});

	// Arrowing past either end should stay put rather than wrap or lose focus entirely.
	it('stops at the ends instead of wrapping', async () => {
		mount();
		const all = rows();
		all[0].focus();
		await fireEvent.keyDown(all[0], { key: 'ArrowUp' });
		expect(document.activeElement).toBe(all[0]);

		const last = all[all.length - 1];
		last.focus();
		await fireEvent.keyDown(last, { key: 'ArrowDown' });
		expect(document.activeElement).toBe(last);
	});
});

describe('the specimen sliders and the menus', () => {
	it('sends both slider positions to the settings', async () => {
		const { settings } = mount();

		await fireEvent.input(screen.getByLabelText('Size'), { target: { value: '140' } });
		expect(settings.specimenSize).toBe(140);

		await fireEvent.input(screen.getByLabelText('Weight'), { target: { value: '700' } });
		expect(settings.specimenWeight).toBe(700);
	});

	// These two menus are native popovers, which jsdom does not open, and opening them is the child
	// component's business anyway. What the rename touched is what happens when an option is
	// chosen, so the options are reached where they already are in the DOM.
	it('reorders the list from the sort menu', async () => {
		const { settings } = mount();
		expect(settings.sortOrder).toBe('name-asc');

		await fireEvent.click(screen.getByRole('option', { name: /Most styles/, hidden: true }));

		expect(settings.sortOrder).toBe('styles');
	});

	it('sets a filter from its own menu', async () => {
		const { settings } = mount();

		// The trigger names the list it opens, which is how the options are reached here.
		const trigger = screen.getByRole('button', { name: 'Origin Anywhere' });
		const origin = document.getElementById(trigger.getAttribute('aria-controls') ?? '');
		if (!origin) throw new Error('the Origin trigger names no menu');
		await fireEvent.click(
			within(origin).getByRole('option', { name: /^Installed/, hidden: true })
		);

		expect(settings.filters.origin).toBe('userInstalled');
	});
});

describe('the controls panel', () => {
	it('folds from its edge handle, through the route', () => {
		const spies = mount();

		screen.getByRole('button', { name: 'Collapse controls panel' }).click();

		expect(spies.onToggleControls).toHaveBeenCalledOnce();
	});

	// Folded, the title and the controls are out of the way, but the actions stay one click away
	// and the rail still says how many filters are narrowing the list.
	it('keeps the actions and the filter count on the rail once folded', () => {
		const settings = new LibrarySettings();
		settings.setFilter('origin', 'userInstalled');
		const spies = mount({ controlsCollapsed: true }, settings);

		expect(screen.queryByRole('button', { name: 'Clear filters' })).toBeNull();
		expect(
			screen
				.getByRole('button', { name: 'Filters: Installed (1 on)' })
				.getAttribute('aria-expanded')
		).toBe('false');

		screen.getByRole('button', { name: 'Import fonts' }).click();
		expect(spies.onImport).toHaveBeenCalledOnce();
	});

	it('opens again from a rail button, at the part that was asked for', async () => {
		const spies = mount({ controlsCollapsed: true });

		screen.getByRole('button', { name: 'Sort' }).click();

		expect(spies.onToggleControls).toHaveBeenCalledOnce();
	});
});
