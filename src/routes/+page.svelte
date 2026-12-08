<script lang="ts">
	import { getCurrentWindow } from '@tauri-apps/api/window';
	import { onMount, tick, untrack } from 'svelte';
	import { SvelteMap } from 'svelte/reactivity';

	import type { CommandId } from '$lib/bindings/CommandId';
	import type { CustomizeOutcome } from '$lib/bindings/CustomizeOutcome';
	import type { FontCatalogue } from '$lib/bindings/FontCatalogue';
	import type { FontFamilySummary } from '$lib/bindings/FontFamilySummary';
	import type { ImportOutcome } from '$lib/bindings/ImportOutcome';
	import type { ImportPlan } from '$lib/bindings/ImportPlan';
	import type { LayoutNode } from '$lib/bindings/LayoutNode';
	import type { ModContext } from '$lib/bindings/ModContext';
	import type { ModIntent } from '$lib/bindings/ModIntent';
	import type { ValidatedLocalFont } from '$lib/bindings/ValidatedLocalFont';
	import { appUpdater, checkForUpdates, updateAvailableNotice } from '$lib/app-updater';
	import { getConflictDestination } from '$lib/conflict-navigation';
	import AppNavigation, {
		type AppView,
		type PinnedFamily
	} from '$lib/components/AppNavigation.svelte';
	import AppTitleBar from '$lib/components/AppTitleBar.svelte';
	import ConflictsView from '$lib/components/ConflictsView.svelte';
	import CommandPalette, {
		type PaletteItem
	} from '$lib/components/customize/CommandPalette.svelte';
	import LayoutNodeView from '$lib/components/customize/LayoutNodeView.svelte';
	import ModPanel from '$lib/components/customize/ModPanel.svelte';
	import ContextMenu from '$lib/components/ContextMenu.svelte';
	import FontImportReview from '$lib/components/FontImportReview.svelte';
	import LocalFontPreview from '$lib/components/LocalFontPreview.svelte';
	import DiscoverPreviewView from '$lib/components/DiscoverPreviewView.svelte';
	import DiscoverView from '$lib/components/DiscoverView.svelte';
	import FontPreviewView from '$lib/components/FontPreviewView.svelte';
	import Icon from '$lib/components/Icon.svelte';
	import LibraryView from '$lib/components/LibraryView.svelte';
	import PatchNotesView from '$lib/components/PatchNotesView.svelte';
	import SettingsView, {
		type DensityPreference,
		type ThemePreference
	} from '$lib/components/SettingsView.svelte';
	import { createBrowserCatalogue } from '$lib/catalogue/browser-catalogue';
	import { COMMANDS } from '$lib/customize/command-titles';
	import {
		belongsToTextField,
		chordFromEvent,
		chordLabel,
		commandForChord
	} from '$lib/customize/keys';
	import { Customization } from '$lib/customize/store.svelte';
	import { writeClipboardText } from '$lib/context-menu/clipboard';
	import { faceContextMenu, familyContextMenu } from '$lib/context-menu/entries';
	import { isDiscoverFamilyId } from '$lib/discover/family-ids';
	import { sampleDetailsFor } from '$lib/discover/sample-families';
	import { importReviewed, reviewChosenFonts } from '$lib/fonts/import';
	import { nearestWeight } from '$lib/fonts/weights';
	import { type LibrarySortOrder, filterFamilies } from '$lib/library/filters';
	import { LibrarySettings } from '$lib/library/settings.svelte';
	import { EMPTY_INVENTORY } from '$lib/fonts/managed';
	import { LedgerRebuild } from '$lib/fonts/ledger-rebuild.svelte';
	import { ManagedOperations } from '$lib/fonts/managed-operations.svelte';
	import { importLocalFontPreview, releaseLocalFontPreview } from '$lib/fonts/local-fonts';
	import { fontPlatform } from '$lib/fonts/platform.svelte';
	import {
		currentVersion,
		forgetLegacyLastSeenVersion,
		isNewerThanSeen,
		legacyLastSeenVersion
	} from '$lib/release-notes/loader';
	import { reorderIds, type ReorderPosition } from '$lib/reorder';
	import {
		parseSession,
		reconcileSession,
		restorableSortOrder,
		restorableView,
		type Session
	} from '$lib/session';
	import * as preferencesStore from '$lib/preferences/store';
	import { managedFontInventory, managedStorageStatus } from '$lib/tauri/commands';
	import {
		dispatchModEvent,
		fontFaceFilePath,
		getGoogleFontDetails,
		revealFontFaceFile,
		scanInstalledFonts
	} from '$lib/tauri/commands';

	const DEFAULT_PREVIEW = 'What is life but a fevered dream';
	const UPDATE_CHECK_DELAY_MS = 8_000;
	const PREFERENCES_SAVE_DELAY_MS = 400;
	// A saved preview names a family on this computer or one in the Discover catalogue. Anything
	// else in the stored list, such as an ID from before opaque IDs shipped, can never match a
	// family again, so it is dropped on load rather than carried forever in the preference blob.
	const FAMILY_ID_PATTERN = /^family:[0-9a-f]{32}$/;

	function isSavedPreviewId(value: string): boolean {
		return FAMILY_ID_PATTERN.test(value) || isDiscoverFamilyId(value);
	}

	type CatalogueMode = 'native' | 'browser';
	type Toast = { message: string; tone: 'success' | 'error' };

	let view = $state<AppView>('library');
	let unseenRelease = $state(false);

	// What Rust made of the customization folder: the theme, the layout, the key bindings, the
	// specimen templates and the mods. Rust decides; the shell applies.
	const customization = new Customization();
	let paletteOpen = $state(false);
	// Bumped whenever something a mod panel reads changes outside the panel itself.
	let modRevision = $state(0);
	const VIEWS: AppView[] = [
		'library',
		'discover',
		'duplicates',
		'preview',
		'settings',
		'whatsNew'
	];

	function navigate(nextView: AppView) {
		if (nextView === 'whatsNew') {
			unseenRelease = false;
			// Its notes have now been shown, so What's new is not offered again until the next one.
			if (currentVersion) lastSeenRelease = currentVersion;
		}
		view = nextView;
	}

	// Settings is the only place that shows the inventory, so it is read when Settings opens
	// rather than kept up to date in the background.
	$effect(() => {
		if (view !== 'settings') return;
		untrack(() => {
			managedOperations.forgetProblems();
			ledgerRebuild.reset();
		});
		void refreshManagedInventory();
	});

	// Everything the session holds, written back through the same debounced path the specimen
	// text uses. One effect beats a save call at every filter, toggle and scroll handler.
	$effect(() => {
		void [
			view,
			discoverPreviewId,
			selectedFamilyId,
			library.search,
			library.filters,
			library.sortOrder,
			library.specimenMode,
			library.specimenSize,
			library.specimenWeight,
			previewSize,
			previewWeight,
			library.displayLimit,
			lastSeenRelease
		];
		// Until the stored session has been applied, the values above are still defaults and
		// writing them would throw away what the last session left.
		if (pendingSession) return;
		queuePreferencesSave();
	});

	// The stored session is applied once, and only after a catalogue exists to check it against:
	// a family can be uninstalled between one launch and the next, and reopening the preview of a
	// font that is no longer installed would be a blank panel with nothing to explain it.
	$effect(() => {
		// Read what this depends on before anything can return early. A guard that short-circuits
		// ahead of a reactive read registers no dependency on it, and the effect then never runs
		// again: the first version of this restored nothing at all for that reason.
		const scanning = loading;
		const scanned = catalogue;
		if (!pendingSession || scanning) return;
		if (!scanned) {
			// The scan failed. There is nothing to check a saved family against, so let the
			// session go rather than holding every later write hostage to it.
			pendingSession = null;
			return;
		}
		const families = scanned.families;
		const session = reconcileSession(pendingSession, (familyId) =>
			families.some((family) => family.id === familyId)
		);
		pendingSession = null;

		selectedFamilyId = session.selectedFamilyId ?? null;
		if (session.displayLimit !== undefined) library.showAtLeast(session.displayLimit);
		if (session.view) view = session.view;

		const scrollTop = session.scrollTop ?? 0;
		if (session.view !== 'library' || scrollTop <= 0) return;
		// Wait for the rows to exist before scrolling past them, or the container clamps the
		// position to whatever short list has rendered so far.
		void tick().then(() => libraryScrollElement?.scrollTo({ top: scrollTop }));
	});

	$effect(() => {
		if (typeof window === 'undefined') return;
		const query = window.matchMedia('(prefers-reduced-motion: reduce)');
		const syncPreference = () => (prefersReducedMotion = query.matches);
		syncPreference();
		query.addEventListener('change', syncPreference);
		return () => query.removeEventListener('change', syncPreference);
	});

	let catalogue = $state<FontCatalogue | null>(null);
	let catalogueMode = $state<CatalogueMode>('browser');
	let loading = $state(true);
	let errorMessage = $state('');
	let selectedFamilyId = $state<string | null>(null);
	// How the library is being looked at. The route keeps it only because it persists it.
	const library = new LibrarySettings();
	// Discover's query lives here because the title bar's box is the only search box in the window,
	// and it searches whichever catalogue is on screen.
	let discoverSearch = $state('');
	let previewText = $state(DEFAULT_PREVIEW);
	let previewSize = $state(64);
	let previewWeight = $state(400);
	let theme = $state<ThemePreference>('dark');
	let resolvedTheme = $state<'light' | 'dark'>('dark');
	let density = $state<DensityPreference>('comfortable');
	let focusOutlines = $state(false);
	// Whether Install on a Discover row, or in a Discover family's preview, installs straight away
	// instead of opening the review.
	let quickInstall = $state(false);
	let sidebarCollapsed = $state(false);
	let controlsCollapsed = $state(false);
	// Saved previews, in sidebar order: families on this computer and families in the Discover
	// catalogue, told apart by the shape of their IDs.
	let pinnedFamilyIds = $state<string[]>([]);
	// The Discover family open in the inspector, if that is what the preview view is showing.
	let discoverPreviewId = $state<string | null>(null);
	// What the sidebar says about each saved Discover family. Read from Rust, never stored.
	const discoverPins = new SvelteMap<string, { name: string; installed: boolean }>();
	// The version whose release notes were last shown. Saved with the other settings by the session
	// effect, which waits until the stored session is back in place before it writes anything.
	let lastSeenRelease = $state<string | null>(null);
	let toast = $state<Toast | null>(null);
	let localPreview = $state<ValidatedLocalFont | null>(null);
	// The review a person is looking at, what the import then did, and whether it is still running.
	let importPlan = $state<ImportPlan | null>(null);
	let importOutcomes = $state<ImportOutcome[] | null>(null);
	let importRunning = $state(false);
	// What FontNest is looking after, and the fonts in it with something happening to them.
	let managedInventory = $state(EMPTY_INVENTORY);
	let managedInventoryReads = 0;
	const managedOperations = new ManagedOperations({
		toast: (message, tone) => showToast(message, tone),
		refreshInventory: () => refreshManagedInventory(),
		refreshCatalogue: () => refreshCatalogue()
	});
	// A damaged ledger cannot be listed, so Settings offers to rebuild it where the list would be.
	let ledgerDamaged = $state(false);
	const ledgerRebuild = new LedgerRebuild({
		toast: (message, tone) => showToast(message, tone),
		refreshStorage: () => refreshManagedInventory(),
		refreshCatalogue: () => refreshCatalogue()
	});
	let prefersReducedMotion = $state(false);
	let toastTimer: ReturnType<typeof setTimeout> | undefined;
	let updateCheckTimer: ReturnType<typeof setTimeout> | undefined;
	let preferencesTimer: ReturnType<typeof setTimeout> | null = null;
	// One toast is enough when the store itself is failing.
	let preferencesWriteFailed = false;
	// A newer FontNest saved the settings on disk. They are its to keep, so this session does not
	// write, and the person was told once, when they loaded.
	let preferencesOwnedByNewerBuild = false;
	// Where the last session left off, held until a catalogue exists to check it against, then
	// applied once. A family can be uninstalled between launches, so nothing is taken on trust.
	let pendingSession = $state<Partial<Session> | null>(null);
	let libraryScrollElement = $state<HTMLElement>();

	let filteredFamilies = $derived(
		filterFamilies(
			catalogue?.families ?? [],
			library.search,
			{
				origin: library.origin,
				format: library.format,
				technology: library.technology,
				spacing: library.spacing,
				status: library.status
			},
			library.sortOrder as LibrarySortOrder
		)
	);

	let selectedFamily = $derived.by(() => {
		const selected =
			catalogue?.families.find((family) => family.id === selectedFamilyId) ?? null;
		if (view === 'preview') return selected;
		if (
			filteredFamilies.length &&
			!filteredFamilies.some((family) => family.id === selected?.id)
		) {
			return filteredFamilies[0];
		}
		return selected ?? filteredFamilies[0] ?? null;
	});
	let conflictFamilies = $derived(
		catalogue?.families.filter((family) => family.hasConflict) ?? []
	);
	let pinnedFamilies = $derived.by((): PinnedFamily[] =>
		pinnedFamilyIds.flatMap((familyId): PinnedFamily[] => {
			if (isDiscoverFamilyId(familyId)) {
				const saved = discoverPins.get(familyId);
				if (!saved) return [];
				return [
					{
						id: familyId,
						name: saved.name,
						catalogue: saved.installed ? 'installed' : 'available'
					}
				];
			}
			const family = catalogue?.families.find((candidate) => candidate.id === familyId);
			return family ? [{ id: family.id, name: family.name }] : [];
		})
	);
	let discoverPreviewOpen = $derived(view === 'preview' && discoverPreviewId !== null);
	let installedFamilyNames = $derived(catalogue?.families.map((family) => family.name) ?? []);

	// The name of each saved Discover family and whether FontNest has installed it. Both come from
	// the catalogue that ships with FontNest and from the ledger, so a saved tab downloads nothing
	// until it is opened. Read again after every scan, since an install or a removal changes it.
	$effect(() => {
		const familyIds = pinnedFamilyIds.filter(isDiscoverFamilyId);
		void catalogue;
		if (!familyIds.length) return;
		const isNative = '__TAURI_INTERNALS__' in window;
		let cancelled = false;
		for (const familyId of familyIds) {
			void Promise.resolve(
				isNative ? getGoogleFontDetails(familyId) : sampleDetailsFor(familyId)
			)
				.then((details) => {
					if (cancelled || !details) return;
					discoverPins.set(familyId, {
						name: details.family,
						installed: details.artifacts.some((artifact) => artifact.installed)
					});
				})
				// A family the catalogue no longer lists keeps its place in the saved list and
				// shows no tab, the same as a font that was uninstalled.
				.catch(() => undefined);
		}
		return () => {
			cancelled = true;
		};
	});

	// Leaving the preview view closes the Discover family that was open in it. A later visit is
	// to whatever the library has selected, unless a Discover tab is what gets opened.
	$effect(() => {
		if (view !== 'preview') discoverPreviewId = null;
	});

	onMount(() => {
		applyTheme();
		applyFocusOutlines();
		// The window is hidden until this resolves, so reading the settings over IPC costs a
		// few milliseconds of hidden window rather than a flash of the wrong theme.
		void Promise.all([loadStoredPreferences(), customization.load()]).finally(revealWindow);
		void customization.listen(() => {
			modRevision += 1;
		});

		const colorScheme = window.matchMedia('(prefers-color-scheme: dark)');
		const handleColorScheme = () => {
			if (theme === 'system') applyTheme();
		};
		// Every key goes through the bindings Rust resolved from the defaults and keys.json.
		const handleKeydown = (event: KeyboardEvent) => {
			if (paletteOpen || event.defaultPrevented) return;
			const chord = chordFromEvent(event);
			if (!chord || belongsToTextField(chord, event.target)) return;
			const command = commandForChord(customization.snapshot.keys.bindings, chord);
			if (!command || !commandApplies(command)) return;
			event.preventDefault();
			runCommand(command);
		};

		colorScheme.addEventListener('change', handleColorScheme);
		window.addEventListener('keydown', handleKeydown);
		// Closing the window or hiding it mid-sentence must not lose the specimen text
		// the debounce is still holding.
		window.addEventListener('pagehide', flushPreferences);
		document.addEventListener('visibilitychange', handleVisibilityChange);
		void refreshCatalogue();

		if ('__TAURI_INTERNALS__' in window) {
			// A few sentences name the operating system, and a file can be imported or shown in
			// its folder before Discover or Settings has asked which one this is.
			void managedStorageStatus()
				.then((status) => fontPlatform.note(status))
				.catch(() => {
					// The wording stays as it was. Whatever is wrong is reported where it matters.
				});
			updateCheckTimer = setTimeout(() => {
				void checkForUpdates().then((update) => {
					if (update) {
						showToast(
							updateAvailableNotice(update.version, $appUpdater.method),
							'success'
						);
					}
				});
			}, UPDATE_CHECK_DELAY_MS);
		}

		return () => {
			colorScheme.removeEventListener('change', handleColorScheme);
			window.removeEventListener('keydown', handleKeydown);
			window.removeEventListener('pagehide', flushPreferences);
			document.removeEventListener('visibilitychange', handleVisibilityChange);
			flushPreferences();
			customization.dispose();
			if (toastTimer) clearTimeout(toastTimer);
			if (updateCheckTimer) clearTimeout(updateCheckTimer);
		};
	});

	/**
	 * Reads the settings FontNest owns, applies what is still valid, and says nothing when there
	 * is nothing stored. Values are checked here as well as in the store: the desktop side bounds
	 * what a document can hold, and this decides what this interface is willing to show.
	 */
	async function loadStoredPreferences() {
		const loaded = await preferencesStore.load();
		const saved = loaded.preferences;

		theme = saved.theme;
		density = saved.density;
		focusOutlines = saved.focusOutlines;
		quickInstall = saved.quickInstall;
		if (saved.previewText.trim()) previewText = saved.previewText;
		sidebarCollapsed = saved.sidebarCollapsed;
		controlsCollapsed = saved.controlsCollapsed;
		pinnedFamilyIds = [...new Set(saved.pinnedFamilyIds.filter(isSavedPreviewId))];

		// Which release's notes were last shown. An earlier build kept it in web view storage; that
		// copy is carried over, and only dropped once FontNest's own settings hold a value, so a quit
		// before the first save cannot lose it. A first launch records the version it started on
		// instead of announcing it.
		const legacySeen = legacyLastSeenVersion();
		if (saved.lastSeenRelease !== null) forgetLegacyLastSeenVersion();
		lastSeenRelease = saved.lastSeenRelease ?? legacySeen ?? currentVersion;
		unseenRelease = isNewerThanSeen(lastSeenRelease);

		pendingSession = parseSession(saved.session);
		library.apply(pendingSession);
		if (pendingSession.previewSize !== undefined) previewSize = pendingSession.previewSize;
		if (pendingSession.previewWeight !== undefined) {
			previewWeight = pendingSession.previewWeight;
		}

		applyTheme();
		applyFocusOutlines();

		// Settings that could not be read are not a silent event: the defaults on screen are not
		// what the person left, and they deserve to know why.
		if (loaded.recovery === 'newerVersion') {
			preferencesOwnedByNewerBuild = true;
			showToast(
				"Your settings were saved by a newer version of FontNest, so this version won't change them. Changes you make now last until you quit.",
				'error'
			);
		} else if (loaded.recovery !== null) {
			showToast('FontNest could not read your saved settings, so it started fresh.', 'error');
		} else if (unseenRelease) {
			showToast('FontNest was updated. Open What’s new to see what changed.', 'success');
		}
	}

	function savePreferences() {
		if (preferencesTimer) {
			clearTimeout(preferencesTimer);
			preferencesTimer = null;
		}
		// The desktop side refuses this write anyway; not asking keeps a second toast away.
		if (preferencesOwnedByNewerBuild) return;
		void preferencesStore
			.save({
				theme,
				density,
				focusOutlines,
				previewText,
				sidebarCollapsed,
				controlsCollapsed,
				pinnedFamilyIds,
				quickInstall,
				lastSeenRelease,
				session: {
					// A Discover family's preview is not reopened at launch: its files would have
					// to be fetched before the window had anything to show. Its tab is still there.
					view: restorableView(discoverPreviewOpen ? 'discover' : view),
					selectedFamilyId,
					search: library.search,
					filters: library.filters,
					sortOrder: restorableSortOrder(library.sortOrder),
					specimenMode: library.specimenMode,
					specimenSize: library.specimenSize,
					specimenWeight: library.specimenWeight,
					previewSize,
					previewWeight,
					displayLimit: library.displayLimit,
					scrollTop: libraryScrollElement?.scrollTop ?? 0
				} satisfies Session
			})
			.catch((error: unknown) => {
				// One complaint is enough: a failing store would otherwise interrupt on every
				// keystroke that touches a setting.
				if (!preferencesWriteFailed) {
					preferencesWriteFailed = true;
					showToast(commandErrorMessage(error), 'error');
				}
			});
	}

	// Specimen text changes on every keystroke. Serializing the whole preference blob
	// and writing it that often is wasted work, so typing coalesces into one write.
	// Discrete actions (theme, density, saved previews) still persist immediately.
	function queuePreferencesSave() {
		if (preferencesTimer) clearTimeout(preferencesTimer);
		preferencesTimer = setTimeout(savePreferences, PREFERENCES_SAVE_DELAY_MS);
	}

	function flushPreferences() {
		if (preferencesTimer) savePreferences();
	}

	function handleVisibilityChange() {
		if (document.visibilityState === 'hidden') flushPreferences();
	}

	// Focus outlines are opt-in. The attribute flips the --focus-ring tokens so every
	// focus ring in the app shows or hides together.
	function applyFocusOutlines() {
		document.documentElement.dataset.focusOutlines = focusOutlines ? 'on' : 'off';
	}

	function setFocusOutlines(value: boolean) {
		focusOutlines = value;
		applyFocusOutlines();
		savePreferences();
	}

	function setQuickInstall(value: boolean) {
		quickInstall = value;
		savePreferences();
	}

	function applyTheme() {
		const preferred =
			theme === 'system'
				? window.matchMedia('(prefers-color-scheme: dark)').matches
					? 'dark'
					: 'light'
				: theme;
		// A theme made for one appearance keeps the window in it.
		const resolved = customization.forcedAppearance ?? preferred;
		document.documentElement.dataset.theme = resolved;
		document.documentElement.style.colorScheme = resolved;
		resolvedTheme = resolved;
	}

	function revealWindow() {
		if (!('__TAURI_INTERNALS__' in window)) return;
		// The native window launches hidden (visible:false in tauri.conf) so the user
		// never sees the WebView's blank white background while the bundle loads. Reveal
		// it only once the themed first frame has painted; the double requestAnimationFrame
		// waits one full paint past mount.
		requestAnimationFrame(() => {
			requestAnimationFrame(() => {
				void getCurrentWindow()
					.show()
					.catch((error) =>
						console.error('FontNest could not reveal its window.', error)
					);
			});
		});
	}

	function setTheme(value: ThemePreference) {
		theme = value;
		applyTheme();
		savePreferences();
	}

	function toggleTheme() {
		const resolved = document.documentElement.dataset.theme;
		setTheme(resolved === 'dark' ? 'light' : 'dark');
	}

	// A dark-only or light-only theme can arrive at any time, from Settings or from a save in the
	// customization folder.
	$effect(() => {
		void customization.forcedAppearance;
		untrack(applyTheme);
	});

	// Mod panels read the catalogue; a new scan is a reason to draw them again.
	$effect(() => {
		void catalogue;
		untrack(() => {
			modRevision += 1;
		});
	});

	/** Only the catalogue views have a controls panel to fold. */
	let controlsAvailable = $derived(view === 'library' || view === 'discover');

	function commandApplies(command: CommandId): boolean {
		if (command === 'library.clearSearch') return titleSearch.length > 0;
		if (command === 'controls.toggle') return controlsAvailable;
		return true;
	}

	function reportRefusal(outcome: CustomizeOutcome | null) {
		if (outcome?.refused.length) showToast(outcome.refused[0], 'error');
	}

	// One table for keys, the command palette and mods. Rust has already decided which of these a
	// mod may ask for; a font-changing command only ever opens the review the person would open.
	const commandHandlers: Record<CommandId, () => void> = {
		'palette.open': () => (paletteOpen = true),
		'library.focusSearch': () => {
			if (view !== 'discover') view = 'library';
			focusSearch();
		},
		'library.clearSearch': () => {
			searchFromTitleBar('');
			focusSearch();
		},
		'view.library': () => navigate('library'),
		'view.discover': () => navigate('discover'),
		'view.duplicates': () => navigate('duplicates'),
		'view.preview': () => {
			// Already in one. A Discover family's preview is not swapped for the library's.
			if (discoverPreviewOpen) return;
			if (selectedFamily) openFamilyPreview(selectedFamily.id);
			else showToast('Select a family in the library to preview it.', 'error');
		},
		'view.settings': () => navigate('settings'),
		'view.whatsNew': () => navigate('whatsNew'),
		'catalogue.rescan': () => void refreshCatalogue(),
		'fonts.import': () => void openImportPicker(),
		'fonts.previewFile': () => void openPreviewFilePicker(),
		'selection.togglePinned': () => {
			if (discoverPreviewOpen && discoverPreviewId) toggleDiscoverPinned(discoverPreviewId);
			else if (selectedFamily) toggleSelectedFamilyPinned();
			else showToast('Select a family in the library to pin it.', 'error');
		},
		'sidebar.toggle': () => toggleSidebar(),
		'controls.toggle': () => {
			if (controlsAvailable) toggleControls();
		},
		'appearance.toggle': () => {
			if (customization.forcedAppearance) {
				showToast(
					`${customization.snapshot.activeTheme.name} only comes in ${customization.forcedAppearance}.`,
					'error'
				);
			} else {
				toggleTheme();
			}
		},
		'theme.next': () => void customization.cycle('theme', 1).then(reportRefusal),
		'theme.previous': () => void customization.cycle('theme', -1).then(reportRefusal),
		'layout.next': () => void customization.cycle('layout', 1).then(reportRefusal),
		'layout.previous': () => void customization.cycle('layout', -1).then(reportRefusal),
		'customize.openFolder': () =>
			void customization
				.openFolder()
				.catch(() => showToast('The customization folder could not be opened.', 'error')),
		'customize.reset': () =>
			void customization
				.reset()
				.then(() =>
					showToast(
						'The shipped theme, layout and keys are back. keys.json was set aside.',
						'success'
					)
				),
		'mods.reload': () => void customization.reload()
	};

	function runCommand(command: CommandId) {
		commandHandlers[command]();
	}

	let familyNames = $derived(
		new Map((catalogue?.families ?? []).map((family) => [family.id, family.name]))
	);
	let modsByName = $derived(new Map(customization.snapshot.mods.map((mod) => [mod.name, mod])));
	let modContext = $derived<ModContext>({
		appearance: resolvedTheme,
		view,
		// A mod is told about families on this computer. A Discover family open in the
		// inspector is not one, so nothing is selected as far as a mod can see.
		selectedFamilyId: discoverPreviewOpen ? null : (selectedFamily?.id ?? null)
	});
	let panelRevision = $derived(
		`${modRevision}:${customization.snapshot.revision}:${customization.snapshot.activeTheme.id}`
	);

	function familyName(id: string): string | null {
		return familyNames.get(id) ?? null;
	}

	function layoutLabel(node: LayoutNode): string {
		if (node.type === 'mod') return modsByName.get(node.mod)?.title ?? node.mod;
		if (node.type === 'navigation') return 'Navigation';
		if (node.type === 'view') return 'View';
		return 'Panels';
	}

	function handleModIntent(intent: ModIntent) {
		switch (intent.type) {
			case 'select':
				if (familyNames.has(intent.familyId)) selectFamily(intent.familyId);
				break;
			case 'navigate':
				if (VIEWS.includes(intent.view as AppView)) navigate(intent.view as AppView);
				break;
			case 'preview':
				openFamilyPreview(intent.familyId);
				break;
			case 'request':
				runCommand(intent.command);
				break;
		}
	}

	function runModPaletteAction(name: string, action: string) {
		void dispatchModEvent(
			name,
			{ kind: 'palette', nodeId: '', action, value: null },
			modContext
		)
			.then((result) => {
				if (result.problem) showToast(result.problem, 'error');
				for (const intent of result.intents) handleModIntent(intent);
				modRevision += 1;
			})
			.catch(() => showToast('That mod could not be reached.', 'error'));
	}

	let paletteItems = $derived.by((): PaletteItem[] => {
		const { snapshot } = customization;
		const bindings = snapshot.keys.bindings;
		const commands = (Object.keys(COMMANDS) as CommandId[])
			.filter((command) => command !== 'palette.open' && command !== 'library.clearSearch')
			.map((command) => ({
				id: `command:${command}`,
				title: COMMANDS[command].title,
				source: COMMANDS[command].group,
				hint: chordLabel(bindings, command),
				run: () => runCommand(command)
			}));
		const themes = snapshot.themes
			.filter((theme) => theme.id !== snapshot.activeTheme.id)
			.map((theme) => ({
				id: `theme:${theme.id}`,
				title: `Use ${theme.name}`,
				source: 'Theme',
				icon: 'sparkle' as const,
				run: () => void customization.setTheme(theme.id).then(reportRefusal)
			}));
		const layouts = snapshot.layouts
			.filter((layout) => layout.id !== snapshot.activeLayout.id)
			.map((layout) => ({
				id: `layout:${layout.id}`,
				title: `Use the ${layout.name} layout`,
				source: 'Layout',
				icon: 'sidebar' as const,
				run: () => void customization.setLayout(layout.id).then(reportRefusal)
			}));
		const mods = snapshot.mods
			.filter((mod) => mod.enabled && mod.running)
			.flatMap((mod) =>
				mod.palette.map((entry) => ({
					id: `mod:${mod.name}:${entry.action}`,
					title: entry.title,
					source: mod.title,
					icon: 'sparkle' as const,
					run: () => runModPaletteAction(mod.name, entry.action)
				}))
			);
		return [...commands, ...themes, ...layouts, ...mods];
	});

	function setDensity(value: DensityPreference) {
		density = value;
		savePreferences();
	}

	function setPreviewText(value: string) {
		previewText = value;
		queuePreferencesSave();
	}

	function toggleSidebar() {
		sidebarCollapsed = !sidebarCollapsed;
		savePreferences();
	}

	function toggleControls() {
		controlsCollapsed = !controlsCollapsed;
		savePreferences();
	}

	async function refreshCatalogue() {
		loading = true;
		errorMessage = '';
		const isNative = '__TAURI_INTERNALS__' in window;
		catalogueMode = isNative ? 'native' : 'browser';

		if (!isNative) {
			catalogue = createBrowserCatalogue();
			selectedFamilyId = null;
			previewWeight = nearestWeight(catalogue.families[0]?.weights ?? [400], 400);
			loading = false;
			return;
		}

		try {
			catalogue = await scanInstalledFonts();
			selectedFamilyId = null;
			// An install from a Discover family's preview ends in this scan. The tester there is
			// still on screen, so its weight is left where the person put it.
			if (!discoverPreviewOpen) {
				previewWeight = nearestWeight(catalogue.families[0]?.weights ?? [400], 400);
			}
		} catch (error) {
			catalogue = null;
			errorMessage = commandErrorMessage(error);
		} finally {
			loading = false;
		}
	}

	function commandErrorMessage(error: unknown): string {
		if (typeof error === 'object' && error && 'message' in error) {
			return String(error.message);
		}
		return 'FontNest could not read the installed font catalogue. Try scanning again.';
	}

	function selectFamily(familyId: string) {
		// Selecting a family on this computer is what the preview view shows from here on.
		discoverPreviewId = null;
		selectedFamilyId = familyId;
		const family = catalogue?.families.find((candidate) => candidate.id === familyId);
		if (family) previewWeight = nearestWeight(family.weights, previewWeight);
	}

	function openFamilyPreview(familyId: string) {
		const family = catalogue?.families.find((candidate) => candidate.id === familyId);
		if (!family) return;

		selectFamily(familyId);
		view = 'preview';
		if (!pinnedFamilyIds.includes(familyId)) {
			pinnedFamilyIds = [...pinnedFamilyIds, familyId];
			savePreferences();
			showToast(`${family.name} added to saved previews.`, 'success');
		}
	}

	/**
	 * Opens a family from the Discover catalogue in the inspector and saves it to the sidebar,
	 * the way opening a library family does. Nothing is fetched here: the inspector asks Rust
	 * for each file as the part of the page that draws it comes into view.
	 */
	function openDiscoverPreview(familyId: string, familyName?: string) {
		if (!isDiscoverFamilyId(familyId)) return;

		discoverPreviewId = familyId;
		view = 'preview';
		if (!pinnedFamilyIds.includes(familyId)) {
			pinnedFamilyIds = [...pinnedFamilyIds, familyId];
			savePreferences();
			showToast(
				`${familyName ?? savedPreviewName(familyId)} added to saved previews.`,
				'success'
			);
		}
	}

	/** Opens a saved preview from its tab, whichever kind of family it is. */
	function openSavedPreview(familyId: string) {
		if (isDiscoverFamilyId(familyId)) openDiscoverPreview(familyId);
		else openFamilyPreview(familyId);
	}

	function savedPreviewName(familyId: string): string {
		const name = isDiscoverFamilyId(familyId)
			? discoverPins.get(familyId)?.name
			: catalogue?.families.find((candidate) => candidate.id === familyId)?.name;
		return name ?? 'Preview';
	}

	function closeFamilyPreview(familyId: string) {
		if (!pinnedFamilyIds.includes(familyId)) return;

		const name = savedPreviewName(familyId);
		pinnedFamilyIds = pinnedFamilyIds.filter((candidate) => candidate !== familyId);
		// Closing the tab that is on screen goes back to the list the family came from.
		if (discoverPreviewOpen) {
			if (discoverPreviewId === familyId) view = 'discover';
		} else if (view === 'preview' && selectedFamilyId === familyId) {
			view = 'library';
		}
		savePreferences();
		showToast(`${name} closed.`, 'success');
	}

	function reorderPinnedFamily(
		draggedFamilyId: string,
		targetFamilyId: string,
		position: ReorderPosition
	) {
		const reordered = reorderIds(pinnedFamilyIds, draggedFamilyId, targetFamilyId, position);
		if (reordered.every((familyId, index) => familyId === pinnedFamilyIds[index])) return;
		pinnedFamilyIds = reordered;
		savePreferences();
	}

	/**
	 * Saving a family is one click from the catalogue row, so it must not move the user:
	 * the list keeps its scroll position and the family lands in the sidebar's saved
	 * previews. Opening the preview is a separate, deliberate action.
	 */
	function toggleFamilyPinned(familyId: string) {
		const family = catalogue?.families.find((candidate) => candidate.id === familyId);
		if (!family) return;

		const isPinned = pinnedFamilyIds.includes(familyId);
		pinnedFamilyIds = isPinned
			? pinnedFamilyIds.filter((candidate) => candidate !== familyId)
			: [...pinnedFamilyIds, familyId];
		savePreferences();
		showToast(
			isPinned
				? `${family.name} removed from saved previews.`
				: `${family.name} added to saved previews.`,
			'success'
		);
	}

	function toggleSelectedFamilyPinned() {
		if (selectedFamily) toggleFamilyPinned(selectedFamily.id);
	}

	/**
	 * Save on a Discover row, and Save to sidebar in a Discover family's preview. Like saving a
	 * library family, it leaves the person where they are. A row passes the family's name, which
	 * the sidebar has not read yet for a family that was never saved.
	 */
	function toggleDiscoverPinned(familyId: string, familyName?: string) {
		if (!isDiscoverFamilyId(familyId)) return;

		const name = familyName ?? savedPreviewName(familyId);
		const isPinned = pinnedFamilyIds.includes(familyId);
		pinnedFamilyIds = isPinned
			? pinnedFamilyIds.filter((candidate) => candidate !== familyId)
			: [...pinnedFamilyIds, familyId];
		savePreferences();
		showToast(
			isPinned ? `${name} removed from saved previews.` : `${name} added to saved previews.`,
			'success'
		);
	}

	/** From a Discover family's preview to the copy FontNest installed, in the library's list. */
	function showInLibrary(familyName: string) {
		updateGlobalSearch(familyName);
	}

	function reviewConflict(familyId: string) {
		selectFamily(familyId);
		view = getConflictDestination('review');
	}

	function inspectConflict(familyId: string) {
		selectFamily(familyId);
		view = getConflictDestination('inspect');
	}

	function updateGlobalSearch(value: string) {
		view = 'library';
		library.setSearch(value);
	}

	/** What the title bar's box holds: Discover's query on Discover, the library's everywhere else. */
	let titleSearch = $derived(view === 'discover' ? discoverSearch : library.search);

	function searchFromTitleBar(value: string) {
		if (view === 'discover') discoverSearch = value;
		else updateGlobalSearch(value);
	}

	function focusSearch() {
		requestAnimationFrame(() => {
			document.querySelector<HTMLInputElement>('[data-font-search]')?.focus();
		});
	}

	function toggleFamily(familyId: string) {
		if (selectedFamilyId === familyId) {
			selectedFamilyId = null;
			return;
		}
		selectFamily(familyId);
	}

	// Local font files reach the web view only after the Rust boundary validates them.
	// The picker returns a trusted path; validate_font_file parses every face and hands
	// back an opaque handle plus a synthetic family, which the preview modal renders.
	async function openPreviewFilePicker() {
		try {
			const validated = await importLocalFontPreview();
			if (!validated) return;
			releaseLocalFontPreview(localPreview?.previewFamily);
			localPreview = validated;
		} catch (error) {
			showToast(commandErrorMessage(error), 'error');
		}
	}

	/**
	 * Asks for font files and shows what FontNest found in them. Nothing is installed here: the
	 * review is a report, and the import only happens if the person says so.
	 */
	async function openImportPicker() {
		try {
			const plan = await reviewChosenFonts(false);
			if (!plan) return;
			importOutcomes = null;
			importPlan = plan;
		} catch (error) {
			showToast(commandErrorMessage(error), 'error');
		}
	}

	async function confirmImport() {
		if (!importPlan || importRunning) return;
		importRunning = true;
		try {
			importOutcomes = await importReviewed(importPlan);
			// Fonts the computer now has are fonts the catalogue should know about.
			if (importOutcomes.some((outcome) => outcome.installed)) await refreshCatalogue();
		} catch (error) {
			showToast(commandErrorMessage(error), 'error');
			closeImport();
		} finally {
			importRunning = false;
		}
	}

	/**
	 * Reads what FontNest has installed and set aside. Read-only and cheap, so it runs whenever
	 * Settings opens rather than being cached into staleness.
	 */
	async function refreshManagedInventory() {
		if (catalogueMode !== 'native') return;
		// Operations end close together, so reads of the list overlap. Only the newest one shows:
		// an older read can come back later than it and list a font that has gone since.
		const read = ++managedInventoryReads;
		try {
			const status = await managedStorageStatus();
			fontPlatform.note(status);
			if (read !== managedInventoryReads) return;
			ledgerDamaged = status.reason === 'ledgerDamaged';
			if (ledgerDamaged) {
				// There is no list to read, and Settings says why instead of failing to read it.
				managedInventory = EMPTY_INVENTORY;
				return;
			}
			const inventory = await managedFontInventory();
			if (read === managedInventoryReads) managedInventory = inventory;
		} catch (error) {
			showToast(commandErrorMessage(error), 'error');
		}
	}

	function closeImport() {
		if (importRunning) return;
		importPlan = null;
		importOutcomes = null;
	}

	function closeLocalPreview() {
		releaseLocalFontPreview(localPreview?.previewFamily);
		localPreview = null;
	}

	function copyValue(label: string, value: string) {
		void writeClipboardText(value).then((copied) => {
			if (copied) showToast(`${label} copied.`, 'success');
			else showToast('FontNest could not reach the clipboard.', 'error');
		});
	}

	// Font files are reachable only through the backend: the web view holds an opaque face
	// ID, and the Rust side is what turns it back into a path.
	async function revealFaceFile(faceId: string) {
		try {
			// Windows presents its own font directory as a control panel rather than a
			// folder, and files inside it cannot be selected, so system fonts open the
			// folder instead. On Linux the folder is all that is ever opened. Say so rather
			// than leaving the user hunting for a highlight.
			if (!(await revealFontFaceFile(faceId))) {
				showToast(fontPlatform.copy.revealedFolder, 'success');
			}
		} catch (error) {
			showToast(commandErrorMessage(error), 'error');
		}
	}

	async function copyFaceFilePath(faceId: string) {
		try {
			copyValue('File path', await fontFaceFilePath(faceId));
		} catch (error) {
			showToast(commandErrorMessage(error), 'error');
		}
	}

	function familyMenu(family: FontFamilySummary) {
		const firstFaceId = family.faces[0]?.id;
		return familyContextMenu({
			family,
			expanded: selectedFamilyId === family.id,
			pinned: pinnedFamilyIds.includes(family.id),
			native: catalogueMode === 'native',
			onToggleExpanded: () => toggleFamily(family.id),
			onOpenPreview: () => openFamilyPreview(family.id),
			onClosePreview: () => closeFamilyPreview(family.id),
			onReviewConflict: () => reviewConflict(family.id),
			onUseAsPreviewText: () => {
				setPreviewText(family.name);
				library.specimenMode = 'custom';
				showToast('Preview text updated.', 'success');
			},
			onRevealFile: () => firstFaceId && void revealFaceFile(firstFaceId),
			onCopyFilePath: () => firstFaceId && void copyFaceFilePath(firstFaceId),
			onCopy: copyValue
		});
	}

	function faceMenu(family: FontFamilySummary, face: FontFamilySummary['faces'][number]) {
		return faceContextMenu({
			familyName: family.name,
			face,
			native: catalogueMode === 'native',
			onRevealFile: () => void revealFaceFile(face.id),
			onCopyFilePath: () => void copyFaceFilePath(face.id),
			onCopy: copyValue
		});
	}

	function showToast(message: string, tone: Toast['tone']) {
		if (toastTimer) clearTimeout(toastTimer);
		toast = { message, tone };
		toastTimer = setTimeout(() => {
			toast = null;
		}, 5000);
	}
</script>

<svelte:head>
	<title>FontNest — Working type archive</title>
	<meta
		name="description"
		content="Browse, preview, and inspect the fonts installed on your computer."
	/>
</svelte:head>

<a class="skip-link" href="#main-content">Skip to font catalogue</a>

<AppTitleBar
	search={titleSearch}
	searchLabel={view === 'discover' ? 'Search Google Fonts' : 'Search your fonts'}
	{loading}
	{theme}
	settingsActive={view === 'settings'}
	{sidebarCollapsed}
	onSearch={searchFromTitleBar}
	onNavigate={navigate}
	onToggleTheme={toggleTheme}
	onToggleSidebar={toggleSidebar}
	onRefresh={() => void refreshCatalogue()}
	onPreview={openPreviewFilePicker}
/>

<div
	class:compact={density === 'compact'}
	class:sidebar-collapsed={sidebarCollapsed}
	class="app-shell"
>
	<LayoutNodeView
		node={customization.snapshot.activeLayout.root}
		navigation={navigationRegion}
		view={viewRegion}
		panel={modRegion}
		labelFor={layoutLabel}
	/>
</div>

{#snippet navigationRegion()}
	<AppNavigation
		{view}
		familyCount={catalogue?.familyCount ?? 0}
		conflictCount={catalogue?.conflictCount ?? 0}
		{loading}
		collapsed={sidebarCollapsed}
		{pinnedFamilies}
		{unseenRelease}
		activeFamilyId={view === 'preview'
			? (discoverPreviewId ?? selectedFamily?.id ?? null)
			: null}
		onNavigate={navigate}
		onOpenPreview={openSavedPreview}
		onClosePreview={closeFamilyPreview}
		onReorderPreview={reorderPinnedFamily}
		onToggle={toggleSidebar}
		onRefresh={() => void refreshCatalogue()}
		onCopy={copyValue}
	/>
{/snippet}

{#snippet viewRegion()}
	<main id="main-content">
		{#if view === 'library'}
			<LibraryView
				{library}
				{catalogue}
				{catalogueMode}
				{loading}
				{errorMessage}
				{prefersReducedMotion}
				{density}
				{previewText}
				{pinnedFamilyIds}
				{selectedFamilyId}
				{filteredFamilies}
				{controlsCollapsed}
				bind:libraryScrollElement
				onToggleControls={toggleControls}
				onSetPreviewText={setPreviewText}
				onRefreshCatalogue={refreshCatalogue}
				onImport={openImportPicker}
				onPreviewFile={openPreviewFilePicker}
				onOpenFamilyPreview={openFamilyPreview}
				onToggleFamily={toggleFamily}
				onTogglePinned={toggleFamilyPinned}
				onReviewConflict={reviewConflict}
				{familyMenu}
				{faceMenu}
			/>
		{:else if view === 'discover'}
			<DiscoverView
				search={discoverSearch}
				onSearch={(value) => (discoverSearch = value)}
				{installedFamilyNames}
				savedFamilyIds={pinnedFamilyIds}
				{previewText}
				onPreviewText={setPreviewText}
				{quickInstall}
				onInstalled={refreshCatalogue}
				onOpenPreview={openDiscoverPreview}
				onClosePreview={closeFamilyPreview}
				onToggleSaved={toggleDiscoverPinned}
				onToast={showToast}
				{controlsCollapsed}
				onToggleControls={toggleControls}
			/>
		{:else if view === 'duplicates'}
			<ConflictsView families={conflictFamilies} onInspect={inspectConflict} />
		{:else if view === 'preview' && discoverPreviewId}
			{#key discoverPreviewId}
				<DiscoverPreviewView
					familyId={discoverPreviewId}
					{installedFamilyNames}
					{previewText}
					{previewSize}
					{previewWeight}
					pinned={pinnedFamilyIds.includes(discoverPreviewId)}
					native={catalogueMode === 'native'}
					{quickInstall}
					onBack={() => (view = 'discover')}
					onTogglePinned={() =>
						discoverPreviewId && toggleDiscoverPinned(discoverPreviewId)}
					onPreviewText={setPreviewText}
					onPreviewSize={(value) => (previewSize = value)}
					onPreviewWeight={(value) => (previewWeight = value)}
					onCopy={copyValue}
					onInstalled={refreshCatalogue}
					onShowInLibrary={showInLibrary}
					onToast={showToast}
					specimenTemplates={customization.snapshot.specimens}
				/>
			{/key}
		{:else if view === 'preview'}
			<FontPreviewView
				family={selectedFamily}
				{previewText}
				{previewSize}
				{previewWeight}
				pinned={selectedFamily ? pinnedFamilyIds.includes(selectedFamily.id) : false}
				native={catalogueMode === 'native'}
				onBack={() => (view = 'library')}
				onTogglePinned={toggleSelectedFamilyPinned}
				onPreviewText={setPreviewText}
				onPreviewSize={(value) => (previewSize = value)}
				onPreviewWeight={(value) => (previewWeight = value)}
				onCopy={copyValue}
				onRevealFile={(faceId) => void revealFaceFile(faceId)}
				onCopyFilePath={(faceId) => void copyFaceFilePath(faceId)}
				specimenTemplates={customization.snapshot.specimens}
			/>
		{:else if view === 'whatsNew'}
			<PatchNotesView />
		{:else}
			<SettingsView
				{theme}
				{density}
				{focusOutlines}
				{quickInstall}
				{previewText}
				onTheme={setTheme}
				onDensity={setDensity}
				onFocusOutlines={setFocusOutlines}
				onQuickInstall={setQuickInstall}
				onPreviewText={setPreviewText}
				onViewReleaseNotes={() => navigate('whatsNew')}
				inventory={managedInventory}
				pending={managedOperations.pending}
				problems={managedOperations.problems}
				onRemove={(font) => void managedOperations.remove(font)}
				onRestore={(font) => void managedOperations.restore(font)}
				onDiscard={(font) => void managedOperations.discard(font)}
				{ledgerDamaged}
				rebuild={ledgerRebuild}
				{customization}
				bindings={customization.snapshot.keys.bindings}
				onToast={showToast}
			/>
		{/if}
	</main>
{/snippet}

{#snippet modRegion(name: string)}
	<ModPanel
		{name}
		summary={modsByName.get(name)}
		context={modContext}
		revision={panelRevision}
		{previewText}
		{familyName}
		onIntent={handleModIntent}
		onOpenSettings={() => navigate('settings')}
	/>
{/snippet}

<ContextMenu
	{resolvedTheme}
	{sidebarCollapsed}
	{controlsCollapsed}
	{controlsAvailable}
	onToast={showToast}
	onRefresh={() => void refreshCatalogue()}
	onToggleTheme={toggleTheme}
	onToggleSidebar={toggleSidebar}
	onToggleControls={toggleControls}
	onNavigate={navigate}
	onSearch={updateGlobalSearch}
	onPreviewText={setPreviewText}
/>

{#if toast}
	<div class:error={toast.tone === 'error'} class="toast" role="status" aria-live="polite">
		<Icon name={toast.tone === 'error' ? 'alert' : 'check'} size={17} />
		<span>{toast.message}</span>
		<button type="button" aria-label="Dismiss notification" onclick={() => (toast = null)}>
			<Icon name="close" size={16} />
		</button>
	</div>
{/if}

{#if localPreview}
	<LocalFontPreview font={localPreview} {previewText} onClose={closeLocalPreview} />
{/if}

{#if paletteOpen}
	<CommandPalette
		items={paletteItems}
		families={catalogue?.families ?? []}
		onOpenFamily={openFamilyPreview}
		onClose={() => (paletteOpen = false)}
	/>
{/if}

{#if importPlan}
	<FontImportReview
		plan={importPlan}
		outcomes={importOutcomes}
		importing={importRunning}
		onConfirm={confirmImport}
		onClose={closeImport}
	/>
{/if}

<style>
	.app-shell {
		--titlebar-height: 48px;
		--app-content-height: calc(100dvh - var(--titlebar-height));

		--layout-navigation-width: 208px;

		display: flex;
		height: var(--app-content-height);
		min-height: 0;
		overflow: hidden;
		color: var(--color-text);
		/* The ground shows through; it is painted on the body so it spans the whole window. */
		background: transparent;
	}

	.app-shell > :global(.layout-box) {
		flex: 1 1 auto;
	}

	.app-shell :global(.layout-navigation) {
		transition: flex-basis var(--motion-standard);
	}

	.app-shell.sidebar-collapsed {
		--layout-navigation-width: 56px;
	}

	main {
		min-width: 0;
		min-height: 0;
		overflow: auto;
		background: var(--paint-view);
		-webkit-backdrop-filter: var(--blur-view);
		backdrop-filter: var(--blur-view);
	}

	.toast {
		position: fixed;
		right: 20px;
		bottom: 20px;
		z-index: var(--z-toast);
		display: grid;
		grid-template-columns: auto minmax(0, 1fr) auto;
		max-width: min(440px, calc(100vw - 32px));
		align-items: center;
		gap: 10px;
		padding: 12px 12px 12px 14px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-lg);
		color: var(--color-success);
		background: var(--color-raised);
		box-shadow: var(--shadow-floating);
		font-size: var(--text-body-sm);
		animation: toast-in var(--motion-standard);
	}

	.toast.error {
		color: var(--color-danger);
	}

	.toast span {
		color: var(--color-text);
	}

	.toast button {
		display: grid;
		width: 32px;
		height: 32px;
		place-items: center;
		border: 0;
		border-radius: var(--radius-sm);
		color: var(--color-muted);
		background: transparent;
		cursor: pointer;
	}

	.toast button:hover {
		color: var(--color-text);
		background: var(--color-selected);
	}

	@keyframes toast-in {
		from {
			opacity: 0;
			transform: translateY(8px);
		}
	}

	/* A narrow window keeps its sidebar; it just becomes an icon rail. Folding it into a
	   horizontal strip above the content reads as a different app every time you resize. */
	@media (max-width: 819px) {
		.app-shell,
		.app-shell.sidebar-collapsed {
			--layout-navigation-width: 56px;
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.app-shell :global(.layout-navigation) {
			transition: none;
		}
	}

	@media (max-width: 700px) {
		.toast {
			right: 16px;
			bottom: 16px;
			left: 16px;
		}
	}
</style>
