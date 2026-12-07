import { afterEach, describe, expect, it, vi } from 'vitest';

import { FaceFonts } from './face-fonts.svelte';
import type { InspectedFace } from './family';
import type { FacePreview } from './inspectors';

function face(id: string, overrides: Partial<InspectedFace> = {}): InspectedFace {
	return {
		id,
		postScriptName: '',
		styleName: 'Regular',
		style: 'normal',
		weight: 400,
		format: 'TrueType',
		origin: null,
		fileName: 'Test-Regular.ttf',
		faceIndex: 0,
		variable: false,
		...overrides
	};
}

function previewOf(faceId: string): FacePreview {
	return { previewFamily: `Loaded-${faceId}`, previewUrl: `url-${faceId}` };
}

/** Lets the queue and the loads behind it run to wherever they are going to stop. */
async function settle() {
	for (let turn = 0; turn < 12; turn += 1) await Promise.resolve();
}

function harness(preview = vi.fn(async (faceId: string) => previewOf(faceId))) {
	const activate = vi.fn(async () => {});
	const release = vi.fn();
	return { preview, activate, release, fonts: new FaceFonts(preview, activate, release) };
}

afterEach(() => {
	vi.restoreAllMocks();
});

describe('FaceFonts', () => {
	it('has no name for a face until its file has loaded', async () => {
		const { fonts } = harness();

		expect(fonts.family('a')).toBeNull();
		fonts.request(face('a'));
		expect(fonts.family('a')).toBeNull();
		await settle();

		expect(fonts.family('a')).toBe('Loaded-a');
		expect(fonts.failed('a')).toBe(false);
	});

	it('loads a static face at its own weight and a variable one across the range', async () => {
		const { fonts, activate } = harness();

		fonts.request(face('bold-italic', { weight: 700, style: 'italic' }));
		fonts.request(face('variable', { variable: true }));
		await settle();

		expect(activate).toHaveBeenCalledWith(previewOf('bold-italic'), {
			weight: '700',
			style: 'italic'
		});
		expect(activate).toHaveBeenCalledWith(previewOf('variable'), {
			weight: '1 1000',
			style: 'normal'
		});
	});

	it('fetches a face once however many surfaces ask for it', async () => {
		const { fonts, preview } = harness();

		fonts.request(face('a'));
		fonts.request(face('a'));
		await settle();
		fonts.request(face('a'));
		await settle();

		expect(preview).toHaveBeenCalledTimes(1);
	});

	it('fetches a few files at a time, not the whole family at once', async () => {
		const waiting: Array<() => void> = [];
		const preview = vi.fn(
			(faceId: string) =>
				new Promise<FacePreview>((resolve) =>
					waiting.push(() => resolve(previewOf(faceId)))
				)
		);
		const { fonts } = harness(preview);

		for (const id of ['a', 'b', 'c', 'd', 'e']) fonts.request(face(id));
		await settle();
		expect(preview).toHaveBeenCalledTimes(3);

		waiting[0]();
		await settle();
		expect(preview).toHaveBeenCalledTimes(4);
	});

	it('says a face failed, and keeps the reason for whoever goes looking', async () => {
		const logged = vi.spyOn(console, 'error').mockImplementation(() => {});
		const { fonts } = harness(
			vi.fn(async () => {
				throw new Error('The download was interrupted.');
			})
		);

		fonts.request(face('a'));
		await settle();

		expect(fonts.failed('a')).toBe(true);
		expect(fonts.family('a')).toBeNull();
		expect(logged).toHaveBeenCalled();
	});

	it('gives back every face it loaded when the page closes', async () => {
		const { fonts, release } = harness();
		fonts.request(face('a'));
		fonts.request(face('b'));
		await settle();

		fonts.dispose();

		expect(release).toHaveBeenCalledWith('Loaded-a');
		expect(release).toHaveBeenCalledWith('Loaded-b');
		expect(fonts.family('a')).toBeNull();
	});

	it('hands back a face that lands after the page has closed', async () => {
		let land: () => void = () => {};
		const activate = vi.fn(() => new Promise<void>((resolve) => (land = resolve)));
		const release = vi.fn();
		const fonts = new FaceFonts(async (faceId) => previewOf(faceId), activate, release);

		fonts.request(face('a'));
		await settle();
		fonts.dispose();
		land();
		await settle();

		expect(release).toHaveBeenCalledWith('Loaded-a');
		expect(fonts.family('a')).toBeNull();
	});

	it('asks for nothing once it has been disposed of', async () => {
		const { fonts, preview } = harness();
		fonts.dispose();

		fonts.request(face('a'));
		await settle();

		expect(preview).not.toHaveBeenCalled();
	});
});
