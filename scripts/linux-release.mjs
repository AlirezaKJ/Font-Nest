/**
 * Builds FontNest's Linux release: the AppImage, the `.deb` and the `.rpm`.
 *
 * The release workflow gives this to tauri-action in place of the Tauri CLI, so tauri-action runs
 * `node scripts/linux-release.mjs build --bundles appimage,deb,rpm`, then uploads the files it
 * expects in the bundle folder and writes the updater feed from the signature beside each one.
 * Every argument goes to `tauri` unchanged.
 *
 * One thing changes on the way. An AppImage carries the libraries it was built against, and
 * linuxdeploy copies in Ubuntu 22.04's Wayland libraries with GTK's. It leaves out the graphics
 * driver, which has to be the computer's own. On a system whose Mesa is newer than those
 * libraries (Arch, Fedora 44), WebKit then loads the system's driver against the bundled
 * libwayland, cannot create its EGL display, and the window stays blank. Tauri has no setting to
 * leave a library out, so once the build has finished this takes the four libwayland libraries
 * out of the AppImage's folder, packs the AppImage again with the tool Tauri packed it with,
 * checks what it made, and signs it again with the release key. The AppImage then uses the
 * system's libwayland, which every Linux desktop has because its GTK and Mesa need it.
 *
 * Run `node scripts/linux-release.mjs build --bundles appimage,deb,rpm`. Signing needs
 * `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, as for any release build.
 */
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

/**
 * The libraries taken out of the AppImage. They are the Wayland protocol libraries Mesa's EGL
 * loads alongside its own, so they have to be the system's. `im-wayland.so`, GTK's input method
 * module, is GTK's own code and stays.
 */
const BUNDLED_WAYLAND = /^libwayland-(client|cursor|egl|server)\.so(\.\d+)*$/;

/** The binary inside the AppImage, named after the Cargo package. */
const MAIN_BINARY = 'fontnest';

/**
 * The mark the Tauri bundler writes into the binary it puts in an AppImage. FontNest reads it to
 * decide that it can replace itself (`app_update::current_method`), so an AppImage without it
 * would never offer to install an update.
 */
const APPIMAGE_MARK = '__TAURI_BUNDLE_TYPE_VAR_APP';

/** Any bundle mark, so a binary carrying a second one is caught too. */
const ANY_BUNDLE_MARK = /__TAURI_BUNDLE_TYPE_VAR_[A-Z]{3}/g;

/**
 * Whether a file name in the AppImage's `usr/lib` is one of the Wayland libraries this removes.
 *
 * @param {string} name
 * @returns {boolean}
 */
export function isBundledWaylandLibrary(name) {
	return BUNDLED_WAYLAND.test(name);
}

/**
 * The architecture name linuxdeploy and appimagetool expect, from Node's.
 *
 * @param {string} arch `process.arch`.
 * @returns {string}
 */
export function appImageArch(arch) {
	const names = /** @type {Record<string, string>} */ ({ x64: 'x86_64', arm64: 'aarch64' });
	const name = names[arch];
	if (name === undefined) {
		throw new Error(`There is no AppImage build for the ${arch} architecture.`);
	}
	return name;
}

/**
 * Runs a command with its output on this process's, and throws if it fails.
 *
 * @param {string} command
 * @param {string[]} args
 * @param {{ cwd?: string, env?: NodeJS.ProcessEnv }} [options]
 */
function run(command, args, options = {}) {
	const result = spawnSync(command, args, {
		cwd: options.cwd ?? repoRoot,
		env: options.env ?? process.env,
		stdio: 'inherit'
	});
	if (result.error) {
		throw result.error;
	}
	if (result.status !== 0) {
		throw new Error(
			`${command} ${args.join(' ')} exited with ${result.status ?? result.signal}.`
		);
	}
}

/**
 * The single entry in `dir` whose name ends with `suffix`.
 *
 * @param {string} dir
 * @param {string} suffix
 * @returns {string}
 */
function onlyEntry(dir, suffix) {
	const found = readdirSync(dir).filter((name) => name.endsWith(suffix));
	if (found.length !== 1) {
		throw new Error(`Expected one ${suffix} in ${dir}, found ${found.length}.`);
	}
	return path.join(dir, found[0]);
}

/**
 * The folder the AppImage bundle is written to for a release build of this machine's
 * architecture, which is the only build the release workflow makes.
 *
 * @returns {string}
 */
function appImageBundleDir() {
	const targetDir = process.env.CARGO_TARGET_DIR ?? path.join(repoRoot, 'src-tauri', 'target');
	return path.join(targetDir, 'release', 'bundle', 'appimage');
}

/**
 * Where the Tauri build left the linuxdeploy output plugin that packed its AppImage. Tauri 2.11
 * keeps it in its tools cache; later versions also copy it into the bundle folder.
 *
 * @param {string} bundleDir
 * @param {string} arch The AppImage architecture name.
 * @returns {string}
 */
function appImagePacker(bundleDir, arch) {
	const cache = process.env.XDG_CACHE_HOME || path.join(homedir(), '.cache');
	const plugin = 'linuxdeploy-plugin-appimage.AppImage';
	const places = [
		path.join(bundleDir, 'tools', plugin),
		path.join(cache, 'tauri', plugin),
		path.join(cache, 'tauri', `linuxdeploy-plugin-appimage-${arch}`, plugin)
	];
	const found = places.find((place) => existsSync(place));
	if (found === undefined) {
		throw new Error(`Tauri's AppImage packer is in none of ${places.join(', ')}.`);
	}
	return found;
}

/**
 * Unpacks `appImage` and checks it is the AppImage FontNest ships: no bundled libwayland, and a
 * binary carrying the AppImage mark and no other.
 *
 * @param {string} appImage
 */
function checkAppImage(appImage) {
	const scratch = mkdtempSync(path.join(tmpdir(), 'fontnest-appimage-'));
	try {
		// The runtime unpacks itself into ./squashfs-root without needing FUSE.
		run(appImage, ['--appimage-extract'], { cwd: scratch, env: { PATH: process.env.PATH } });
		const root = path.join(scratch, 'squashfs-root');

		const left = readdirSync(path.join(root, 'usr', 'lib')).filter(isBundledWaylandLibrary);
		if (left.length > 0) {
			throw new Error(`The AppImage still carries ${left.join(', ')}.`);
		}

		const binary = readFileSync(path.join(root, 'usr', 'bin', MAIN_BINARY)).toString('latin1');
		const marks = binary.match(ANY_BUNDLE_MARK) ?? [];
		if (marks.length !== 1 || marks[0] !== APPIMAGE_MARK) {
			throw new Error(
				`The AppImage's binary should carry ${APPIMAGE_MARK} once, and carries ` +
					`${marks.length === 0 ? 'no bundle mark' : marks.join(', ')}.`
			);
		}
	} finally {
		rmSync(scratch, { recursive: true, force: true });
	}
}

/**
 * Takes the bundled libwayland out of the AppImage in `bundleDir`, packs it again, checks it and
 * signs it. Leaves an AppImage that never carried libwayland as it is, apart from the check.
 *
 * @param {string} bundleDir The `bundle/appimage` folder of a finished Tauri build.
 */
export function rebuildAppImage(bundleDir) {
	const appImage = onlyEntry(bundleDir, '.AppImage');
	const appDir = onlyEntry(bundleDir, '.AppDir');
	const libDir = path.join(appDir, 'usr', 'lib');
	const bundled = readdirSync(libDir).filter(isBundledWaylandLibrary);

	if (bundled.length === 0) {
		console.log('The AppImage carries no libwayland, so it is uploaded as Tauri built it.');
		checkAppImage(appImage);
		return;
	}

	console.log(`Taking ${bundled.join(', ')} out of ${path.basename(appImage)}.`);
	for (const name of bundled) {
		rmSync(path.join(libDir, name));
	}

	// The same output plugin linuxdeploy ran for Tauri, with the same settings, so the AppImage
	// differs from Tauri's only by the files removed above.
	const arch = appImageArch(process.arch);
	const packer = appImagePacker(bundleDir, arch);
	const signature = `${appImage}.sig`;
	rmSync(appImage);
	rmSync(signature, { force: true });
	run(packer, ['--appdir', appDir], {
		cwd: bundleDir,
		env: { ...process.env, OUTPUT: appImage, ARCH: arch, APPIMAGE_EXTRACT_AND_RUN: '1' }
	});
	if (!existsSync(appImage)) {
		throw new Error(`Packing the AppImage again did not write ${appImage}.`);
	}

	checkAppImage(appImage);

	// tauri-action puts this signature in the updater feed, so it has to be the new file's.
	run('pnpm', ['tauri', 'signer', 'sign', appImage]);
	if (!existsSync(signature)) {
		throw new Error(`Signing the AppImage did not write ${signature}.`);
	}
}

/**
 * Builds with the Tauri CLI, then rebuilds the AppImage if the build made one.
 *
 * @param {string[]} args Arguments for `tauri`, starting with `build`.
 */
function main(args) {
	if (args[0] !== 'build') {
		throw new Error(
			'Run this as `node scripts/linux-release.mjs build [tauri build options]`.'
		);
	}
	const otherBuild = /^(-d|--debug|-t|--target)(=|$)/;
	if (args.some((arg) => otherBuild.test(arg))) {
		throw new Error(
			'This builds the release for this machine only; leave out --debug and --target.'
		);
	}

	// Tauri empties this folder only when it builds an AppImage, so a build without one would
	// otherwise find the last build's AppImage here and sign it again.
	const bundleDir = appImageBundleDir();
	rmSync(bundleDir, { recursive: true, force: true });

	run('pnpm', ['tauri', ...args]);

	if (existsSync(bundleDir)) {
		rebuildAppImage(bundleDir);
	}
}

const invokedDirectly =
	process.argv[1] !== undefined && import.meta.url === pathToFileURL(process.argv[1]).href;

if (invokedDirectly) {
	try {
		main(process.argv.slice(2));
	} catch (error) {
		console.error(error instanceof Error ? error.message : error);
		process.exitCode = 1;
	}
}
