import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { FontDiscardReport } from '$lib/bindings/FontDiscardReport';
import type { FontRemovalReport } from '$lib/bindings/FontRemovalReport';
import type { FontRestoreReport } from '$lib/bindings/FontRestoreReport';
import type { ManagedFontSummary } from '$lib/bindings/ManagedFontSummary';
import type { QuarantinedFontSummary } from '$lib/bindings/QuarantinedFontSummary';
import { discardManagedFont, removeManagedFont, restoreManagedFont } from '$lib/tauri/commands';

import { ManagedOperations } from './managed-operations.svelte';

vi.mock('$lib/tauri/commands', () => ({
	removeManagedFont: vi.fn(),
	restoreManagedFont: vi.fn(),
	discardManagedFont: vi.fn()
}));

/** An answer from Rust that arrives when the test says so. */
function answer<T>() {
	let resolve!: (value: T) => void;
	let reject!: (reason: unknown) => void;
	const promise = new Promise<T>((onResolve, onReject) => {
		resolve = onResolve;
		reject = onReject;
	});
	return { promise, resolve, reject };
}

function installed(displayName: string): ManagedFontSummary {
	return {
		id: `google-fonts:${displayName}`,
		provider: 'google-fonts',
		familyName: 'Inter',
		displayName,
		imported: false
	};
}

function setAside(displayName: string): QuarantinedFontSummary {
	return {
		...installed(displayName),
		copyId: `copy:${displayName}`,
		removedAt: 1_790_000_000,
		sizeBytes: 42_000
	};
}

const REMOVED: FontRemovalReport = { removed: true, alreadyRemoved: false, refused: null };

function operations() {
	const host = {
		toast: vi.fn(),
		refreshInventory: vi.fn(async () => {}),
		refreshCatalogue: vi.fn(async () => {})
	};
	return { host, operations: new ManagedOperations(host) };
}

beforeEach(() => {
	vi.mocked(removeManagedFont).mockReset();
	vi.mocked(restoreManagedFont).mockReset();
	vi.mocked(discardManagedFont).mockReset();
});

describe('asking for several fonts at once', () => {
	// This is what used to fail without a word: while one font was busy, a click on any other font
	// was dropped and nothing said so.
	it('sends every request without waiting for the one before it', async () => {
		const { host, operations: managed } = operations();
		const first = answer<FontRemovalReport>();
		const second = answer<FontRemovalReport>();
		vi.mocked(removeManagedFont)
			.mockReturnValueOnce(first.promise)
			.mockReturnValueOnce(second.promise);

		const removals = [
			managed.remove(installed('Inter Bold')),
			managed.remove(installed('Inter Thin'))
		];

		expect(vi.mocked(removeManagedFont).mock.calls).toEqual([
			['google-fonts:Inter Bold'],
			['google-fonts:Inter Thin']
		]);
		expect([...managed.pending.keys()]).toEqual([
			'google-fonts:Inter Bold',
			'google-fonts:Inter Thin'
		]);

		first.resolve(REMOVED);
		await removals[0];
		expect([...managed.pending.keys()]).toEqual(['google-fonts:Inter Thin']);

		second.resolve(REMOVED);
		await removals[1];
		expect(managed.pending.size).toBe(0);
		expect(host.toast).toHaveBeenCalledWith('Inter Bold removed and set aside.', 'success');
		expect(host.toast).toHaveBeenCalledWith('Inter Thin removed and set aside.', 'success');
	});

	it('takes a second click on a busy font as the first click again', async () => {
		const { operations: managed } = operations();
		const pending = answer<FontRestoreReport>();
		vi.mocked(restoreManagedFont).mockReturnValue(pending.promise);

		const restoring = managed.restore(setAside('Inter Bold'));
		await managed.restore(setAside('Inter Bold'));
		await managed.discard(setAside('Inter Bold'));

		expect(restoreManagedFont).toHaveBeenCalledTimes(1);
		expect(discardManagedFont).not.toHaveBeenCalled();
		expect(managed.pending.get('google-fonts:Inter Bold')).toBe('restore');

		pending.resolve({ alreadyRestored: false });
		await restoring;
	});

	it('reads the catalogue once for a run of operations, after the last of them', async () => {
		const { host, operations: managed } = operations();
		const first = answer<FontRemovalReport>();
		const second = answer<FontRemovalReport>();
		vi.mocked(removeManagedFont)
			.mockReturnValueOnce(first.promise)
			.mockReturnValueOnce(second.promise);

		const removals = [
			managed.remove(installed('Inter Bold')),
			managed.remove(installed('Inter Thin'))
		];
		first.resolve(REMOVED);
		await removals[0];
		expect(host.refreshInventory).toHaveBeenCalledTimes(1);
		expect(host.refreshCatalogue).not.toHaveBeenCalled();

		second.resolve(REMOVED);
		await removals[1];
		expect(host.refreshInventory).toHaveBeenCalledTimes(2);
		expect(host.refreshCatalogue).toHaveBeenCalledTimes(1);
	});

	it('still reads the catalogue when the last of a run was refused', async () => {
		const { host, operations: managed } = operations();
		const first = answer<FontRemovalReport>();
		const second = answer<FontRemovalReport>();
		vi.mocked(removeManagedFont)
			.mockReturnValueOnce(first.promise)
			.mockReturnValueOnce(second.promise);

		const removals = [
			managed.remove(installed('Inter Bold')),
			managed.remove(installed('Inter Thin'))
		];
		first.resolve(REMOVED);
		await removals[0];
		second.reject({ code: 'font_uninstall_failed', message: 'FontNest could not.' });
		await removals[1];

		expect(host.refreshCatalogue).toHaveBeenCalledTimes(1);
	});

	it('keeps a font busy until the list has caught up with it', async () => {
		const { host, operations: managed } = operations();
		const list = answer<void>();
		host.refreshInventory.mockReturnValue(list.promise);
		vi.mocked(removeManagedFont).mockResolvedValue(REMOVED);

		const removal = managed.remove(installed('Inter Bold'));
		await vi.waitFor(() => expect(host.refreshInventory).toHaveBeenCalled());
		expect(managed.pending.has('google-fonts:Inter Bold')).toBe(true);

		list.resolve();
		await removal;
		expect(managed.pending.has('google-fonts:Inter Bold')).toBe(false);
	});
});

describe('naming the copy that was asked about', () => {
	it('puts back and deletes the copy on screen', async () => {
		const { operations: managed } = operations();
		vi.mocked(restoreManagedFont).mockResolvedValue({ alreadyRestored: false });
		vi.mocked(discardManagedFont).mockResolvedValue({
			freedBytes: 42_000,
			alreadyDeleted: false
		});

		await managed.restore(setAside('Inter Bold'));
		await managed.discard(setAside('Inter Thin'));

		expect(restoreManagedFont).toHaveBeenCalledWith(
			'google-fonts:Inter Bold',
			'copy:Inter Bold'
		);
		expect(discardManagedFont).toHaveBeenCalledWith(
			'google-fonts:Inter Thin',
			'copy:Inter Thin'
		);
	});
});

describe('asking for something that is already done', () => {
	it('says so rather than reporting an error', async () => {
		const { host, operations: managed } = operations();
		vi.mocked(removeManagedFont).mockResolvedValue({
			removed: false,
			alreadyRemoved: true,
			refused: null
		});
		vi.mocked(restoreManagedFont).mockResolvedValue({ alreadyRestored: true });
		vi.mocked(discardManagedFont).mockResolvedValue({
			freedBytes: 0,
			alreadyDeleted: true
		} satisfies FontDiscardReport);

		await managed.remove(installed('Inter Bold'));
		await managed.restore(setAside('Inter Thin'));
		await managed.discard(setAside('Inter Black'));

		expect(host.toast.mock.calls).toEqual([
			['Inter Bold was already removed.', 'success'],
			['Inter Thin was already put back.', 'success'],
			['Inter Black was already deleted.', 'success']
		]);
		expect(managed.problems.size).toBe(0);
	});
});

describe('saying why something did not happen', () => {
	it('keeps the reason beside the font after later toasts have replaced it', async () => {
		const { host, operations: managed } = operations();
		vi.mocked(removeManagedFont)
			.mockResolvedValueOnce({
				removed: false,
				alreadyRemoved: false,
				refused: {
					artifactId: 'gf:inter:bold',
					displayName: 'Inter Bold',
					reason: 'unfinished'
				}
			})
			.mockResolvedValueOnce(REMOVED);

		await managed.remove(installed('Inter Bold'));
		await managed.remove(installed('Inter Thin'));

		expect(host.toast.mock.lastCall).toEqual(['Inter Thin removed and set aside.', 'success']);
		expect(managed.problems.get('google-fonts:Inter Bold')).toContain('Restart FontNest');
	});

	it('names the font, shows the reason and reads the list again when Rust refuses', async () => {
		const { host, operations: managed } = operations();
		vi.mocked(discardManagedFont).mockRejectedValue({
			code: 'set_aside_copy_missing',
			message: 'That set-aside copy is no longer there.'
		});

		await managed.discard(setAside('Inter Bold'));

		expect(host.toast).toHaveBeenCalledWith(
			'Inter Bold: That set-aside copy is no longer there.',
			'error'
		);
		expect(managed.problems.get('google-fonts:Inter Bold')).toBe(
			'That set-aside copy is no longer there.'
		);
		expect(host.refreshInventory).toHaveBeenCalledTimes(1);
		expect(host.refreshCatalogue).not.toHaveBeenCalled();
		expect(managed.pending.size).toBe(0);
	});

	it('forgets an old reason when the font is tried again, or the list is opened afresh', async () => {
		const { operations: managed } = operations();
		vi.mocked(restoreManagedFont)
			.mockRejectedValueOnce({ message: 'Not this time.' })
			.mockResolvedValueOnce({ alreadyRestored: false })
			.mockRejectedValueOnce({ message: 'Not this time either.' });

		await managed.restore(setAside('Inter Bold'));
		expect(managed.problems.size).toBe(1);
		await managed.restore(setAside('Inter Bold'));
		expect(managed.problems.size).toBe(0);

		await managed.restore(setAside('Inter Bold'));
		expect(managed.problems.size).toBe(1);
		managed.forgetProblems();
		expect(managed.problems.size).toBe(0);
	});
});
