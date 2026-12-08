import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { describe, expect, it } from 'vitest';

import { appImageArch, isBundledWaylandLibrary } from '../../scripts/linux-release.mjs';

const repoRoot = fileURLToPath(new URL('../..', import.meta.url));

describe('the Linux release build', () => {
	it('takes out the four Wayland libraries Mesa loads with its own', () => {
		for (const name of [
			'libwayland-client.so.0',
			'libwayland-cursor.so.0',
			'libwayland-egl.so.1',
			'libwayland-server.so.0',
			'libwayland-client.so.0.20.0',
			'libwayland-client.so'
		]) {
			expect(isBundledWaylandLibrary(name), name).toBe(true);
		}
	});

	it("keeps GTK's own Wayland input modules and every other library", () => {
		for (const name of [
			'im-wayland.so',
			'im-waylandgtk.so',
			'libwayland-client.so.0.bak',
			'libwayland-protocols.so.0',
			'libgtk-3.so.0',
			'libEGL.so.1'
		]) {
			expect(isBundledWaylandLibrary(name), name).toBe(false);
		}
	});

	it('names the architecture the way appimagetool does', () => {
		expect(appImageArch('x64')).toBe('x86_64');
		expect(appImageArch('arm64')).toBe('aarch64');
		expect(() => appImageArch('ia32')).toThrow(/no AppImage build/);
	});

	it('is what tauri-action runs for the Linux release, and only for it', () => {
		const workflow = readFileSync(path.join(repoRoot, '.github/workflows/release.yml'), 'utf8');
		const linuxJob = workflow.indexOf('\n  release-linux:');
		expect(linuxJob).toBeGreaterThan(0);

		const script = 'tauriScript: node scripts/linux-release.mjs';
		expect(workflow.slice(linuxJob)).toContain(script);
		expect(workflow.slice(0, linuxJob)).not.toContain(script);
	});
});
