<script lang="ts">
	import { onDestroy, onMount, untrack } from 'svelte';
	import { SvelteMap, SvelteSet } from 'svelte/reactivity';

	import { weightName } from '$lib/fonts/weights';

	import type { GoogleFontArtifactSummary } from '$lib/bindings/GoogleFontArtifactSummary';
	import type { GoogleFontFamilyDetails } from '$lib/bindings/GoogleFontFamilyDetails';
	import type { GoogleFontFamilySummary } from '$lib/bindings/GoogleFontFamilySummary';
	import type { GoogleFontInstallResult } from '$lib/bindings/GoogleFontInstallResult';
	import type { GoogleFontPage } from '$lib/bindings/GoogleFontPage';
	import type { ManagedStorageRecovery } from '$lib/bindings/ManagedStorageRecovery';
	import type { ManagedStorageStatus } from '$lib/bindings/ManagedStorageStatus';
	import { contextMenu } from '$lib/context-menu/action';
	import { writeClipboardText } from '$lib/context-menu/clipboard';
	import { discoverFamilyContextMenu } from '$lib/context-menu/entries';
	import { KeyedTaskQueue, pickPreviewEvictionCandidate } from '$lib/discover/preview-queue';
	import { pickPreviewArtifact } from '$lib/discover/preview-weights';
	import { managedRecoveryNotice } from '$lib/discover/recovery-notice';
	import { removalRefusalNote } from '$lib/fonts/removal-refusals';
	import {
		activateInstalledGoogleFont,
		deactivateGoogleFontArtifacts
	} from '$lib/fonts/session-fonts';
	import {
		getGoogleFontDetails,
		installGoogleFont,
		listGoogleFonts,
		managedStorageStatus,
		prepareGoogleFontPreview,
		uninstallGoogleFont
	} from '$lib/tauri/commands';

	import CataloguePanel, { type FilterGroup, type PanelStatus } from './CataloguePanel.svelte';
	import type { DiscoverFilterOption } from './DiscoverFilterMenu.svelte';
	import Icon from './Icon.svelte';

	type FilterKey = 'category' | 'subset' | 'technology' | 'availability' | 'sort';
	type SpecimenMode = 'names' | 'custom';
	type PreviewStatus = 'idle' | 'loading' | 'loaded' | 'error';
	type LoadedPreview = { face: FontFace; fontFamily: string };
	/** Where a family's row Install button is. No entry means it is ready to be pressed. */
	type RowInstallState = 'installing' | 'installed';

	const PAGE_SIZE = 40;
	const MAX_LOADED_PREVIEWS = 24;
	const PREVIEW_CONCURRENCY = 3;
	const DEFAULT_SPECIMEN_SIZE = 112;
	const DEFAULT_SPECIMEN_WEIGHT = 400;
	const WEIGHT_NOTE_LINGER_MS = 2600;
	const DEFAULT_SORT = 'trending';
	const SKELETON_ROWS = [0, 1, 2, 3];

	// Why FontNest is running as a read-only catalogue this session. The backend refuses managed
	// operations in every one of these cases, so Discover explains it up front instead of letting
	// the refusal arrive as a failed install.
	const MANAGED_STORAGE_NOTICES: Record<ManagedStorageRecovery, string> = {
		ledgerUnavailable:
			'FontNest could not open its font ledger, so installing is off until it recovers',
		schemaTooNew: 'This font ledger comes from a newer FontNest. Update FontNest to install',
		locked: 'Another FontNest is already managing fonts on this computer',
		ledgerDamaged:
			'The font ledger is damaged, so installing is off. Fonts already installed stay as they are',
		managedFolderUnusable:
			'FontNest cannot use the folder fonts are installed into or set aside in, so installing is off'
	};

	const CATEGORY_OPTIONS: DiscoverFilterOption[] = [
		{ value: 'all', label: 'All categories' },
		{ value: 'sans-serif', label: 'Sans serif' },
		{ value: 'serif', label: 'Serif' },
		{ value: 'monospace', label: 'Monospace' },
		{ value: 'display', label: 'Display' },
		{ value: 'handwriting', label: 'Handwriting' }
	];
	const SUBSET_OPTIONS: DiscoverFilterOption[] = [
		{ value: 'all', label: 'All scripts' },
		{ value: 'latin', label: 'Latin' },
		{ value: 'cyrillic', label: 'Cyrillic' },
		{ value: 'greek', label: 'Greek' },
		{ value: 'arabic', label: 'Arabic' },
		{ value: 'devanagari', label: 'Devanagari' },
		{ value: 'hebrew', label: 'Hebrew' },
		{ value: 'thai', label: 'Thai' },
		{ value: 'vietnamese', label: 'Vietnamese' }
	];
	const TECHNOLOGY_OPTIONS: DiscoverFilterOption[] = [
		{ value: 'all', label: 'Any technology' },
		{ value: 'variable', label: 'Variable', description: 'One or more variable axes' },
		{ value: 'static', label: 'Static', description: 'Individual font files' }
	];
	const AVAILABILITY_OPTIONS: DiscoverFilterOption[] = [
		{ value: 'all', label: 'Any availability' },
		{ value: 'available', label: 'Available', description: 'Not managed by FontNest' },
		{ value: 'managed', label: 'Managed', description: 'Installed through FontNest' }
	];
	const SORT_OPTIONS: DiscoverFilterOption[] = [
		{ value: 'trending', label: 'Trending' },
		{ value: 'popular', label: 'Most popular' },
		{ value: 'name-asc', label: 'Name A–Z' },
		{ value: 'name-desc', label: 'Name Z–A' },
		{ value: 'recent', label: 'Recently updated' },
		{ value: 'styles', label: 'Most styles' }
	];

	const SAMPLE_FAMILIES: GoogleFontFamilySummary[] = [
		{
			id: 'gf:inter',
			family: 'Inter',
			category: 'sans-serif',
			subsets: ['latin', 'latin-ext', 'cyrillic'],
			license: 'OFL-1.1',
			artifactCount: 2,
			previewArtifactId: 'gf:inter:preview',
			variable: true,
			lastModified: '2026-06-18',
			installed: true
		},
		{
			id: 'gf:jetbrains-mono',
			family: 'JetBrains Mono',
			category: 'monospace',
			subsets: ['latin', 'latin-ext', 'cyrillic'],
			license: 'OFL-1.1',
			artifactCount: 2,
			previewArtifactId: 'gf:jetbrains-mono:preview',
			variable: true,
			lastModified: '2026-05-22',
			installed: false
		},
		{
			id: 'gf:noto-sans',
			family: 'Noto Sans',
			category: 'sans-serif',
			subsets: ['latin', 'greek', 'cyrillic', 'devanagari'],
			license: 'OFL-1.1',
			artifactCount: 4,
			previewArtifactId: 'gf:noto-sans:preview',
			variable: true,
			lastModified: '2026-04-03',
			installed: false
		},
		{
			id: 'gf:playfair-display',
			family: 'Playfair Display',
			category: 'serif',
			subsets: ['latin', 'latin-ext', 'vietnamese'],
			license: 'OFL-1.1',
			artifactCount: 2,
			previewArtifactId: 'gf:playfair-display:preview',
			variable: true,
			lastModified: '2026-03-14',
			installed: false
		},
		{
			id: 'gf:roboto',
			family: 'Roboto',
			category: 'sans-serif',
			subsets: ['latin', 'greek', 'cyrillic'],
			license: 'Apache-2.0',
			artifactCount: 8,
			previewArtifactId: 'gf:roboto:preview',
			variable: false,
			lastModified: '2026-02-11',
			installed: false
		},
		{
			id: 'gf:source-serif-4',
			family: 'Source Serif 4',
			category: 'serif',
			subsets: ['latin', 'latin-ext', 'vietnamese'],
			license: 'OFL-1.1',
			artifactCount: 2,
			previewArtifactId: 'gf:source-serif-4:preview',
			variable: true,
			lastModified: '2026-01-28',
			installed: false
		}
	];

	let {
		search,
		onSearch,
		installedFamilyNames,
		previewText,
		onPreviewText,
		quickInstall,
		onInstalled,
		onToast,
		controlsCollapsed,
		onToggleControls
	}: {
		/** Typed into the title bar, which is the only search box in the window. */
		search: string;
		onSearch: (value: string) => void;
		installedFamilyNames: string[];
		previewText: string;
		onPreviewText: (value: string) => void;
		/** Whether Install on a row installs straight away rather than opening the review. */
		quickInstall: boolean;
		onInstalled: () => void | Promise<void>;
		onToast: (message: string, tone: 'success' | 'error') => void;
		/** Whether the controls panel on the right is folded to its rail. The route remembers it. */
		controlsCollapsed: boolean;
		onToggleControls: () => void;
	} = $props();

	let nativeMode = $state(false);
	let managedStorage = $state<ManagedStorageStatus | null>(null);
	let page = $state<GoogleFontPage | null>(null);
	let details = $state<GoogleFontFamilyDetails | null>(null);
	let selectedFamilyId = $state<string | null>(null);
	let selectedArtifactIds = $state<string[]>([]);
	let category = $state('all');
	let subset = $state('all');
	let technology = $state('all');
	let availability = $state('all');
	let sort = $state(DEFAULT_SORT);
	let specimenMode = $state<SpecimenMode>('names');
	let specimenSize = $state(DEFAULT_SPECIMEN_SIZE);
	let specimenWeight = $state(DEFAULT_SPECIMEN_WEIGHT);
	let weightNotesVisible = $state(false);
	let loadingCatalogue = $state(true);
	let loadMoreSentinel = $state<HTMLElement | null>(null);
	let loadingDetails = $state(false);
	let installing = $state(false);
	let confirmingInstall = $state(false);
	let removing = $state(false);
	let confirmingRemoval = $state(false);
	let catalogueError = $state('');
	let detailsError = $state('');
	let previewFamilies = $state<Record<string, string>>({});
	let previewStatuses = $state<Record<string, PreviewStatus>>({});
	/** The specimen weight each family's loaded preview was fetched for. */
	let previewWeights = $state<Record<string, number>>({});
	/** The weight the loaded file actually draws, which a static family may round off. */
	let renderWeights = $state<Record<string, number>>({});
	let discoverScroll = $state<HTMLElement>();
	/** The query the list was last loaded for, so a search reloads it once it settles. */
	let searchedFor: string | null = null;
	let installDialog = $state<HTMLDialogElement>();
	let removalDialog = $state<HTMLDialogElement>();
	let searchTimer: ReturnType<typeof setTimeout> | undefined;
	let weightTimer: ReturnType<typeof setTimeout> | undefined;
	let weightNoteTimer: ReturnType<typeof setTimeout> | undefined;
	let catalogueRequest = 0;
	let detailsRequest = 0;
	let destroyed = false;

	const previewQueue = new KeyedTaskQueue<LoadedPreview>(PREVIEW_CONCURRENCY);
	const loadedPreviewFaces = new SvelteMap<string, FontFace>();
	const artifactsByFamily = new SvelteMap<string, GoogleFontArtifactSummary[]>();
	const visiblePreviewIds = new SvelteSet<string>();
	/** Families installing, or installed this visit, from their row or the review. */
	const rowInstalls = new SvelteMap<string, RowInstallState>();
	let previewUseOrder: string[] = [];
	// Installs still running, and whether any of them changed the computer. The installed catalogue
	// is rescanned once when the last of a burst is done, not once per family.
	let installsInFlight = 0;
	let installedSinceRescan = false;

	let installBlockedNotice = $derived(
		managedStorage && !managedStorage.writable && managedStorage.reason
			? MANAGED_STORAGE_NOTICES[managedStorage.reason]
			: ''
	);
	let recoveryNotice = $derived(managedRecoveryNotice(managedStorage));
	let canInstall = $derived(nativeMode && !installBlockedNotice);
	// The row buttons are drawn only where they can work, like every other control.
	let rowActions = $derived(canInstall);
	let localFamilyNames = $derived(
		new Set(installedFamilyNames.map((name) => name.toLocaleLowerCase()))
	);
	let installedArtifacts = $derived(
		(details?.artifacts ?? []).filter((artifact) => artifact.installed)
	);
	let families = $derived(page?.families ?? []);
	let selectedFamily = $derived(
		families.find((family) => family.id === selectedFamilyId) ?? null
	);
	let localFamilyPresent = $derived(
		selectedFamily
			? installedFamilyNames.some(
					(name) => name.toLocaleLowerCase() === selectedFamily.family.toLocaleLowerCase()
				)
			: false
	);
	let selectedBytes = $derived(
		(details?.artifacts ?? [])
			.filter((artifact) => selectedArtifactIds.includes(artifact.id))
			.reduce((total, artifact) => total + artifact.sizeBytes, 0)
	);
	let filterGroups = $derived.by<FilterGroup[]>(() => [
		{ key: 'category', label: 'Category', value: category, options: CATEGORY_OPTIONS },
		{ key: 'subset', label: 'Script', value: subset, options: SUBSET_OPTIONS },
		{ key: 'technology', label: 'Technology', value: technology, options: TECHNOLOGY_OPTIONS },
		{
			key: 'availability',
			label: 'Availability',
			value: availability,
			options: AVAILABILITY_OPTIONS
		}
	]);

	// Where the list comes from is a trust signal, so it stays in the panel; the snapshot it was
	// read from is a hover away.
	let status = $derived<PanelStatus>({
		label: nativeMode ? 'Secure desktop catalogue' : 'Browser fixture',
		title: page?.snapshot ?? 'Reading source snapshot',
		trusted: nativeMode
	});
	let filtering = $derived(filterGroups.some((group) => group.value !== 'all'));
	let hasResettableState = $derived(
		Boolean(search) ||
			filtering ||
			sort !== DEFAULT_SORT ||
			specimenMode !== 'names' ||
			specimenSize !== DEFAULT_SPECIMEN_SIZE ||
			specimenWeight !== DEFAULT_SPECIMEN_WEIGHT
	);

	onMount(() => {
		nativeMode = '__TAURI_INTERNALS__' in window;
		if (nativeMode) {
			void managedStorageStatus()
				.then((status) => {
					if (!destroyed) managedStorage = status;
				})
				.catch(() => {
					// A status FontNest cannot read is itself a reason not to offer installation.
					if (!destroyed)
						managedStorage = {
							writable: false,
							reason: 'ledgerUnavailable',
							recoveredOperations: 0,
							quarantinedOperations: 0
						};
				});
		}
		void loadCatalogue(true);
	});

	// The query arrives from the title bar. The first run only notes it, since onMount loads the
	// list anyway; after that a change reloads once typing pauses.
	$effect(() => {
		const query = search;
		if (searchedFor === null || query === searchedFor) {
			searchedFor = query;
			return;
		}
		searchedFor = query;
		if (searchTimer) clearTimeout(searchTimer);
		searchTimer = setTimeout(() => void loadCatalogue(true), 220);
	});

	$effect(() => {
		if (!installDialog) return;
		if (confirmingInstall && !installDialog.open) {
			installDialog.showModal();
		} else if (!confirmingInstall && installDialog.open) {
			installDialog.close();
		}
	});

	$effect(() => {
		if (!removalDialog) return;
		if (confirmingRemoval && !removalDialog.open) {
			removalDialog.showModal();
		} else if (!confirmingRemoval && removalDialog.open) {
			removalDialog.close();
		}
	});

	$effect(() => {
		const sentinel = loadMoreSentinel;
		if (!sentinel) return;
		const observer = new IntersectionObserver(
			(entries) => {
				if (
					entries.some((entry) => entry.isIntersecting) &&
					!loadingCatalogue &&
					page &&
					page.families.length < page.total
				) {
					void loadCatalogue(false);
				}
			},
			{ rootMargin: '400px' }
		);
		observer.observe(sentinel);
		return () => observer.disconnect();
	});

	// Each family has one file loaded at one weight, so moving the slider means the families
	// on screen have to work out which file they need now. Everything else does it when it
	// scrolls into view. Dragging settles first: a drag crosses every weight on the way.
	$effect(() => {
		const weight = specimenWeight;
		if (weightTimer) clearTimeout(weightTimer);
		weightTimer = setTimeout(() => {
			untrack(() => {
				for (const familyId of visiblePreviewIds) {
					if (previewWeights[familyId] === weight) continue;
					const family = families.find((candidate) => candidate.id === familyId);
					if (family) void requestPreview(family);
				}
			});
		}, 240);
	});

	onDestroy(() => {
		destroyed = true;
		if (searchTimer) clearTimeout(searchTimer);
		if (weightTimer) clearTimeout(weightTimer);
		if (weightNoteTimer) clearTimeout(weightNoteTimer);
		for (const face of loadedPreviewFaces.values()) document.fonts.delete(face);
		loadedPreviewFaces.clear();
		visiblePreviewIds.clear();
	});

	async function loadCatalogue(reset: boolean) {
		const requestId = ++catalogueRequest;
		loadingCatalogue = true;
		catalogueError = '';
		if (reset) {
			page = null;
			clearSelection();
		}

		if (!nativeMode) {
			const matching = filterBrowserFamilies();
			const offset = reset ? 0 : (page?.families.length ?? 0);
			const nextFamilies = matching.slice(offset, offset + PAGE_SIZE);
			page = {
				families: reset ? nextFamilies : [...(page?.families ?? []), ...nextFamilies],
				total: matching.length,
				offset,
				limit: PAGE_SIZE,
				snapshot: 'browser fixture'
			};
			loadingCatalogue = false;
			return;
		}

		try {
			const offset = reset ? 0 : (page?.families.length ?? 0);
			const response = await listGoogleFonts({
				query: search.trim(),
				category,
				subset,
				technology,
				availability,
				sort,
				offset,
				limit: PAGE_SIZE
			});
			if (requestId !== catalogueRequest) return;
			page = reset
				? response
				: { ...response, families: [...(page?.families ?? []), ...response.families] };
		} catch (error) {
			if (requestId !== catalogueRequest) return;
			catalogueError = commandErrorMessage(
				error,
				'The Google Fonts catalogue is unavailable.'
			);
		} finally {
			if (requestId === catalogueRequest) loadingCatalogue = false;
		}
	}

	function filterBrowserFamilies() {
		const queryTerms = search
			.toLocaleLowerCase()
			.split(/\s+/)
			.map((term) => term.trim())
			.filter(Boolean);
		const matching = SAMPLE_FAMILIES.filter((family) => {
			const searchable = [family.family, family.category, family.license, ...family.subsets]
				.join(' ')
				.toLocaleLowerCase();
			return (
				queryTerms.every((term) => searchable.includes(term)) &&
				(category === 'all' || family.category === category) &&
				(subset === 'all' || family.subsets.includes(subset)) &&
				(technology === 'all' || family.variable === (technology === 'variable')) &&
				(availability === 'all' || family.installed === (availability === 'managed'))
			);
		});
		return matching.sort((left, right) => {
			if (sort === 'name-desc') return right.family.localeCompare(left.family);
			if (sort === 'recent') return right.lastModified.localeCompare(left.lastModified);
			if (sort === 'styles') return right.artifactCount - left.artifactCount;
			// The fixtures carry no ranking data, so the sample order stands in for both.
			if (sort === 'trending' || sort === 'popular')
				return SAMPLE_FAMILIES.indexOf(left) - SAMPLE_FAMILIES.indexOf(right);
			return left.family.localeCompare(right.family);
		});
	}

	function updateFilter(key: FilterKey, value: string) {
		if (key === 'category') category = value;
		if (key === 'subset') subset = value;
		if (key === 'technology') technology = value;
		if (key === 'availability') availability = value;
		if (key === 'sort') sort = value;
		void loadCatalogue(true);
	}

	function clearFilters() {
		category = 'all';
		subset = 'all';
		technology = 'all';
		availability = 'all';
		void loadCatalogue(true);
	}

	function resetAll() {
		if (searchTimer) clearTimeout(searchTimer);
		// Noted first, so the search effect does not load the list a second time.
		searchedFor = '';
		onSearch('');
		category = 'all';
		subset = 'all';
		technology = 'all';
		availability = 'all';
		sort = DEFAULT_SORT;
		specimenMode = 'names';
		specimenSize = DEFAULT_SPECIMEN_SIZE;
		specimenWeight = DEFAULT_SPECIMEN_WEIGHT;
		void loadCatalogue(true);
	}

	async function selectFamily(familyId: string) {
		if (selectedFamilyId === familyId) {
			clearSelection();
			return;
		}
		selectedFamilyId = familyId;
		await loadDetails(familyId);
	}

	function clearSelection() {
		detailsRequest += 1;
		selectedFamilyId = null;
		details = null;
		detailsError = '';
		loadingDetails = false;
		selectedArtifactIds = [];
		confirmingInstall = false;
		confirmingRemoval = false;
	}

	async function loadDetails(familyId: string) {
		const requestId = ++detailsRequest;
		loadingDetails = true;
		detailsError = '';
		details = null;

		try {
			const response = nativeMode
				? await getGoogleFontDetails(familyId)
				: sampleDetails(
						SAMPLE_FAMILIES.find((family) => family.id === familyId) ??
							SAMPLE_FAMILIES[0]
					);
			if (requestId !== detailsRequest || selectedFamilyId !== familyId) return;
			details = response;
			artifactsByFamily.set(familyId, response.artifacts);
			selectedArtifactIds = response.artifacts
				.filter((artifact) => !artifact.installed)
				.map((artifact) => artifact.id);
		} catch (error) {
			if (requestId !== detailsRequest || selectedFamilyId !== familyId) return;
			detailsError = commandErrorMessage(error, 'Font details are unavailable.');
		} finally {
			if (requestId === detailsRequest) loadingDetails = false;
		}
	}

	function observePreview(node: HTMLElement, family: GoogleFontFamilySummary) {
		const observer = new IntersectionObserver(
			(entries) => {
				for (const entry of entries) {
					if (entry.isIntersecting) {
						visiblePreviewIds.add(family.id);
						void requestPreview(family);
					} else {
						visiblePreviewIds.delete(family.id);
					}
				}
			},
			{ root: discoverScroll ?? null, rootMargin: '420px 0px', threshold: 0.01 }
		);
		observer.observe(node);

		return {
			destroy() {
				observer.disconnect();
				visiblePreviewIds.delete(family.id);
			}
		};
	}

	/**
	 * The family's artifact list, which names the weight each file draws. It comes from the
	 * manifest that ships with the app rather than the network, and it is cached per family
	 * because the specimen list asks for it again on every weight change.
	 */
	async function familyArtifacts(
		family: GoogleFontFamilySummary
	): Promise<GoogleFontArtifactSummary[]> {
		const cached = artifactsByFamily.get(family.id);
		if (cached) return cached;
		const response = nativeMode ? await getGoogleFontDetails(family.id) : sampleDetails(family);
		artifactsByFamily.set(family.id, response.artifacts);
		return response.artifacts;
	}

	async function resolvePreview(
		family: GoogleFontFamilySummary,
		weight: number
	): Promise<{ artifactId: string; renderWeight: number; variable: boolean }> {
		const fallback = {
			artifactId: family.previewArtifactId,
			renderWeight: weight,
			variable: false
		};
		try {
			const selection = pickPreviewArtifact(await familyArtifacts(family), weight);
			if (!selection) return fallback;
			return {
				artifactId: selection.artifactId,
				// A variable file is drawn at whatever was asked for; a static one is drawn at
				// the weight it actually holds, so nothing on screen is a synthesized fake.
				renderWeight: selection.variable ? weight : (selection.weight ?? weight),
				variable: selection.variable
			};
		} catch {
			return fallback;
		}
	}

	async function requestPreview(family: GoogleFontFamilySummary) {
		const weight = specimenWeight;
		const status = previewStatuses[family.id] ?? 'idle';
		if (previewWeights[family.id] === weight && status !== 'idle') {
			if (status === 'loaded') touchPreview(family.id);
			return;
		}

		if (!nativeMode) {
			previewFamilies[family.id] = `"${family.family}", system-ui, sans-serif`;
			previewWeights[family.id] = weight;
			renderWeights[family.id] = weight;
			previewStatuses[family.id] = 'loaded';
			return;
		}

		previewWeights[family.id] = weight;
		// A family already showing a specimen keeps it while the new weight is fetched, so
		// dragging the slider does not blink the whole list back to skeletons.
		if (status !== 'loaded') previewStatuses[family.id] = 'loading';
		try {
			const target = await resolvePreview(family, weight);
			if (destroyed || previewWeights[family.id] !== weight) return;
			// Keyed by artifact so a weight change mid-flight does not attach to the request
			// for the file the previous weight wanted.
			const loaded = await previewQueue.enqueue(target.artifactId, async () => {
				const preview = await prepareGoogleFontPreview(target.artifactId);
				const face = new FontFace(preview.fontFamily, `url(${preview.previewUrl})`, {
					weight: target.variable ? '1 1000' : String(target.renderWeight)
				});
				await face.load();
				return { face, fontFamily: preview.fontFamily };
			});
			if (destroyed || previewWeights[family.id] !== weight) return;
			replacePreviewFace(family.id, loaded.face);
			previewFamilies[family.id] = `"${loaded.fontFamily}", system-ui, sans-serif`;
			renderWeights[family.id] = target.renderWeight;
			previewStatuses[family.id] = 'loaded';
			if (target.renderWeight !== weight) showWeightNotes();
			touchPreview(family.id);
			enforcePreviewCacheLimit();
		} catch (error) {
			if (destroyed || previewWeights[family.id] !== weight) return;
			// The row says "system fallback" and stays calm about it, which is right for the
			// person reading it and useless for anyone trying to find out why. The reason goes to
			// the console: a whole catalogue failing to preview has a cause worth seeing.
			console.error(`FontNest could not preview ${family.family}.`, error);
			previewStatuses[family.id] = 'error';
		}
	}

	function replacePreviewFace(familyId: string, face: FontFace) {
		const previous = loadedPreviewFaces.get(familyId);
		if (previous && previous !== face) document.fonts.delete(previous);
		document.fonts.add(face);
		loadedPreviewFaces.set(familyId, face);
	}

	function touchPreview(familyId: string) {
		previewUseOrder = [...previewUseOrder.filter((id) => id !== familyId), familyId];
	}

	function enforcePreviewCacheLimit() {
		while (loadedPreviewFaces.size > MAX_LOADED_PREVIEWS) {
			const candidate = pickPreviewEvictionCandidate(
				previewUseOrder,
				visiblePreviewIds,
				selectedFamilyId
			);
			if (!candidate) return;
			const face = loadedPreviewFaces.get(candidate);
			if (face) document.fonts.delete(face);
			loadedPreviewFaces.delete(candidate);
			previewUseOrder = previewUseOrder.filter((id) => id !== candidate);
			delete previewFamilies[candidate];
			delete previewWeights[candidate];
			delete renderWeights[candidate];
			previewStatuses[candidate] = 'idle';
		}
	}

	function previewStatus(familyId: string): PreviewStatus {
		return previewStatuses[familyId] ?? 'idle';
	}

	/**
	 * The weight the loaded file draws. A family that ships no cut at the requested weight
	 * renders at the closest one it has rather than a weight the browser invents.
	 */
	function renderWeight(familyId: string): number {
		return renderWeights[familyId] ?? specimenWeight;
	}

	/**
	 * The note answers a question the user just asked by moving the slider, so it shows itself
	 * then gets out of the way rather than sitting on every row that has no cut that close. The
	 * timer restarts when a preview lands, since the file it needed may have arrived late.
	 */
	function showWeightNotes() {
		weightNotesVisible = true;
		if (weightNoteTimer) clearTimeout(weightNoteTimer);
		weightNoteTimer = setTimeout(() => (weightNotesVisible = false), WEIGHT_NOTE_LINGER_MS);
	}

	function substituteWeightNote(familyId: string): string | null {
		const drawn = renderWeights[familyId];
		if (drawn === undefined || drawn === specimenWeight) return null;
		return `Closest cut: ${weightName(drawn)}`;
	}

	function specimenText(family: GoogleFontFamilySummary) {
		return specimenMode === 'names' ? family.family : previewText.trim() || family.family;
	}

	function toggleArtifact(artifactId: string) {
		selectedArtifactIds = selectedArtifactIds.includes(artifactId)
			? selectedArtifactIds.filter((id) => id !== artifactId)
			: [...selectedArtifactIds, artifactId];
	}

	async function confirmInstall() {
		if (!details || !selectedArtifactIds.length || !canInstall) return;
		const familyId = details.id;
		installing = true;
		rowInstalls.set(familyId, 'installing');
		installsInFlight += 1;
		let changed = false;
		try {
			const artifactsToActivate = details.artifacts.filter((artifact) =>
				selectedArtifactIds.includes(artifact.id)
			);
			const result = await installGoogleFont(familyId, selectedArtifactIds);
			changed = result.installedArtifactIds.length > 0;
			markInstalled(result);
			let livePreviewReady = true;
			try {
				await activateInstalledGoogleFont(result.familyName, artifactsToActivate);
			} catch {
				livePreviewReady = false;
			}
			selectedArtifactIds = [];
			confirmingInstall = false;
			onToast(
				!livePreviewReady
					? `${result.familyName} was installed, but its live preview could not be activated in this session.`
					: result.installedArtifactIds.length
						? `${result.familyName} was installed for your Windows account.`
						: `${result.familyName} is already managed by FontNest.`,
				livePreviewReady ? 'success' : 'error'
			);
		} catch (error) {
			rowInstalls.delete(familyId);
			onToast(commandErrorMessage(error, 'FontNest could not install that font.'), 'error');
		} finally {
			installing = false;
			finishInstall(changed);
		}
	}

	/**
	 * Install on a family's row. With Quick install on, the whole family installs at once. With it
	 * off, or when a family by that name is already on this computer, the review opens with the
	 * whole family selected, because then there is something worth reading first.
	 */
	async function installFromRow(family: GoogleFontFamilySummary) {
		if (!canInstall || rowInstalls.has(family.id)) return;
		if (asksBeforeInstalling(family)) await openInstallReview(family);
		else await quickInstallFamily(family);
	}

	function asksBeforeInstalling(family: GoogleFontFamilySummary): boolean {
		return !quickInstall || localFamilyNames.has(family.family.toLocaleLowerCase());
	}

	async function openInstallReview(family: GoogleFontFamilySummary) {
		if (selectedFamilyId !== family.id) {
			selectedFamilyId = family.id;
			await loadDetails(family.id);
		}
		// Another row may have been opened while this one's files were read.
		if (!details || details.id !== family.id || selectedFamilyId !== family.id) return;
		if (!selectedArtifactIds.length) {
			selectedArtifactIds = details.artifacts
				.filter((artifact) => !artifact.installed)
				.map((artifact) => artifact.id);
		}
		if (selectedArtifactIds.length) confirmingInstall = true;
	}

	async function quickInstallFamily(family: GoogleFontFamilySummary) {
		rowInstalls.set(family.id, 'installing');
		installsInFlight += 1;
		let changed = false;
		try {
			// Usually already here: the row's preview read the same list to pick a file to draw.
			const artifacts = await familyArtifacts(family);
			// Every file is asked for. The backend leaves out what it already installed, so a list
			// this view holds from earlier can never make it skip a file.
			const result = await installGoogleFont(
				family.id,
				artifacts.map((artifact) => artifact.id)
			);
			changed = result.installedArtifactIds.length > 0;
			markInstalled(result);
			onToast(
				changed
					? `${result.familyName} was installed for your Windows account.`
					: `${result.familyName} is already managed by FontNest.`,
				'success'
			);
			// The row says Installed as soon as Windows has the font. Drawing it in this window under
			// its own name follows, and only a failure there is worth interrupting for.
			const landed = new Set(result.installedArtifactIds);
			void activateInstalledGoogleFont(
				result.familyName,
				artifacts.filter((artifact) => landed.has(artifact.id))
			).catch(() =>
				onToast(
					`${result.familyName} was installed, but its live preview could not be activated in this session.`,
					'error'
				)
			);
		} catch (error) {
			rowInstalls.delete(family.id);
			onToast(
				commandErrorMessage(error, `FontNest could not install ${family.family}.`),
				'error'
			);
		} finally {
			finishInstall(changed);
		}
	}

	/** Brings the list, and the open family when it is this one, in line with an install. */
	function markInstalled(result: GoogleFontInstallResult) {
		const installedIds = new Set([
			...result.installedArtifactIds,
			...result.alreadyInstalledArtifactIds
		]);
		rowInstalls.set(result.familyId, 'installed');
		if (details?.id === result.familyId) {
			details = {
				...details,
				artifacts: details.artifacts.map((artifact) => ({
					...artifact,
					installed: artifact.installed || installedIds.has(artifact.id)
				}))
			};
			selectedArtifactIds = selectedArtifactIds.filter((id) => !installedIds.has(id));
		}
		if (page) {
			page = {
				...page,
				families: page.families.map((family) =>
					family.id === result.familyId ? { ...family, installed: true } : family
				)
			};
		}
	}

	/**
	 * The installed catalogue is rescanned in the background once the last install of a burst is
	 * done. Nothing waits for it: a full rescan takes seconds on a large library, and the row has
	 * already said what happened.
	 */
	function finishInstall(changed: boolean) {
		installsInFlight -= 1;
		if (changed) installedSinceRescan = true;
		if (installsInFlight === 0 && installedSinceRescan) {
			installedSinceRescan = false;
			void onInstalled();
		}
	}

	async function confirmRemoval() {
		if (!details || !installedArtifacts.length || !canInstall) return;
		removing = true;
		const familyId = details.id;
		try {
			const result = await uninstallGoogleFont(familyId, []);
			const removedIds = new Set(result.removedArtifactIds);
			deactivateGoogleFontArtifacts(result.familyName, result.removedArtifactIds);
			const remaining = details.artifacts.map((artifact) => ({
				...artifact,
				installed: artifact.installed && !removedIds.has(artifact.id)
			}));
			details = { ...details, artifacts: remaining };
			const stillInstalled = remaining.some((artifact) => artifact.installed);
			if (!stillInstalled) rowInstalls.delete(familyId);
			if (page) {
				page = {
					...page,
					families: page.families.map((family) =>
						family.id === familyId ? { ...family, installed: stillInstalled } : family
					)
				};
			}
			confirmingRemoval = false;
			// A removal that kept files is not a failure, but it is not a clean success either:
			// say what stayed behind rather than letting the count quietly disagree.
			const kept = removalRefusalNote(result.refused);
			onToast(
				result.removedArtifactIds.length
					? `${result.familyName} was removed from your Windows account.${kept ? ` ${kept}` : ''}`
					: kept || `${result.familyName} was already gone.`,
				result.refused.length ? 'error' : 'success'
			);
			// Like an install, the rescan runs behind the result rather than in front of it.
			void onInstalled();
		} catch (error) {
			onToast(commandErrorMessage(error, 'FontNest could not remove that font.'), 'error');
		} finally {
			removing = false;
		}
	}

	function sampleDetails(family: GoogleFontFamilySummary): GoogleFontFamilyDetails {
		return {
			id: family.id,
			family: family.family,
			category: family.category,
			subsets: family.subsets,
			license: family.license,
			lastModified: family.lastModified,
			version: 'Browser fixture',
			previewArtifactId: family.previewArtifactId,
			artifacts: [
				{
					id: `${family.id}:regular`,
					fileName: `${family.family.replaceAll(' ', '')}${family.variable ? '[wght]' : '-Regular'}.ttf`,
					style: family.variable ? 'Variable' : 'Regular',
					format: 'TrueType',
					sizeBytes: 480_000,
					installed: family.installed
				},
				{
					id: `${family.id}:italic`,
					fileName: `${family.family.replaceAll(' ', '')}-Italic${family.variable ? '[wght]' : ''}.ttf`,
					style: family.variable ? 'Variable Italic' : 'Italic',
					format: 'TrueType',
					sizeBytes: 510_000,
					installed: family.installed
				}
			]
		};
	}

	function optionLabel(options: DiscoverFilterOption[], value: string) {
		return options.find((option) => option.value === value)?.label ?? value;
	}

	function copyValue(label: string, value: string) {
		void writeClipboardText(value).then((copied) => {
			if (copied) onToast(`${label} copied.`, 'success');
			else onToast('FontNest could not reach the clipboard.', 'error');
		});
	}

	function familyMenu(family: GoogleFontFamilySummary) {
		return discoverFamilyContextMenu({
			familyName: family.family,
			category: categoryLabel(family.category),
			license: family.license,
			installed: family.installed,
			expanded: selectedFamilyId === family.id,
			onToggleExpanded: () => void selectFamily(family.id),
			onUseAsPreviewText: () => {
				onPreviewText(family.family);
				specimenMode = 'custom';
			},
			onCopy: copyValue
		});
	}

	function categoryLabel(value: string) {
		return optionLabel(CATEGORY_OPTIONS, value);
	}

	function commandErrorMessage(error: unknown, fallback: string): string {
		if (typeof error === 'object' && error && 'message' in error) return String(error.message);
		return fallback;
	}

	function formatBytes(bytes: number): string {
		if (bytes < 1024 * 1024) return `${Math.max(1, Math.round(bytes / 1024))} KB`;
		return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
	}
</script>

<section class="discover-view" aria-labelledby="discover-title">
	<!-- Laid out like the library's: title, counts and every control in the panel on the right.
	     The search box is the title bar's. -->
	<CataloguePanel
		id="discover"
		title="Discover"
		titleId="discover-title"
		summary={page
			? `${page.total.toLocaleString()} ${page.total === 1 ? 'family' : 'families'} from Google Fonts`
			: 'Reading the Google Fonts catalogue…'}
		{status}
		{filterGroups}
		onFilterChange={(key, value) => updateFilter(key as FilterKey, value)}
		onClearFilters={clearFilters}
		sortValue={sort}
		sortDefault={DEFAULT_SORT}
		sortOptions={SORT_OPTIONS}
		onSortChange={(value) => updateFilter('sort', value)}
		{specimenMode}
		onSpecimenMode={(mode) => (specimenMode = mode)}
		{previewText}
		{onPreviewText}
		size={specimenSize}
		sizeMin={64}
		sizeMax={156}
		onSize={(value) => (specimenSize = value)}
		weight={specimenWeight}
		onWeight={(value) => {
			specimenWeight = value;
			showWeightNotes();
		}}
		dirty={hasResettableState}
		onReset={resetAll}
		collapsed={controlsCollapsed}
		onToggleCollapsed={onToggleControls}
	/>

	<div bind:this={discoverScroll} class="discover-scroll">
		{#if !nativeMode}
			<div class="desktop-notice" role="note">
				<Icon name="alert" size={15} />
				<span
					>Run <code>pnpm desktop</code> to download real previews or install fonts.</span
				>
			</div>
		{/if}

		{#if recoveryNotice}
			<div class="desktop-notice" role="note">
				<Icon name="alert" size={15} />
				<span>{recoveryNotice}</span>
			</div>
		{/if}

		<div class="specimen-feed" style={`--specimen-size: ${specimenSize}px`}>
			{#if loadingCatalogue && !families.length}
				<div class="specimen-list" aria-label="Loading font families">
					{#each SKELETON_ROWS as row (row)}
						<div class="specimen-entry loading-entry" aria-hidden="true">
							<div class="loading-meta"><span></span><span></span><span></span></div>
							<div class="specimen-skeleton">
								<span></span><span></span><span></span>
							</div>
						</div>
					{/each}
				</div>
			{:else if catalogueError}
				<div class="catalogue-state" role="alert">
					<div class="state-icon error"><Icon name="alert" size={20} /></div>
					<h2>Online catalogue unavailable</h2>
					<p>{catalogueError}</p>
					<button type="button" onclick={() => void loadCatalogue(true)}>Try again</button
					>
				</div>
			{:else if !families.length}
				<div class="catalogue-state">
					<div class="state-icon"><Icon name="search" size={20} /></div>
					<h2>No families match</h2>
					<p>Try a broader search or remove one of the active filters.</p>
					<button type="button" onclick={resetAll}>Reset discover</button>
				</div>
			{:else}
				<div class="specimen-list" aria-label="Google Fonts families">
					{#each families as family (family.id)}
						{@const rowState = rowInstalls.get(family.id)}
						<article
							use:contextMenu={() => familyMenu(family)}
							class:selected={selectedFamilyId === family.id}
							class:has-row-action={rowActions}
							class="specimen-entry"
						>
							<button
								type="button"
								class="specimen-toggle"
								aria-expanded={selectedFamilyId === family.id}
								aria-controls={`family-details-${family.id}`}
								onclick={() => void selectFamily(family.id)}
							>
								<span class="family-line">
									<strong>{family.family}</strong>
									<span>{categoryLabel(family.category)}</span>
									<span
										>{family.artifactCount}
										{family.artifactCount === 1 ? 'style' : 'styles'}</span
									>
									<span>{family.variable ? 'Variable' : 'Static'}</span>
									<span>{family.license}</span>
									<span
										class:managed={family.installed}
										class="availability-label"
									>
										<span></span>{family.installed ? 'Managed' : 'Available'}
									</span>
									<!-- The row says it opens through aria-expanded; the chevron is the visible cue. -->
									<span class="open-label" aria-hidden="true">
										<Icon name="chevron" size={14} />
									</span>
								</span>

								<span
									use:observePreview={family}
									class:ready={previewStatus(family.id) === 'loaded'}
									class:error={previewStatus(family.id) === 'error'}
									class="specimen-canvas"
								>
									{#if previewStatus(family.id) === 'loaded'}
										<span
											class="specimen-text"
											style:font-family={previewFamilies[family.id]}
											style:font-weight={renderWeight(family.id)}
											>{specimenText(family)}</span
										>
										{#if substituteWeightNote(family.id)}
											<small
												class="weight-note"
												class:visible={weightNotesVisible}
												>{substituteWeightNote(family.id)}</small
											>
										{/if}
									{:else if previewStatus(family.id) === 'error'}
										<span class="specimen-text fallback"
											>{specimenText(family)}</span
										>
										<small>Preview unavailable · system fallback</small>
									{:else}
										<span class="specimen-skeleton" aria-hidden="true">
											<span></span><span></span><span></span>
										</span>
										<small
											>{previewStatus(family.id) === 'loading'
												? 'Loading preview'
												: 'Waiting for viewport'}</small
										>
									{/if}
								</span>
							</button>

							<!-- Beside the row button rather than inside it, since a button cannot hold
							     another. One element through every state, so keyboard focus stays on it
							     while the family installs. A family managed before this visit has
							     nothing here; its row already says Managed. -->
							{#if rowActions && (rowState || !family.installed)}
								{@const asks = !rowState && asksBeforeInstalling(family)}
								<div class="row-action">
									<button
										type="button"
										class="row-install"
										data-state={rowState ?? 'idle'}
										aria-disabled={rowState ? 'true' : undefined}
										aria-label={rowState === 'installed'
											? `${family.family} installed`
											: rowState === 'installing'
												? `Installing ${family.family}`
												: asks
													? `Install ${family.family}…`
													: `Install ${family.family}`}
										title={rowState
											? undefined
											: asks
												? `Review ${family.family}’s files before installing`
												: `Install every style of ${family.family} for your Windows account`}
										onclick={() => void installFromRow(family)}
									>
										{#if rowState === 'installing'}
											<span class="row-spinner" aria-hidden="true"></span>
										{:else}
											<Icon
												name={rowState === 'installed'
													? 'check'
													: 'download'}
												size={14}
											/>
										{/if}
										<span
											>{rowState === 'installed'
												? 'Installed'
												: rowState === 'installing'
													? 'Installing'
													: asks
														? 'Install…'
														: 'Install'}</span
										>
									</button>
								</div>
							{/if}

							{#if selectedFamilyId === family.id}
								<section
									id={`family-details-${family.id}`}
									class="family-details"
									aria-live="polite"
								>
									{#if loadingDetails}
										<div class="detail-message">Reading family files…</div>
									{:else if detailsError}
										<div class="detail-message error">
											<Icon name="alert" size={15} />
											{detailsError}
										</div>
									{:else if details}
										<div class="detail-heading">
											<div>
												<strong
													>{details.artifacts.length} desktop font files</strong
												>
												<p>{details.subsets.slice(0, 8).join(' · ')}</p>
											</div>
											<div class="detail-facts">
												<span>{details.version}</span>
												<span>Updated {details.lastModified}</span>
												{#if localFamilyPresent && !family.installed}<span
														>Found locally</span
													>{/if}
											</div>
										</div>

										<div class="artifact-list">
											{#each details.artifacts as artifact (artifact.id)}
												<label class:installed={artifact.installed}>
													<input
														type="checkbox"
														checked={artifact.installed ||
															selectedArtifactIds.includes(
																artifact.id
															)}
														disabled={artifact.installed || !canInstall}
														onchange={() => toggleArtifact(artifact.id)}
													/>
													<span>
														<strong>{artifact.style}</strong>
														<small>{artifact.fileName}</small>
													</span>
													<small
														>{artifact.installed
															? 'Installed'
															: formatBytes(
																	artifact.sizeBytes
																)}</small
													>
												</label>
											{/each}
										</div>

										<footer class="install-footer">
											<div>
												<strong
													>{selectedArtifactIds.length} selected · {formatBytes(
														selectedBytes
													)}</strong
												>
												{#if installBlockedNotice}
													<small class="install-blocked"
														>{installBlockedNotice}</small
													>
												{:else}
													<small
														>Per-user install · no administrator access</small
													>
												{/if}
											</div>
											<div class="install-actions">
												{#if installedArtifacts.length}
													<button
														type="button"
														class="remove-action"
														disabled={!canInstall ||
															installing ||
															removing}
														onclick={() => (confirmingRemoval = true)}
													>
														{removing ? 'Removing…' : 'Remove'}
													</button>
												{/if}
												<button
													type="button"
													class="install-action"
													disabled={!canInstall ||
														!selectedArtifactIds.length ||
														installing ||
														removing ||
														rowInstalls.get(details.id) ===
															'installing'}
													onclick={() => (confirmingInstall = true)}
												>
													{details.artifacts.every(
														(artifact) => artifact.installed
													)
														? 'Managed'
														: `Review ${selectedArtifactIds.length} ${selectedArtifactIds.length === 1 ? 'file' : 'files'}`}
												</button>
											</div>
										</footer>
									{/if}
								</section>
							{/if}
						</article>
					{/each}
				</div>

				{#if page && page.families.length < page.total}
					<div
						class="load-more-sentinel"
						bind:this={loadMoreSentinel}
						aria-hidden="true"
					></div>
					<div class="load-more-row">
						<button
							type="button"
							disabled={loadingCatalogue}
							onclick={() => void loadCatalogue(false)}
						>
							{loadingCatalogue ? 'Loading more families…' : 'Load more families'}
						</button>
						<span
							>{page.families.length.toLocaleString()} of {page.total.toLocaleString()}</span
						>
					</div>
				{/if}
			{/if}
		</div>
	</div>
</section>

{#if details}
	<dialog
		bind:this={installDialog}
		class="install-dialog"
		aria-labelledby="install-dialog-title"
		onclose={() => (confirmingInstall = false)}
		oncancel={(event) => {
			if (installing) event.preventDefault();
			else confirmingInstall = false;
		}}
		onclick={(event) => {
			if (event.target === installDialog && !installing) confirmingInstall = false;
		}}
	>
		<div class="dialog-icon"><Icon name="font" size={20} /></div>
		<h2 id="install-dialog-title">Install {details.family}?</h2>
		<p>
			FontNest will download and verify {selectedArtifactIds.length}
			{selectedArtifactIds.length === 1 ? 'file' : 'files'}, then register them for your
			Windows account.
		</p>
		{#if localFamilyPresent && !selectedFamily?.installed}
			<!-- The reason Quick install stopped to ask, so it is said here, not only in the row. -->
			<p class="dialog-note">
				<Icon name="alert" size={15} />
				<span
					>A family named {details.family} is already on this computer from another source.
					Installing adds FontNest’s copy beside it, and apps may pick either one.</span
				>
			</p>
		{/if}
		<dl>
			<div>
				<dt>Source</dt>
				<dd>Google Fonts</dd>
			</div>
			<div>
				<dt>Licence</dt>
				<dd>{details.license}</dd>
			</div>
			<div>
				<dt>Scope</dt>
				<dd>Current user</dd>
			</div>
			<div>
				<dt>Download</dt>
				<dd>{formatBytes(selectedBytes)}</dd>
			</div>
		</dl>
		<div class="dialog-actions">
			<button type="button" disabled={installing} onclick={() => (confirmingInstall = false)}
				>Cancel</button
			>
			<button
				type="button"
				class="confirm-action"
				disabled={installing || !canInstall}
				onclick={confirmInstall}
			>
				{installing ? 'Installing securely…' : 'Install font files'}
			</button>
		</div>
	</dialog>

	<dialog
		bind:this={removalDialog}
		class="install-dialog"
		aria-labelledby="removal-dialog-title"
		onclose={() => (confirmingRemoval = false)}
		oncancel={(event) => {
			if (removing) event.preventDefault();
			else confirmingRemoval = false;
		}}
		onclick={(event) => {
			if (event.target === removalDialog && !removing) confirmingRemoval = false;
		}}
	>
		<div class="dialog-icon"><Icon name="font" size={20} /></div>
		<h2 id="removal-dialog-title">Remove {details.family}?</h2>
		<p>
			FontNest will unregister {installedArtifacts.length}
			{installedArtifacts.length === 1 ? 'file' : 'files'} and move them out of your font folder.
			Any file it cannot prove it installed is left where it is.
		</p>
		<dl>
			<div>
				<dt>Scope</dt>
				<dd>Current user</dd>
			</div>
			<div>
				<dt>Files</dt>
				<dd>{installedArtifacts.length}</dd>
			</div>
			<div>
				<dt>Kept</dt>
				<dd>Set aside, not deleted</dd>
			</div>
		</dl>
		<div class="dialog-actions">
			<button type="button" disabled={removing} onclick={() => (confirmingRemoval = false)}
				>Cancel</button
			>
			<button
				type="button"
				class="confirm-action"
				disabled={removing || !canInstall}
				onclick={confirmRemoval}
			>
				{removing ? 'Removing…' : 'Remove font files'}
			</button>
		</div>
	</dialog>
{/if}

<style>
	.discover-view {
		display: flex;
		width: 100%;
		min-width: 0;
		height: 100%;
		min-height: 0;
		overflow: hidden;
		background: var(--color-surface);
	}

	/* The list scrolls on its own, so the panel beside it holds still at any depth. */
	.discover-scroll {
		display: flex;
		min-width: 0;
		height: 100%;
		flex: 1 1 auto;
		flex-direction: column;
		overflow-x: hidden;
		overflow-y: auto;
	}

	h2,
	p {
		margin-top: 0;
	}

	.desktop-notice {
		display: flex;
		flex: none;
		align-items: center;
		gap: 9px;
		padding: 8px 24px;
		border-bottom: 1px solid color-mix(in srgb, var(--color-warning) 38%, var(--color-border));
		color: var(--color-warning);
		background: color-mix(in srgb, var(--color-warning) 7%, transparent);
		font-size: var(--text-label);
	}

	.desktop-notice code {
		font-size: inherit;
	}

	.specimen-feed {
		container-type: inline-size;
		width: 100%;
		min-width: 0;
		min-height: 0;
		flex: none;
		overflow: visible;
		background: var(--color-surface);
	}

	.specimen-entry {
		/* The row's side margin, which the Install slot keeps to at every width. */
		--row-edge: 24px;
		/* Wide enough for "Installing", so the button never changes size between states. */
		--row-action-width: 112px;
		position: relative;
		content-visibility: auto;
		contain-intrinsic-size: auto 170px;
		border-bottom: 1px solid var(--color-border);
		background: var(--color-surface);
		transition: background var(--motion-fast);
	}

	.specimen-entry.selected {
		content-visibility: visible;
		background: color-mix(in srgb, var(--color-selected) 38%, var(--color-surface));
	}

	.specimen-toggle {
		display: block;
		width: 100%;
		padding: 0;
		border: 0;
		color: var(--color-text);
		background: transparent;
		text-align: left;
		cursor: pointer;
	}

	.specimen-toggle:hover {
		background: color-mix(in srgb, var(--color-hover) 46%, transparent);
	}

	.family-line {
		display: flex;
		min-height: 40px;
		align-items: center;
		gap: clamp(10px, 1.4vw, 22px);
		padding: 0 24px;
		overflow: hidden;
		color: var(--color-subtle);
		font-family: Geist, 'Segoe UI Variable', 'Segoe UI', system-ui, sans-serif;
		font-size: var(--text-micro);
	}

	.family-line > span {
		flex: none;
		white-space: nowrap;
	}

	.family-line > strong {
		min-width: 0;
		flex: 0 1 auto;
		overflow: hidden;
		color: var(--color-text);
		font-size: var(--text-label);
		font-weight: 650;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.availability-label,
	.open-label {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		white-space: nowrap;
	}

	.availability-label > span {
		width: 6px;
		height: 6px;
		border: 1px solid var(--color-subtle);
		border-radius: 50%;
	}

	.availability-label.managed {
		color: var(--color-success);
	}

	.availability-label.managed > span {
		border-color: var(--color-success);
		background: var(--color-success);
	}

	.open-label {
		margin-left: auto;
		color: var(--color-muted);
		font-weight: 650;
	}

	.open-label :global(svg) {
		transition: transform var(--motion-fast);
	}

	.selected .open-label :global(svg) {
		transform: rotate(90deg);
	}

	/* Room for the Install slot at the end of the name line, so the metadata never runs under it
	   and the chevrons stay in one column down the list. */
	.has-row-action .family-line {
		padding-right: calc(var(--row-edge) + var(--row-action-width) + var(--space-md));
	}

	.row-action {
		position: absolute;
		top: 0;
		right: var(--row-edge);
		display: flex;
		width: var(--row-action-width);
		height: 40px;
		align-items: center;
		/* The slot sits over the row button; only the Install button inside it takes the pointer. */
		pointer-events: none;
	}

	.row-install {
		display: inline-flex;
		width: 100%;
		min-height: 32px;
		align-items: center;
		justify-content: center;
		gap: 6px;
		padding: 0 10px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-sm);
		color: var(--color-text);
		background: var(--color-control);
		font-size: var(--text-label);
		font-weight: 650;
		white-space: nowrap;
		cursor: pointer;
		pointer-events: auto;
		transition:
			background var(--motion-fast),
			border-color var(--motion-fast),
			color var(--motion-fast);
	}

	.row-install[data-state='idle']:hover {
		border-color: color-mix(in srgb, var(--color-text) 24%, var(--color-border));
		background: var(--color-hover);
	}

	.row-install[data-state='idle']:active {
		transform: translateY(1px);
	}

	.row-install[data-state='installing'] {
		color: var(--color-muted);
		cursor: progress;
	}

	/* A receipt, not a control: it says what happened where the person was looking. */
	.row-install[data-state='installed'] {
		border-color: transparent;
		color: var(--color-success);
		background: transparent;
		cursor: default;
	}

	/* The row keeps its hover while the pointer is on its own Install button. */
	.specimen-entry:has(.row-install:hover) .specimen-toggle {
		background: color-mix(in srgb, var(--color-hover) 46%, transparent);
	}

	.row-spinner {
		width: 12px;
		height: 12px;
		flex: none;
		border: 1.5px solid currentColor;
		border-right-color: transparent;
		border-radius: 50%;
		animation: row-spin 0.8s linear infinite;
	}

	@keyframes row-spin {
		to {
			transform: rotate(1turn);
		}
	}

	@media (prefers-reduced-motion: reduce) {
		/* Still marked as working; the label carries the rest. */
		.row-spinner {
			animation: none;
			border-right-color: currentColor;
			opacity: 0.55;
		}
	}

	.specimen-canvas {
		position: relative;
		display: flex;
		min-height: calc(var(--specimen-size) * 1.2 + 12px);
		align-items: center;
		padding: 0 24px 12px;
		overflow: hidden;
	}

	.specimen-canvas > small {
		position: absolute;
		right: 24px;
		bottom: 12px;
		color: var(--color-subtle);
		font-family: Geist, 'Segoe UI Variable', 'Segoe UI', system-ui, sans-serif;
		font-size: var(--text-micro);
	}

	/* The loading and fallback captions above stay put; only the weight note comes and goes. */
	.specimen-canvas > small.weight-note {
		opacity: 0;
		transition: opacity 420ms cubic-bezier(0.16, 1, 0.3, 1);
		pointer-events: none;
	}

	.specimen-canvas > small.weight-note.visible {
		opacity: 1;
	}

	@media (prefers-reduced-motion: reduce) {
		.specimen-canvas > small.weight-note {
			transition: none;
		}
	}

	.specimen-text {
		display: block;
		max-width: 100%;
		font-size: var(--specimen-size);
		font-kerning: normal;
		font-optical-sizing: auto;
		line-height: 1.14;
		letter-spacing: -0.035em;
		white-space: nowrap;
	}

	.specimen-text.fallback {
		font-family: Geist, 'Segoe UI Variable', 'Segoe UI', system-ui, sans-serif;
		color: var(--color-muted);
	}

	.specimen-skeleton {
		display: flex;
		width: min(900px, 82%);
		align-items: center;
		gap: 10px;
	}

	.specimen-skeleton span {
		height: clamp(58px, 7vw, 92px);
		border-radius: var(--radius-sm);
		background: var(--color-skeleton);
		animation: skeleton-pulse 1.25s ease-in-out infinite alternate;
	}

	.specimen-skeleton span:nth-child(1) {
		width: 42%;
	}

	.specimen-skeleton span:nth-child(2) {
		width: 27%;
	}

	.specimen-skeleton span:nth-child(3) {
		width: 18%;
	}

	.loading-entry {
		padding-bottom: 8px;
	}

	.loading-meta {
		display: flex;
		height: 45px;
		align-items: center;
		gap: 16px;
		padding: 0 24px;
	}

	.loading-meta span {
		width: 110px;
		height: 9px;
		border-radius: var(--radius-xs);
		background: var(--color-skeleton);
	}

	.loading-entry > .specimen-skeleton {
		min-height: 170px;
		margin-left: 64px;
	}

	.family-details {
		padding: 18px 24px 20px;
		border-top: 1px solid var(--color-border);
		background: color-mix(in srgb, var(--color-panel) 62%, transparent);
	}

	.detail-heading {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-xl);
	}

	.detail-heading strong {
		font-size: var(--text-label);
	}

	.detail-heading p {
		margin: 4px 0 0;
		color: var(--color-muted);
		font-size: var(--text-micro);
	}

	.detail-facts {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		gap: 6px 14px;
		color: var(--color-subtle);
		font-size: var(--text-micro);
	}

	.detail-message {
		display: flex;
		min-height: 92px;
		align-items: center;
		justify-content: center;
		gap: var(--space-sm);
		color: var(--color-muted);
		font-size: var(--text-label);
	}

	.detail-message.error {
		color: var(--color-danger);
	}

	.artifact-list {
		display: grid;
		max-height: 230px;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		margin-top: 14px;
		overflow-y: auto;
		border-top: 1px solid var(--color-border);
	}

	.artifact-list label {
		display: grid;
		min-height: 52px;
		grid-template-columns: auto minmax(0, 1fr) auto;
		align-items: center;
		gap: 10px;
		padding-right: 14px;
		border-bottom: 1px solid var(--color-border);
		font-size: var(--text-label);
		cursor: pointer;
	}

	.artifact-list label:nth-child(odd) {
		padding-right: 18px;
		border-right: 1px solid var(--color-border);
	}

	.artifact-list label:nth-child(even) {
		padding-left: 18px;
	}

	.artifact-list label.installed {
		color: var(--color-muted);
		cursor: default;
	}

	.artifact-list input {
		width: 16px;
		height: 16px;
		accent-color: var(--color-accent);
	}

	.artifact-list label > span {
		display: grid;
		min-width: 0;
		gap: 2px;
	}

	.artifact-list small {
		overflow: hidden;
		color: var(--color-subtle);
		font-size: var(--text-micro);
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.install-footer {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-xl);
		padding-top: 16px;
	}

	.install-footer > div {
		display: grid;
		gap: 3px;
		font-size: var(--text-label);
	}

	.install-footer small {
		color: var(--color-subtle);
		font-size: var(--text-micro);
	}

	.install-footer small.install-blocked {
		color: var(--color-warning);
	}

	.install-action,
	.remove-action,
	.load-more-row button,
	.catalogue-state button,
	.dialog-actions button {
		display: inline-flex;
		min-height: 36px;
		align-items: center;
		justify-content: center;
		padding: 0 12px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-text);
		background: var(--color-control);
		font-size: var(--text-label);
		font-weight: 650;
		cursor: pointer;
	}

	.install-action {
		border-color: var(--color-accent);
		color: var(--color-accent-ink);
		background: var(--color-accent);
	}

	.install-actions {
		display: flex;
		align-items: center;
		gap: var(--space-xs);
	}

	.install-action:disabled,
	.remove-action:disabled,
	.load-more-row button:disabled {
		opacity: 0.5;
	}

	.load-more-sentinel {
		height: 1px;
		pointer-events: none;
	}

	.load-more-row {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: var(--space-md);
		padding: 18px 24px 26px;
		color: var(--color-subtle);
		font-size: var(--text-micro);
	}

	.catalogue-state {
		display: grid;
		min-height: 360px;
		place-items: center;
		align-content: center;
		gap: var(--space-sm);
		padding: 32px;
		text-align: center;
	}

	.state-icon {
		display: grid;
		width: 40px;
		height: 40px;
		place-items: center;
		margin-bottom: 4px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-muted);
		background: var(--color-panel);
	}

	.state-icon.error {
		color: var(--color-danger);
	}

	.catalogue-state h2 {
		margin-bottom: 0;
		font-size: var(--text-heading-sm);
	}

	.catalogue-state p {
		max-width: 48ch;
		margin-bottom: var(--space-sm);
		color: var(--color-muted);
		font-size: var(--text-body-sm);
	}

	.install-dialog {
		position: fixed;
		top: 50%;
		left: 50%;
		z-index: var(--z-modal);
		width: min(460px, calc(100vw - 32px));
		max-height: calc(100dvh - 32px);
		margin: 0;
		padding: 24px;
		overflow-y: auto;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-lg);
		color: var(--color-text);
		background: var(--color-raised);
		box-shadow: var(--shadow-floating);
		transform: translate(-50%, -50%);
		overscroll-behavior: contain;
	}

	.install-dialog::backdrop {
		background: color-mix(in srgb, var(--color-bg) 72%, transparent);
		backdrop-filter: blur(5px);
	}

	.dialog-icon {
		display: grid;
		width: 40px;
		height: 40px;
		place-items: center;
		margin-bottom: 16px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		background: var(--color-panel);
	}

	.install-dialog h2 {
		margin-bottom: 7px;
		font-size: var(--text-heading-sm);
	}

	.install-dialog > p {
		color: var(--color-muted);
		font-size: var(--text-body-sm);
		line-height: 1.5;
	}

	.install-dialog > .dialog-note {
		display: flex;
		align-items: flex-start;
		gap: var(--space-sm);
		margin: 12px 0 0;
		color: var(--color-warning);
	}

	.dialog-note span {
		color: var(--color-text);
	}

	/* Optically centered on the first line of the note. */
	.dialog-note :global(svg) {
		flex: none;
		margin-top: 2px;
	}

	.install-dialog dl {
		display: grid;
		gap: var(--space-sm);
		margin: 18px 0 0;
		padding: 14px 0;
		border-top: 1px solid var(--color-border);
		border-bottom: 1px solid var(--color-border);
	}

	.install-dialog dl div {
		display: flex;
		justify-content: space-between;
		gap: var(--space-xl);
		font-size: var(--text-body-sm);
	}

	.install-dialog dt {
		color: var(--color-muted);
	}

	.install-dialog dd {
		margin: 0;
		font-weight: 650;
	}

	.dialog-actions {
		display: flex;
		justify-content: flex-end;
		gap: 9px;
		margin-top: 20px;
	}

	.dialog-actions .confirm-action {
		border-color: var(--color-accent);
		color: var(--color-accent-ink);
		background: var(--color-accent);
	}

	@keyframes skeleton-pulse {
		to {
			opacity: 0.52;
		}
	}

	@container (max-width: 980px) {
		.family-line > span:nth-of-type(4) {
			display: none;
		}

		.specimen-text {
			font-size: min(var(--specimen-size), 12cqi);
		}
	}

	@media (max-width: 900px) {
		.specimen-entry {
			--row-edge: 18px;
		}

		.family-line {
			padding-inline: 18px;
		}

		.family-line > span:nth-of-type(2),
		.family-line > span:nth-of-type(3),
		.family-line > span:nth-of-type(4) {
			display: none;
		}

		.specimen-canvas {
			padding-inline: 18px;
		}

		.artifact-list {
			grid-template-columns: 1fr;
		}

		.artifact-list label:nth-child(n) {
			padding-inline: 0;
			border-right: 0;
		}
	}

	@media (max-width: 620px) {
		.specimen-entry {
			--row-edge: 14px;
		}

		.family-line {
			padding-inline: 14px;
		}

		.family-line > span:not(.open-label) {
			display: none;
		}

		.specimen-canvas {
			padding-inline: 14px;
		}

		.specimen-text {
			font-size: min(var(--specimen-size), 15cqi);
		}

		.family-details {
			padding-inline: 14px;
		}

		.detail-heading,
		.install-footer {
			align-items: stretch;
			flex-direction: column;
		}

		.detail-facts {
			justify-content: flex-start;
		}

		.install-actions {
			width: 100%;
		}

		.install-action,
		.remove-action {
			flex: 1;
		}
	}
</style>
