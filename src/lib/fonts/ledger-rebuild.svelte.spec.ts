import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { LedgerRebuildPlan } from '$lib/bindings/LedgerRebuildPlan';
import type { LedgerRebuildReport } from '$lib/bindings/LedgerRebuildReport';
import { ledgerRebuildPlan, rebuildLedger } from '$lib/tauri/commands';

import { LedgerRebuild } from './ledger-rebuild.svelte';

vi.mock('$lib/tauri/commands', () => ({
	ledgerRebuildPlan: vi.fn(),
	rebuildLedger: vi.fn()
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

const PLAN: LedgerRebuildPlan = {
	planId: 'rebuild:0123456789abcdef0123456789abcdef',
	savedCopyAt: 1_796_500_000,
	installed: 3,
	adopted: 1,
	leftOut: 0,
	unproven: 0,
	setAside: 0,
	setAsideLeftOut: 0
};

const REPORT: LedgerRebuildReport = {
	installed: 3,
	setAside: 0,
	status: {
		writable: true,
		reason: null,
		platform: 'windows',
		recoveredOperations: 0,
		quarantinedOperations: 0
	}
};

function start() {
	const host = {
		toast: vi.fn(),
		refreshStorage: vi.fn(async () => {}),
		refreshCatalogue: vi.fn(async () => {})
	};
	return { host, rebuild: new LedgerRebuild(host) };
}

beforeEach(() => {
	vi.mocked(ledgerRebuildPlan).mockReset();
	vi.mocked(rebuildLedger).mockReset();
});

describe('reviewing a rebuild', () => {
	it('shows what Rust worked out and rebuilds nothing', async () => {
		const { host, rebuild } = start();
		const plan = answer<LedgerRebuildPlan>();
		vi.mocked(ledgerRebuildPlan).mockReturnValue(plan.promise);

		const reviewing = rebuild.review();
		expect(rebuild.phase).toBe('checking');
		plan.resolve(PLAN);
		await reviewing;

		expect(rebuild.phase).toBe('reviewed');
		expect(rebuild.plan).toEqual(PLAN);
		expect(rebuildLedger).not.toHaveBeenCalled();
		expect(host.toast).not.toHaveBeenCalled();
	});

	it('asks once however many times the button is pressed', async () => {
		const { rebuild } = start();
		const plan = answer<LedgerRebuildPlan>();
		vi.mocked(ledgerRebuildPlan).mockReturnValue(plan.promise);

		const first = rebuild.review();
		const second = rebuild.review();
		plan.resolve(PLAN);
		await Promise.all([first, second]);

		expect(ledgerRebuildPlan).toHaveBeenCalledTimes(1);
	});

	it('says why when the plan cannot be worked out, and reads the session again', async () => {
		const { host, rebuild } = start();
		vi.mocked(ledgerRebuildPlan).mockRejectedValue({
			code: 'managed_storage_locked',
			message: 'Another FontNest is already running and managing fonts on this computer.'
		});

		await rebuild.review();

		expect(rebuild.phase).toBe('idle');
		expect(rebuild.plan).toBeNull();
		expect(rebuild.problem).toBe(
			'Another FontNest is already running and managing fonts on this computer.'
		);
		expect(host.toast).toHaveBeenCalledWith(rebuild.problem, 'error');
		expect(host.refreshStorage).toHaveBeenCalledTimes(1);
	});

	it('is put away by Not now, with nothing rebuilt', async () => {
		const { rebuild } = start();
		vi.mocked(ledgerRebuildPlan).mockResolvedValue(PLAN);
		await rebuild.review();

		rebuild.dismiss();

		expect(rebuild.phase).toBe('idle');
		expect(rebuild.plan).toBeNull();
		expect(rebuildLedger).not.toHaveBeenCalled();
	});
});

describe('confirming a rebuild', () => {
	it('does nothing before there is a plan on screen', async () => {
		const { rebuild } = start();

		await rebuild.confirm();

		expect(rebuildLedger).not.toHaveBeenCalled();
	});

	it('names the plan that was reviewed, then reads the session and the catalogue again', async () => {
		const { host, rebuild } = start();
		vi.mocked(ledgerRebuildPlan).mockResolvedValue(PLAN);
		const report = answer<LedgerRebuildReport>();
		vi.mocked(rebuildLedger).mockReturnValue(report.promise);
		await rebuild.review();

		const confirming = rebuild.confirm();
		expect(rebuild.phase).toBe('rebuilding');
		// A second press while it runs is the first press again.
		void rebuild.confirm();
		report.resolve(REPORT);
		await confirming;

		expect(rebuildLedger).toHaveBeenCalledTimes(1);
		expect(rebuildLedger).toHaveBeenCalledWith(PLAN.planId);
		expect(host.toast).toHaveBeenCalledWith(
			'The font ledger was rebuilt and lists 3 fonts. Installing and removing fonts work again.',
			'success'
		);
		expect(host.refreshStorage).toHaveBeenCalledTimes(1);
		expect(host.refreshCatalogue).toHaveBeenCalledTimes(1);
		expect(rebuild.phase).toBe('idle');
		expect(rebuild.plan).toBeNull();
		expect(rebuild.problem).toBeNull();
	});

	it('goes back to the start, saying why, when the fonts changed after the review', async () => {
		const { host, rebuild } = start();
		vi.mocked(ledgerRebuildPlan).mockResolvedValue(PLAN);
		vi.mocked(rebuildLedger).mockRejectedValue({
			code: 'ledger_rebuild_changed',
			message:
				'The fonts on this computer changed after you reviewed the rebuild. Review it again.'
		});
		await rebuild.review();

		await rebuild.confirm();

		expect(rebuild.phase).toBe('idle');
		expect(rebuild.plan).toBeNull();
		expect(rebuild.problem).toBe(
			'The fonts on this computer changed after you reviewed the rebuild. Review it again.'
		);
		expect(host.toast).toHaveBeenCalledWith(rebuild.problem, 'error');
		expect(host.refreshCatalogue).not.toHaveBeenCalled();
	});

	it('has something to say when the failure says nothing', async () => {
		const { rebuild } = start();
		vi.mocked(ledgerRebuildPlan).mockRejectedValue(undefined);

		await rebuild.review();

		expect(rebuild.problem).toBe(
			'FontNest could not rebuild its font ledger. No font was changed.'
		);
	});
});

describe('opening Settings afresh', () => {
	it('forgets an old review and an old problem', async () => {
		const { rebuild } = start();
		vi.mocked(ledgerRebuildPlan).mockRejectedValueOnce({ message: 'Not this time.' });
		await rebuild.review();
		vi.mocked(ledgerRebuildPlan).mockResolvedValue(PLAN);
		await rebuild.review();

		rebuild.reset();

		expect(rebuild.phase).toBe('idle');
		expect(rebuild.plan).toBeNull();
		expect(rebuild.problem).toBeNull();
	});

	it('leaves a rebuild that is running alone', async () => {
		const { rebuild } = start();
		vi.mocked(ledgerRebuildPlan).mockResolvedValue(PLAN);
		const report = answer<LedgerRebuildReport>();
		vi.mocked(rebuildLedger).mockReturnValue(report.promise);
		await rebuild.review();
		const confirming = rebuild.confirm();

		rebuild.reset();

		expect(rebuild.phase).toBe('rebuilding');
		report.resolve(REPORT);
		await confirming;
	});
});
