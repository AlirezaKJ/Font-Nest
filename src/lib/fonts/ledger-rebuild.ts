import type { LedgerRebuildPlan } from '$lib/bindings/LedgerRebuildPlan';
import type { LedgerRebuildReport } from '$lib/bindings/LedgerRebuildReport';

/**
 * The words for rebuilding a damaged font ledger.
 *
 * A rebuild only writes FontNest's own record. No font is installed, moved or removed by it, and
 * the damaged ledger is kept. Everything here exists so the person can see, before they agree,
 * exactly which fonts the new record will and will not list, and why.
 */

/** When a saved copy was written, in the reader's own date and time. */
export function savedCopyWhen(savedAtSeconds: number): string {
	return new Intl.DateTimeFormat(undefined, { dateStyle: 'long', timeStyle: 'short' }).format(
		new Date(savedAtSeconds * 1000)
	);
}

function fonts(count: number): string {
	return count === 1 ? '1 font' : `${count} fonts`;
}

/**
 * What a rebuild would record, one plain statement to a line, in the order somebody deciding
 * needs them: where it starts from, what will be listed, what will not, and what stays set aside.
 */
export function rebuildLines(
	plan: LedgerRebuildPlan,
	when: (savedAtSeconds: number) => string = savedCopyWhen
): string[] {
	const fromSavedCopy = plan.savedCopyAt !== null;
	const lines = [
		plan.savedCopyAt === null
			? 'No saved copy of the ledger passes its checks, so this starts from your font folder alone.'
			: `It starts from the copy FontNest saved on ${when(plan.savedCopyAt)}.`
	];

	lines.push(
		plan.installed === 0
			? 'No font will be listed as installed by FontNest.'
			: `${fonts(plan.installed)} will be listed as installed by FontNest.`
	);

	if (plan.adopted > 0 && fromSavedCopy) {
		lines.push(
			plan.adopted === 1
				? '1 of them is not in the saved copy. FontNest found it in your font folder, and the file itself shows FontNest installed it.'
				: `${plan.adopted} of them are not in the saved copy. FontNest found them in your font folder, and each file shows FontNest installed it.`
		);
	} else if (plan.adopted > 0) {
		lines.push(
			plan.adopted === 1
				? 'It is a file in your font folder that shows FontNest installed it.'
				: 'Each one is a file in your font folder that shows FontNest installed it.'
		);
	}

	if (plan.leftOut > 0) {
		lines.push(
			plan.leftOut === 1
				? '1 font in the saved copy is gone or changed, so it is left out.'
				: `${plan.leftOut} fonts in the saved copy are gone or changed, so they are left out.`
		);
	}

	if (plan.unproven > 0) {
		lines.push(
			plan.unproven === 1
				? '1 file in your font folder has a FontNest name but could not be shown to be FontNest’s. It stays where it is and is not listed.'
				: `${plan.unproven} files in your font folder have a FontNest name but could not be shown to be FontNest’s. They stay where they are and are not listed.`
		);
	}

	if (plan.setAside > 0) {
		lines.push(
			plan.setAside === 1
				? '1 removed font is still set aside and can be put back.'
				: `${plan.setAside} removed fonts are still set aside and can be put back.`
		);
	}

	if (plan.setAsideLeftOut > 0) {
		lines.push(
			plan.setAsideLeftOut === 1
				? '1 set-aside copy is gone or changed and will no longer be offered.'
				: `${plan.setAsideLeftOut} set-aside copies are gone or changed and will no longer be offered.`
		);
	}

	return lines;
}

/** What to say once a rebuild is done, and whether it is good news. */
export function rebuiltMessage(report: LedgerRebuildReport): {
	message: string;
	tone: 'success' | 'error';
} {
	const lists =
		report.installed === 0
			? 'The font ledger was rebuilt and lists no fonts.'
			: `The font ledger was rebuilt and lists ${fonts(report.installed)}.`;
	// The checks a start makes were made again on the new ledger. They can still say no.
	if (!report.status.writable) {
		return {
			message: `${lists} Installing and removing fonts are still switched off.`,
			tone: 'error'
		};
	}
	return { message: `${lists} Installing and removing fonts work again.`, tone: 'success' };
}
