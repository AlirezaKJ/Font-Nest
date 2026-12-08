import { describe, expect, it } from 'vitest';

import type { LedgerRebuildPlan } from '$lib/bindings/LedgerRebuildPlan';
import type { LedgerRebuildReport } from '$lib/bindings/LedgerRebuildReport';

import { rebuildLines, rebuiltMessage, savedCopyWhen } from './ledger-rebuild';

function plan(overrides: Partial<LedgerRebuildPlan> = {}): LedgerRebuildPlan {
	return {
		planId: 'rebuild:0123456789abcdef0123456789abcdef',
		savedCopyAt: 1_796_500_000,
		installed: 12,
		adopted: 0,
		leftOut: 0,
		unproven: 0,
		setAside: 0,
		setAsideLeftOut: 0,
		...overrides
	};
}

const when = () => '5 December 2026 at 14:32';

function report(overrides: Partial<LedgerRebuildReport> = {}): LedgerRebuildReport {
	return {
		installed: 12,
		setAside: 0,
		status: {
			writable: true,
			reason: null,
			platform: 'windows',
			recoveredOperations: 0,
			quarantinedOperations: 0
		},
		...overrides
	};
}

describe('what a rebuild would record', () => {
	it('says where it starts from and what it will list, and nothing that does not apply', () => {
		expect(rebuildLines(plan(), when)).toEqual([
			'It starts from the copy FontNest saved on 5 December 2026 at 14:32.',
			'12 fonts will be listed as installed by FontNest.'
		]);
	});

	it('says so when there is no saved copy to start from', () => {
		expect(rebuildLines(plan({ savedCopyAt: null, installed: 2, adopted: 2 }), when)).toEqual([
			'No saved copy of the ledger passes its checks, so this starts from your font folder alone.',
			'2 fonts will be listed as installed by FontNest.',
			'Each one is a file in your font folder that shows FontNest installed it.'
		]);
	});

	it('says an empty ledger is what it will be', () => {
		expect(rebuildLines(plan({ savedCopyAt: null, installed: 0 }), when)[1]).toBe(
			'No font will be listed as installed by FontNest.'
		);
	});

	it('names every font it found that the saved copy does not list', () => {
		expect(rebuildLines(plan({ adopted: 3 }), when)[2]).toBe(
			'3 of them are not in the saved copy. FontNest found them in your font folder, and each file shows FontNest installed it.'
		);
		expect(rebuildLines(plan({ adopted: 1 }), when)[2]).toBe(
			'1 of them is not in the saved copy. FontNest found it in your font folder, and the file itself shows FontNest installed it.'
		);
	});

	it('names what is left out, and what is left where it is', () => {
		const lines = rebuildLines(
			plan({ leftOut: 2, unproven: 1, setAside: 4, setAsideLeftOut: 1 }),
			when
		);

		expect(lines.slice(2)).toEqual([
			'2 fonts in the saved copy are gone or changed, so they are left out.',
			'1 file in your font folder has a FontNest name but could not be shown to be FontNest’s. It stays where it is and is not listed.',
			'4 removed fonts are still set aside and can be put back.',
			'1 set-aside copy is gone or changed and will no longer be offered.'
		]);
	});

	it('keeps a single font, file and copy in the singular', () => {
		const lines = rebuildLines(
			plan({ installed: 1, leftOut: 1, unproven: 2, setAside: 1, setAsideLeftOut: 2 }),
			when
		);

		expect(lines.slice(1)).toEqual([
			'1 font will be listed as installed by FontNest.',
			'1 font in the saved copy is gone or changed, so it is left out.',
			'2 files in your font folder have a FontNest name but could not be shown to be FontNest’s. They stay where they are and are not listed.',
			'1 removed font is still set aside and can be put back.',
			'2 set-aside copies are gone or changed and will no longer be offered.'
		]);
	});

	it('writes the moment a copy was saved as a date and a time', () => {
		// The wording belongs to the reader's locale. What matters is that it is that moment.
		expect(savedCopyWhen(Date.UTC(2026, 11, 5, 12, 0) / 1000)).toContain('2026');
	});
});

describe('what a finished rebuild says', () => {
	it('says how many fonts are listed and that fonts can be changed again', () => {
		expect(rebuiltMessage(report())).toEqual({
			message:
				'The font ledger was rebuilt and lists 12 fonts. Installing and removing fonts work again.',
			tone: 'success'
		});
	});

	it('says so when the rebuilt ledger lists nothing', () => {
		expect(rebuiltMessage(report({ installed: 0 })).message).toBe(
			'The font ledger was rebuilt and lists no fonts. Installing and removing fonts work again.'
		);
	});

	it('does not promise fonts can be changed when the session still says no', () => {
		expect(
			rebuiltMessage(
				report({
					installed: 1,
					status: {
						writable: false,
						reason: 'managedFolderUnusable',
						platform: 'windows',
						recoveredOperations: 0,
						quarantinedOperations: 0
					}
				})
			)
		).toEqual({
			message:
				'The font ledger was rebuilt and lists 1 font. Installing and removing fonts are still switched off.',
			tone: 'error'
		});
	});
});
