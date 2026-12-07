import { beforeEach, describe, expect, it, vi } from 'vitest';

const ipc = vi.hoisted(() => ({
	exportFontFaceParserJson: vi.fn(),
	exportGoogleFontParserJson: vi.fn(),
	inspectFontFace: vi.fn(),
	inspectFontGlyphOutline: vi.fn(),
	inspectGoogleFontFace: vi.fn(),
	inspectGoogleFontGlyphOutline: vi.fn(),
	prepareGoogleFontPreview: vi.fn(),
	previewFontFace: vi.fn()
}));

vi.mock('$lib/tauri/commands', () => ipc);

import { createGoogleFaceInspector, installedFaceInspector } from './inspectors';

const ARTIFACT = 'gf:lora:000000000001';

/** A promise the test settles when it chooses to, standing in for a download. */
function deferred<T>() {
	let resolve!: (value: T) => void;
	let reject!: (reason: unknown) => void;
	const promise = new Promise<T>((yes, no) => {
		resolve = yes;
		reject = no;
	});
	return { promise, resolve, reject };
}

beforeEach(() => {
	for (const command of Object.values(ipc)) command.mockReset();
});

describe('the inspector for an installed family', () => {
	it('asks the scanned catalogue, by face ID', async () => {
		ipc.inspectFontFace.mockResolvedValue({ faceId: 'face:1' });

		await installedFaceInspector.inspectFace('face:1');

		expect(ipc.inspectFontFace).toHaveBeenCalledWith('face:1');
		expect(ipc.inspectGoogleFontFace).not.toHaveBeenCalled();
	});
});

describe('the inspector for a Discover family', () => {
	it('asks Rust about the verified file, by artifact ID', async () => {
		ipc.inspectGoogleFontFace.mockResolvedValue({ faceId: ARTIFACT });
		ipc.inspectGoogleFontGlyphOutline.mockResolvedValue({ faceId: ARTIFACT });
		ipc.exportGoogleFontParserJson.mockResolvedValue(undefined);
		const inspector = createGoogleFaceInspector();
		const onEvent = vi.fn();

		await inspector.inspectFace(ARTIFACT);
		await inspector.inspectGlyphOutline({ faceId: ARTIFACT, codepoint: 65, variations: [] });
		await inspector.exportParserJson({ faceId: ARTIFACT, exportId: 'export-1' }, onEvent);

		expect(ipc.inspectGoogleFontFace).toHaveBeenCalledWith(ARTIFACT);
		expect(ipc.inspectGoogleFontGlyphOutline).toHaveBeenCalledWith({
			artifactId: ARTIFACT,
			codepoint: 65,
			variations: []
		});
		expect(ipc.exportGoogleFontParserJson).toHaveBeenCalledWith(
			{ artifactId: ARTIFACT, exportId: 'export-1' },
			onEvent
		);
		expect(ipc.inspectFontFace).not.toHaveBeenCalled();
	});

	it('hands back the synthetic name and the protocol URL, and no font bytes', async () => {
		ipc.prepareGoogleFontPreview.mockResolvedValue({
			artifactId: ARTIFACT,
			fontFamily: 'FontNestRemotePreview',
			previewUrl: 'http://fontnest-preview.localhost/handle'
		});

		const preview = await createGoogleFaceInspector().previewFace(ARTIFACT);

		expect(preview).toEqual({
			previewFamily: 'FontNestRemotePreview',
			previewUrl: 'http://fontnest-preview.localhost/handle'
		});
	});

	// Selecting a face asks to draw it and to read its tables at once. Sent side by side, each
	// would find the file missing and download it.
	it('holds a second question about a file until the first has fetched it', async () => {
		const download = deferred<{ fontFamily: string; previewUrl: string }>();
		ipc.prepareGoogleFontPreview.mockReturnValue(download.promise);
		ipc.inspectGoogleFontFace.mockResolvedValue({ faceId: ARTIFACT });
		const inspector = createGoogleFaceInspector();

		const preview = inspector.previewFace(ARTIFACT);
		const inspection = inspector.inspectFace(ARTIFACT);
		await Promise.resolve();

		expect(ipc.prepareGoogleFontPreview).toHaveBeenCalledTimes(1);
		expect(ipc.inspectGoogleFontFace).not.toHaveBeenCalled();

		download.resolve({ fontFamily: 'FontNestRemotePreview', previewUrl: 'url' });
		await preview;
		await inspection;

		expect(ipc.inspectGoogleFontFace).toHaveBeenCalledTimes(1);
	});

	it('does not make one file wait on another', async () => {
		ipc.prepareGoogleFontPreview.mockReturnValue(new Promise(() => {}));
		ipc.inspectGoogleFontFace.mockResolvedValue({ faceId: 'gf:lora:000000000002' });
		const inspector = createGoogleFaceInspector();

		void inspector.previewFace(ARTIFACT);
		await inspector.inspectFace('gf:lora:000000000002');

		expect(ipc.inspectGoogleFontFace).toHaveBeenCalledWith('gf:lora:000000000002');
	});

	it('still asks the second question when the first one failed', async () => {
		const download = deferred<never>();
		ipc.prepareGoogleFontPreview.mockReturnValue(download.promise);
		ipc.inspectGoogleFontFace.mockResolvedValue({ faceId: ARTIFACT });
		const inspector = createGoogleFaceInspector();

		const preview = inspector.previewFace(ARTIFACT);
		const inspection = inspector.inspectFace(ARTIFACT);
		download.reject({ message: 'The download was interrupted.' });

		await expect(preview).rejects.toEqual({ message: 'The download was interrupted.' });
		await expect(inspection).resolves.toEqual({ faceId: ARTIFACT });
	});

	it('asks straight away once the first fetch is over', async () => {
		ipc.prepareGoogleFontPreview.mockResolvedValue({
			fontFamily: 'FontNestRemotePreview',
			previewUrl: 'url'
		});
		ipc.inspectGoogleFontFace.mockResolvedValue({ faceId: ARTIFACT });
		const inspector = createGoogleFaceInspector();

		await inspector.previewFace(ARTIFACT);
		await Promise.resolve();
		void inspector.inspectFace(ARTIFACT);

		expect(ipc.inspectGoogleFontFace).toHaveBeenCalledTimes(1);
	});
});
