<script lang="ts" module>
	import { nearestWeightName as weightName } from '$lib/fonts/weights';

	const INITIAL_GLYPH_BATCH = 128;
	const GLYPH_BATCH_SIZE = 256;
	const GLYPH_VIEW_MODES = [
		{ value: 'fill', label: 'Fill' },
		{ value: 'outline', label: 'Outline' },
		{ value: 'points', label: 'Points' }
	] as const;
	const GLYPH_SET_SCOPES = [
		{ value: 'basic', label: 'Basic' },
		{ value: 'full', label: 'Full' }
	] as const;

	const STANDARD_WEIGHTS = [100, 200, 300, 400, 500, 600, 700, 800, 900];

	// Friendly names for the variation axes a type tester exposes. Registered axes read in
	// plain language; anything custom falls back to its raw four-letter tag.
	const AXIS_LABELS: Record<string, string> = {
		wght: 'Weight',
		wdth: 'Width',
		opsz: 'Optical size',
		slnt: 'Slant',
		ital: 'Italic',
		GRAD: 'Grade'
	};

	function axisLabel(tag: string): string {
		return AXIS_LABELS[tag] ?? tag.toUpperCase();
	}

	function axisStep(axis: { minimum: number; maximum: number }): number {
		return axis.maximum - axis.minimum > 20 ? 1 : 0.1;
	}

	function clamp(value: number, min: number, max: number): number {
		return Math.min(max, Math.max(min, value));
	}

	type Alignment = 'left' | 'center';
	type LetterCase = 'as-typed' | 'upper' | 'lower';
	type GlyphViewMode = 'fill' | 'outline' | 'points';
</script>

<script lang="ts">
	import { nearestWeight } from '$lib/fonts/weights';
	import type { Snippet } from 'svelte';
	import { quintOut } from 'svelte/easing';
	import { SvelteSet } from 'svelte/reactivity';
	import { slide } from 'svelte/transition';

	import type { FontFaceInspection } from '$lib/bindings/FontFaceInspection';
	import type { FontGlyphOutline } from '$lib/bindings/FontGlyphOutline';
	import type { FontGlyphVariationValue } from '$lib/bindings/FontGlyphVariationValue';
	import {
		filterGlyphSetCodepoints,
		formatCodepoint,
		glyphCellText,
		groupUnicodeCodepoints,
		usesCodepointPlaceholder,
		type GlyphSetScope
	} from '$lib/glyph-categories';
	import { contextMenu } from '$lib/context-menu/action';
	import { familyOrigin, fontOrigin, isSystemOnly } from '$lib/fonts/font-origin';
	import { faceContextMenu, glyphContextMenu } from '$lib/context-menu/entries';
	import { activateLocalFontPreview, releaseLocalFontPreview } from '$lib/fonts/local-fonts';
	import {
		PARSER_PREVIEW_CHARS,
		applyParserJsonEvent,
		parserExportProgress,
		parserExportText,
		parserExportTruncationNote,
		type ParserExport
	} from '$lib/fonts/parser-export';
	import { FaceFonts } from '$lib/inspector/face-fonts.svelte';
	import {
		catalogueCategoryLabel,
		nearestFace,
		type InspectedFace,
		type InspectedFamily
	} from '$lib/inspector/family';
	import { installedFaceInspector, type FaceInspector } from '$lib/inspector/inspectors';
	import { cancelFontFaceParserExport } from '$lib/tauri/commands';

	import type { SpecimenTemplate } from '$lib/bindings/SpecimenTemplate';

	import SpecimenTemplates from './customize/SpecimenTemplates.svelte';
	import Icon from './Icon.svelte';

	let {
		family,
		inspector = installedFaceInspector,
		backLabel = 'Library',
		previewText,
		previewSize,
		previewWeight,
		pinned,
		native,
		onBack,
		onTogglePinned,
		onPreviewText,
		onPreviewSize,
		onPreviewWeight,
		onCopy,
		onRevealFile,
		onCopyFilePath,
		onRetry,
		headerActions,
		notice = '',
		specimenTemplates = []
	}: {
		/** An installed family as the scan reports it, or a Discover family in the same shape. */
		family: InspectedFamily | null;
		/** Who answers for a face: the scanned catalogue, or the verified copy of a Discover file. */
		inspector?: FaceInspector;
		/** Where Back goes, named for the list the family was opened from. */
		backLabel?: string;
		previewText: string;
		previewSize: number;
		previewWeight: number;
		pinned: boolean;
		native: boolean;
		onBack: () => void;
		onTogglePinned: () => void;
		onPreviewText: (value: string) => void;
		onPreviewSize: (value: number) => void;
		onPreviewWeight: (value: number) => void;
		onCopy: (label: string, value: string) => void;
		/** Installed families only: a Discover file is not on this computer to show or point at. */
		onRevealFile?: (faceId: string) => void;
		onCopyFilePath?: (faceId: string) => void;
		/** Offered when a Discover file could not be fetched, to ask for the family's files again. */
		onRetry?: () => void;
		/** Actions that belong to where the family came from, such as Install for a Discover one. */
		headerActions?: Snippet;
		/** Something the person should know about this family before acting on it. */
		notice?: string;
		/** Templates from the customization folder and the shipped ones. */
		specimenTemplates?: SpecimenTemplate[];
	} = $props();

	// Local presentation controls — text/size/weight persist via the parent,
	// these shape only how the tester renders and don't need to leave the page.
	let alignment = $state<Alignment>('left');
	let letterCase = $state<LetterCase>('as-typed');
	let stylesSize = $state(46);
	// Glyph weight trails the tester weight until the user picks one explicitly.
	let glyphWeightOverride = $state<number | null>(null);
	let selectedFaceOverrideId = $state<string | null>(null);
	let selectedGlyph = $state('A');
	let lockedGlyph = $state<string | null>(null);
	let glyphSetScope = $state<GlyphSetScope>('full');
	let glyphViewMode = $state<GlyphViewMode>('fill');
	let glyphOutline = $state<FontGlyphOutline | null>(null);
	let glyphOutlineLoading = $state(false);
	let glyphOutlineError = $state('');
	const expandedGlyphCategories = new SvelteSet<string>();
	let glyphCategoryLimits = $state<Record<string, number>>({});
	let glyphCoverageFaceId = $state<string | null>(null);
	let prefersReducedMotion = $state(false);
	let faceInspection = $state<FontFaceInspection | null>(null);
	let inspectionLoading = $state(false);
	let inspectionError = $state('');
	let parserExport = $state<ParserExport | null>(null);
	let parserLoading = $state(false);
	let parserError = $state('');
	let parserCopyLabel = $state('Copy JSON');
	// The export ID that is currently streaming, so it can be cancelled when the user
	// leaves the panel or moves to another face instead of parsing on regardless.
	let activeParserExportId: string | null = null;
	// How long the queued channel messages get to flush after the command returns.
	const PARSER_STREAM_FLUSH_MS = 2000;
	const parserJsonText = $derived(parserExportText(parserExport));
	const parserPreviewText = $derived(parserJsonText.slice(0, PARSER_PREVIEW_CHARS));
	const parserTruncationNote = $derived(parserExportTruncationNote(parserExport));
	const parserProgress = $derived(parserExportProgress(parserExport));
	// Deliberately a plain Map, not a SvelteMap: the outline effect reads this cache and then
	// writes the fetched outline back into it, so a reactive map would make the effect depend on
	// its own write and re-run for every glyph it caches. Nothing renders from the cache directly.
	// eslint-disable-next-line svelte/prefer-svelte-reactivity
	const glyphOutlineCache = new Map<string, FontGlyphOutline>();

	let specimenEl = $state<HTMLElement>();
	let sentinelEl = $state<HTMLElement>();
	let stylesSectionEl = $state<HTMLElement>();
	let glyphsSectionEl = $state<HTMLElement>();
	let stuck = $state(false);
	// Which section sits under the sticky bar, so its controls point at what you're reading.
	let inStyles = $state(false);
	let inGlyphs = $state(false);
	let activeSection = $derived(inStyles ? 'styles' : inGlyphs ? 'glyphs' : 'hero');
	// Size of the character grid, driven by the sticky bar while the glyphs are on screen.
	let glyphSize = $state(28);
	// Non-wght variation axes the user has nudged away from their default, keyed by tag.
	let axisOverrides = $state<Record<string, number>>({});
	// The selected face's own bytes, loaded under a synthetic family name. Asking the OS for
	// a family name instead lets it answer with a duplicate copy, a neighbouring cut, or a
	// fallback font for characters the face does not have, and a variable font arrives as its
	// named instances only, so axes snap instead of interpolating. Null until the face loads,
	// which is also the state the browser build stays in.
	let exactFaceFamily = $state<string | null>(null);
	// True once a face has been asked for and could not be loaded, so the character grid can
	// say the rendering is no longer authoritative rather than quietly falling back.
	let exactFaceUnavailable = $state(false);

	// A Discover family is not installed, so nothing answers to its name. Every surface that draws
	// it loads the file it needs, under the synthetic name Rust gave those verified bytes, and
	// only when that surface is about to show. The browser build has no files to load and draws
	// by name, as it does for an installed family.
	let catalogueFamilyId = $derived(family?.catalogue && native ? family.id : null);
	let faceFonts = $derived(
		catalogueFamilyId ? new FaceFonts((faceId) => inspector.previewFace(faceId)) : null
	);
	$effect(() => {
		const fonts = faceFonts;
		return () => fonts?.dispose();
	});

	// An empty name means the file is still on its way: the fallback stack alone, so a font named
	// "" is never asked for.
	function safeFontStack(name: string | null): string {
		const cleaned = (name ?? '').replace(/["\\;\n\r]/g, '');
		return cleaned ? `"${cleaned}", system-ui, sans-serif` : 'system-ui, sans-serif';
	}

	// Drawn from one loaded file, so the web view must not fake a weight or a slant on top of it.
	let noSynthesis = $derived(faceFonts ? ' font-synthesis: none;' : '');

	function glyphOutlineCacheKey(
		faceId: string,
		codepoint: number,
		variations: FontGlyphVariationValue[]
	): string {
		return `${faceId}:${codepoint}:${variations
			.map((variation) => `${variation.tag}=${variation.value.toFixed(3)}`)
			.join(',')}`;
	}

	let availableWeights = $derived(
		family?.weights.length ? [...family.weights].sort((a, b) => a - b) : [400]
	);
	let nameWeight = $derived(nearestWeight(availableWeights, 600));
	let glyphWeight = $derived(glyphWeightOverride ?? previewWeight);
	// A family is variable per the catalogue, but the live axis range only arrives with the
	// face inspection, so the weight slider and stepped rows wait for it rather than guess.
	let variationAxes = $derived(
		(faceInspection?.variationAxes ?? []).filter((axis) => !axis.hidden)
	);
	let wghtAxis = $derived(variationAxes.find((axis) => axis.tag === 'wght') ?? null);
	let otherAxes = $derived(variationAxes.filter((axis) => axis.tag !== 'wght'));
	let variableWeightActive = $derived(Boolean(family?.variable) && wghtAxis !== null);
	// For a static Discover family, the files that stand in for what an installed family name
	// would resolve to: the upright cut nearest the tester's weight, and the one nearest the
	// weight the title is set in. A variable family draws both through one file instead.
	let heroFace = $derived(
		faceFonts && family && !family.variable ? nearestFace(family.faces, previewWeight) : null
	);
	let titleFace = $derived.by(() => {
		if (!faceFonts || !family) return null;
		if (!family.variable) return nearestFace(family.faces, nameWeight);
		return (
			family.faces.find((face) => face.id === family.catalogue?.previewFaceId) ??
			nearestFace(family.faces, nameWeight)
		);
	});
	$effect(() => {
		const fonts = faceFonts;
		if (!fonts) return;
		if (heroFace) fonts.request(heroFace);
		if (titleFace) fonts.request(titleFace);
	});
	// The tester and the weight rows compare cuts across the whole family, so they keep the
	// installed family name and let the OS pick each cut. A variable family is the exception:
	// it renders through the loaded file, which is the only way its axes interpolate. A Discover
	// family has no installed name to keep, so it always renders through a loaded file.
	let renderFamily = $derived.by(() => {
		if (faceFonts) {
			if (family?.variable) return exactFaceFamily ?? '';
			return (heroFace && faceFonts.family(heroFace.id)) ?? '';
		}
		return (family?.variable ? exactFaceFamily : null) ?? family?.name ?? '';
	});
	let titleFamily = $derived(
		faceFonts ? ((titleFace && faceFonts.family(titleFace.id)) ?? '') : (family?.name ?? '')
	);
	// A surface whose file has not arrived is drawn in the fallback font and held back visually,
	// so a system font is never mistaken for the family being inspected.
	let heroPending = $derived(faceFonts !== null && !renderFamily);
	let titlePending = $derived(faceFonts !== null && !titleFamily);
	let heroUnavailable = $derived.by(() => {
		if (!faceFonts) return false;
		if (family?.variable) return exactFaceUnavailable;
		return heroFace !== null && faceFonts.failed(heroFace.id);
	});
	let heroWeight = $derived(
		wghtAxis
			? Math.round(clamp(previewWeight, wghtAxis.minimum, wghtAxis.maximum))
			: previewWeight
	);
	// One row per standard weight name inside the axis range, plus the exact endpoints, so a
	// variable file reads like a family of cuts instead of a single mystery row.
	let variableWeightRows = $derived.by(() => {
		if (!wghtAxis) return [] as { weight: number; isDefault: boolean }[];
		const { minimum, maximum } = wghtAxis;
		const defaultWeight = Math.round(wghtAxis.default);
		const candidates = [
			Math.round(minimum),
			...STANDARD_WEIGHTS.filter((weight) => weight >= minimum && weight <= maximum),
			Math.round(maximum)
		];
		return candidates
			.filter((weight, index) => candidates.indexOf(weight) === index)
			.sort((a, b) => a - b)
			.map((weight) => ({ weight, isDefault: weight === defaultWeight }));
	});
	let selectedFace = $derived.by(() => {
		if (!family) return null;
		return (
			family.faces.find((face) => face.id === selectedFaceOverrideId) ??
			family.faces.find((face) => face.weight === glyphWeight && face.style === 'normal') ??
			family.faces.find((face) => face.weight === glyphWeight) ??
			family.faces[0] ??
			null
		);
	});
	let selectedGlyphCodepoint = $derived(selectedGlyph.codePointAt(0) ?? 0);
	let selectedCodepoint = $derived(formatCodepoint(selectedGlyphCodepoint));
	let visibleGlyphCodepoints = $derived(
		filterGlyphSetCodepoints(faceInspection?.unicodeCodepoints ?? [], glyphSetScope)
	);
	let glyphCategories = $derived(groupUnicodeCodepoints(visibleGlyphCodepoints));
	let glyphVariationValues = $derived.by((): FontGlyphVariationValue[] => {
		return (faceInspection?.variationAxes ?? []).map((axis) => ({
			tag: axis.tag,
			value:
				axis.tag === 'wght'
					? Math.min(axis.maximum, Math.max(axis.minimum, glyphWeight))
					: (axisOverrides[axis.tag] ?? axis.default)
		}));
	});
	let displayText = $derived(previewText.trim() || family?.name || 'Type to preview');
	let caseTransform = $derived(
		letterCase === 'upper' ? 'uppercase' : letterCase === 'lower' ? 'lowercase' : 'none'
	);
	let metricGuides = $derived.by(() => {
		const metrics = faceInspection?.metrics;
		if (!metrics) return [];
		return [
			{
				label: 'Cap height',
				value: metrics.capitalHeight,
				source: metrics.capitalHeightSource
			},
			{ label: 'X-height', value: metrics.xHeight, source: metrics.xHeightSource },
			{ label: 'Baseline', value: metrics.baseline, source: 'font-metric' },
			{ label: 'Descender', value: metrics.descender, source: 'font-metric' }
		].filter(
			(guide): guide is { label: string; value: number; source: string } =>
				guide.value !== null
		);
	});
	let hasDerivedMetricGuides = $derived(
		metricGuides.some((guide) => guide.source === 'glyph-bounds')
	);
	let metricChart = $derived.by(() => {
		const metrics = faceInspection?.metrics;
		if (!metrics) return null;
		const top = Math.max(metrics.ascender, metrics.capitalHeight ?? 0, metrics.xHeight ?? 0, 0);
		const bottom = Math.min(metrics.descender, 0);
		const padding = Math.max(80, metrics.unitsPerEm * 0.14);
		return {
			width: metrics.unitsPerEm * 1.35,
			height: top - bottom + padding * 2,
			fontSize: metrics.unitsPerEm,
			labelSize: Math.max(34, metrics.unitsPerEm * 0.042),
			y: (value: number) => top + padding - value
		};
	});
	let glyphOutlineChart = $derived.by(() => {
		if (!metricChart || !glyphOutline) return null;
		const advanceWidth = glyphOutline.advanceWidth ?? glyphOutline.unitsPerEm;
		return {
			originX: (metricChart.width - advanceWidth) / 2,
			advanceWidth,
			pointRadius: Math.max(9, glyphOutline.unitsPerEm * 0.011),
			transform: `translate(${(metricChart.width - advanceWidth) / 2} ${metricChart.y(0)}) scale(1 -1)`
		};
	});

	// Builds a font-variation-settings value: wght from the tester, every other axis from the
	// user's override or its default. Empty for a static face so callers can skip the property.
	function variationSettings(weight: number): string {
		const parts: string[] = [];
		if (wghtAxis) {
			parts.push(`"wght" ${Math.round(clamp(weight, wghtAxis.minimum, wghtAxis.maximum))}`);
		}
		for (const axis of otherAxes) {
			parts.push(`"${axis.tag}" ${axisOverrides[axis.tag] ?? axis.default}`);
		}
		return parts.join(', ');
	}

	let heroVariationSettings = $derived(variationSettings(heroWeight));
	// The character preview follows the same weight, so it interpolates with the tester too.
	let glyphVariationCss = $derived(
		variableWeightActive ? `font-variation-settings: ${variationSettings(glyphWeight)}; ` : ''
	);

	// Surfaces that are about the selected face alone — the character grid, the glyph
	// drawing, the metric chart — render through the loaded face when it is there. With
	// `font-synthesis: none` on top, the web view cannot fake a bold or an italic the file
	// does not have, and nothing outside the face can be drawn in its place: a character the
	// face is missing shows as missing instead of arriving from a fallback font and reading
	// as coverage.
	let faceRenderFamily = $derived(exactFaceFamily ?? (faceFonts ? '' : (family?.name ?? '')));
	// A static face is loaded at its own weight, so asking for another one would only invite
	// a synthetic bold. A variable face advertises the full range and follows the slider.
	let faceRenderWeight = $derived(
		exactFaceFamily && !variableWeightActive
			? (selectedFace?.weight ?? glyphWeight)
			: glyphWeight
	);
	let faceRenderStyle = $derived(
		`font-family: ${safeFontStack(faceRenderFamily)}; font-weight: ${faceRenderWeight}; ${glyphVariationCss}font-style: ${
			selectedFace?.style ?? 'normal'
		};${exactFaceFamily ? ' font-synthesis: none;' : ''}`
	);
	// A native build that could not load the face is rendering through the installed family
	// name, where the system can substitute another font for a character this face lacks. A
	// Discover file that could not be fetched has no name to fall back to at all.
	let coverageRenderingApproximate = $derived(native && exactFaceUnavailable);

	let heroStyle = $derived(
		family
			? `font-family: ${safeFontStack(renderFamily)}; font-size: ${previewSize}px; font-weight: ${heroWeight}; ${
					heroVariationSettings
						? `font-variation-settings: ${heroVariationSettings}; `
						: ''
				}text-align: ${alignment}; text-transform: ${caseTransform};${noSynthesis}`
			: ''
	);

	// An installed family's rows ask for the family by name and let the OS pick each cut. A
	// Discover family's rows each draw their own file, once it has loaded.
	function faceStyle(face: InspectedFace): string {
		if (!family) return '';
		const drawnBy = faceFonts ? faceFonts.family(face.id) : family.name;
		return `font-family: ${safeFontStack(drawnBy)}; font-weight: ${face.weight}; font-style: ${
			face.style === 'italic' ? 'italic' : 'normal'
		}; font-size: ${stylesSize}px; text-align: ${alignment}; text-transform: ${caseTransform};${noSynthesis}`;
	}

	// A stepped weight row draws the variable face at one wght value while carrying whatever
	// the other axes are set to, so the range compares as a stack of real cuts.
	function faceVariationStyle(weight: number): string {
		if (!family) return '';
		const settings = variationSettings(weight);
		return `font-family: ${safeFontStack(renderFamily)}; font-weight: ${weight}; font-style: ${
			selectedFace?.style === 'italic' ? 'italic' : 'normal'
		}; ${settings ? `font-variation-settings: ${settings}; ` : ''}font-size: ${stylesSize}px; text-align: ${alignment}; text-transform: ${caseTransform};${noSynthesis}`;
	}

	// Fetches a style row's file when the row comes near the viewport, so opening a family with
	// eighteen cuts downloads the ones being read, not all eighteen.
	function loadFaceWhenNear(node: HTMLElement, face: InspectedFace) {
		const fonts = faceFonts;
		if (!fonts) return;
		if (typeof IntersectionObserver === 'undefined') {
			fonts.request(face);
			return;
		}
		const observer = new IntersectionObserver(
			(entries) => {
				if (!entries.some((entry) => entry.isIntersecting)) return;
				fonts.request(face);
				observer.disconnect();
			},
			{ rootMargin: '240px 0px' }
		);
		observer.observe(node);
		return { destroy: () => observer.disconnect() };
	}

	// The files a specimen template draws its blocks in: the cut nearest each block's weight and
	// posture. `null` for an installed family, which the templates draw by name.
	function specimenFace(weight: number, italic: boolean): InspectedFace | null {
		return faceFonts && family ? nearestFace(family.faces, weight, italic) : null;
	}

	function specimenFont(weight: number, italic: boolean): string | null {
		const face = specimenFace(weight, italic);
		return face && faceFonts ? faceFonts.family(face.id) : null;
	}

	function requestSpecimenFont(weight: number, italic: boolean) {
		const face = specimenFace(weight, italic);
		if (face) faceFonts?.request(face);
	}

	function setAxisValue(tag: string, value: number) {
		axisOverrides = { ...axisOverrides, [tag]: value };
	}

	function resetAxes() {
		axisOverrides = {};
		if (wghtAxis) onPreviewWeight(Math.round(wghtAxis.default));
	}

	// Load the selected face's own bytes into the web view under a synthetic family name.
	// Rust resolves the face from its opaque ID, lifts it out of any collection it shares a
	// file with, and revalidates the bytes; no path crosses back. Everything that is about
	// this one face then draws the face itself. Selecting a face runs this once; dragging the
	// weight does not, since the selected face does not change.
	$effect(() => {
		const face = selectedFace;
		// A Discover file says for itself whether it is variable; an installed family's cuts
		// are registered the way they always were, by the family.
		const isVariable = family?.catalogue ? face?.variable === true : Boolean(family?.variable);
		const answers = inspector;
		exactFaceFamily = null;
		exactFaceUnavailable = false;
		if (!face) return;
		if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) return;

		let cancelled = false;
		let heldFamily: string | null = null;
		void (async () => {
			try {
				const validated = await answers.previewFace(face.id);
				await activateLocalFontPreview(validated, {
					// A variable face has to advertise a range or the web view treats it as a
					// single 400 cut and fakes the rest; a static face advertises its own
					// weight so nothing is drawn on top of what the file already has.
					weight: isVariable ? '1 1000' : String(face.weight),
					style: face.style === 'italic' ? 'italic' : 'normal'
				});
				heldFamily = validated.previewFamily;
				// The face may have changed while the bytes loaded. Hand the hold straight
				// back rather than leaving it registered for the rest of the session.
				if (cancelled) {
					releaseLocalFontPreview(heldFamily);
					heldFamily = null;
					return;
				}
				exactFaceFamily = validated.previewFamily;
			} catch {
				// The specimen still renders through the installed family name, but it is no
				// longer authoritative, and the character grid says so.
				if (!cancelled) {
					exactFaceFamily = null;
					exactFaceUnavailable = true;
				}
			}
		})();

		return () => {
			cancelled = true;
			releaseLocalFontPreview(heldFamily);
			heldFamily = null;
		};
	});

	// Mirror the shared preview text into the editable specimen, but never while
	// it holds the caret — writing back mid-edit would jump the cursor.
	$effect(() => {
		const text = previewText;
		if (
			specimenEl &&
			document.activeElement !== specimenEl &&
			specimenEl.textContent !== text
		) {
			// Writing textContent by hand is the point: `bind:textContent` would write on every
			// keystroke and move the caret, and the guard above is what keeps it out of an edit.
			// eslint-disable-next-line svelte/no-dom-manipulating
			specimenEl.textContent = text;
		}
	});

	// Leaving the preview must not leave a parse running in the backend.
	$effect(() => () => cancelActiveParserExport());

	$effect(() => {
		const faceId = selectedFace?.id;
		faceInspection = null;
		inspectionError = '';
		// Abandon a snapshot still being built for the face we just left: it can be a long
		// parse, and nothing is waiting for it any more.
		cancelActiveParserExport();
		parserExport = null;
		parserError = '';
		parserCopyLabel = 'Copy JSON';
		axisOverrides = {};
		if (!faceId) return;
		if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) {
			inspectionError = 'Metric data is available in the desktop app.';
			return;
		}

		let cancelled = false;
		inspectionLoading = true;
		void inspector
			.inspectFace(faceId)
			.then((inspection) => {
				if (!cancelled && inspection.faceId === faceId) faceInspection = inspection;
			})
			.catch((error: unknown) => {
				if (!cancelled) inspectionError = commandErrorMessage(error);
			})
			.finally(() => {
				if (!cancelled) inspectionLoading = false;
			});

		return () => {
			cancelled = true;
		};
	});

	$effect(() => {
		const mode = glyphViewMode;
		const faceId = selectedFace?.id;
		const inspectedFaceId = faceInspection?.faceId;
		const codepoint = selectedGlyphCodepoint;
		const variations = glyphVariationValues;

		if (mode === 'fill') {
			glyphOutlineLoading = false;
			glyphOutlineError = '';
			return;
		}

		glyphOutline = null;
		glyphOutlineError = '';
		if (!faceId || inspectedFaceId !== faceId) return;
		if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) {
			glyphOutlineError = 'Outline data is available in the desktop app.';
			return;
		}

		const cacheKey = glyphOutlineCacheKey(faceId, codepoint, variations);
		const cached = glyphOutlineCache.get(cacheKey);
		if (cached) {
			glyphOutline = cached;
			glyphOutlineLoading = false;
			return;
		}

		let cancelled = false;
		const timer = window.setTimeout(() => {
			glyphOutlineLoading = true;
			void inspector
				.inspectGlyphOutline({ faceId, codepoint, variations })
				.then((outline) => {
					if (cancelled) return;
					glyphOutlineCache.set(cacheKey, outline);
					glyphOutline = outline;
				})
				.catch((error: unknown) => {
					if (!cancelled) glyphOutlineError = commandErrorMessage(error);
				})
				.finally(() => {
					if (!cancelled) glyphOutlineLoading = false;
				});
		}, 70);

		return () => {
			cancelled = true;
			window.clearTimeout(timer);
		};
	});

	$effect(() => {
		if (typeof window === 'undefined') return;
		const query = window.matchMedia('(prefers-reduced-motion: reduce)');
		const syncPreference = () => (prefersReducedMotion = query.matches);
		syncPreference();
		query.addEventListener('change', syncPreference);
		return () => query.removeEventListener('change', syncPreference);
	});

	$effect(() => {
		const faceId = faceInspection?.faceId;
		const coverageKey = faceId ? `${faceId}:${glyphSetScope}` : null;
		if (!coverageKey || coverageKey === glyphCoverageFaceId) return;
		glyphCoverageFaceId = coverageKey;
		expandedGlyphCategories.clear();
		glyphCategoryLimits = {};
	});

	// Shadow-lift the sticky control bar once the hero scrolls past it.
	$effect(() => {
		const sentinel = sentinelEl;
		if (!sentinel) return;
		const observer = new IntersectionObserver(
			([entry]) => {
				stuck = !entry.isIntersecting;
			},
			{ threshold: 0 }
		);
		observer.observe(sentinel);
		return () => observer.disconnect();
	});

	// Retarget the sticky bar to whatever sits under it. The band starts just below the bar
	// and covers the upper viewport, so the styles list claims the controls only while it is
	// the thing being read, then hands them back to the hero tester above or the glyphs below.
	$effect(() => {
		const section = stylesSectionEl;
		if (!section || typeof IntersectionObserver === 'undefined') return;
		const observer = new IntersectionObserver(
			([entry]) => {
				inStyles = entry.isIntersecting;
			},
			{ rootMargin: '-96px 0px -55% 0px', threshold: 0 }
		);
		observer.observe(section);
		return () => observer.disconnect();
	});

	// The characters section claims the bar the same way, so Size resizes the glyph grid while
	// it is on screen. Styles wins when both overlap the band, since it sits higher up.
	$effect(() => {
		const section = glyphsSectionEl;
		if (!section || typeof IntersectionObserver === 'undefined') return;
		const observer = new IntersectionObserver(
			([entry]) => {
				inGlyphs = entry.isIntersecting;
			},
			{ rootMargin: '-96px 0px -55% 0px', threshold: 0 }
		);
		observer.observe(section);
		return () => observer.disconnect();
	});

	function handleSpecimenInput() {
		if (specimenEl) onPreviewText(specimenEl.textContent ?? '');
	}

	function handleSpecimenKeydown(event: KeyboardEvent) {
		// A tester is single-line in spirit; keep newlines out of the specimen.
		if (event.key === 'Enter') event.preventDefault();
	}

	function focusSpecimen() {
		specimenEl?.focus();
		const selection = window.getSelection();
		if (selection && specimenEl) {
			selection.selectAllChildren(specimenEl);
			selection.collapseToEnd();
		}
	}

	function setGlyphWeight(weight: number) {
		selectedFaceOverrideId = null;
		glyphWeightOverride = weight;
	}

	function selectInspectionFace(faceId: string) {
		const face = family?.faces.find((candidate) => candidate.id === faceId);
		if (!face) return;
		selectedFaceOverrideId = face.id;
		glyphWeightOverride = face.weight;
	}

	function previewGlyph(glyph: string) {
		if (lockedGlyph === null) selectedGlyph = glyph;
	}

	function faceMenu(face: InspectedFace) {
		// A Discover file is not on this computer, so it has no file to show and no path to copy.
		const onDisk = !family?.catalogue && onRevealFile && onCopyFilePath;
		return faceContextMenu({
			familyName: family?.name ?? '',
			face,
			native,
			onRevealFile: onDisk ? () => onRevealFile(face.id) : undefined,
			onCopyFilePath: onDisk ? () => onCopyFilePath(face.id) : undefined,
			onCopy
		});
	}

	// How much of a Discover family FontNest has installed, in the words the header uses.
	function catalogueStatus(catalogue: NonNullable<InspectedFamily['catalogue']>, files: number) {
		if (catalogue.installedCount === 0) {
			return {
				label: 'Not installed',
				description: `Shown from ${catalogue.provider}. Nothing has been added to this computer.`
			};
		}
		if (catalogue.installedCount >= files) {
			return {
				label: 'Installed',
				description: `FontNest installed this family from ${catalogue.provider}.`
			};
		}
		return {
			label: `${catalogue.installedCount} of ${files} installed`,
			description: `FontNest installed some of this family's files from ${catalogue.provider}.`
		};
	}

	function glyphMenu(codepoint: number) {
		const glyph = String.fromCodePoint(codepoint);
		return glyphContextMenu({
			codepoint,
			locked: lockedGlyph === glyph,
			onToggleLock: () => toggleGlyphLock(glyph),
			onAppendToPreviewText: () => onPreviewText(`${previewText}${glyph}`),
			onCopy
		});
	}

	function toggleGlyphLock(glyph: string) {
		if (lockedGlyph === glyph) {
			lockedGlyph = null;
			return;
		}
		lockedGlyph = glyph;
		selectedGlyph = glyph;
	}

	function toggleGlyphCategory(key: string) {
		if (expandedGlyphCategories.has(key)) {
			expandedGlyphCategories.delete(key);
			return;
		}
		expandedGlyphCategories.add(key);
		if (glyphCategoryLimits[key] === undefined) {
			glyphCategoryLimits = { ...glyphCategoryLimits, [key]: INITIAL_GLYPH_BATCH };
		}
	}

	function showMoreGlyphs(key: string, total: number) {
		const current = glyphCategoryLimits[key] ?? INITIAL_GLYPH_BATCH;
		glyphCategoryLimits = {
			...glyphCategoryLimits,
			[key]: Math.min(total, current + GLYPH_BATCH_SIZE)
		};
	}

	function showAllGlyphs(key: string, total: number) {
		glyphCategoryLimits = { ...glyphCategoryLimits, [key]: total };
	}

	function glyphAccessibleName(codepoint: number): string {
		const display = glyphCellText(codepoint);
		const formatted = formatCodepoint(codepoint);
		return display === formatted ? formatted : `${display}, ${formatted}`;
	}

	function cancelActiveParserExport() {
		const exportId = activeParserExportId;
		if (!exportId) return;
		activeParserExportId = null;
		parserLoading = false;
		// A half-streamed snapshot is not a document, so drop it rather than leaving
		// truncated JSON on screen that the copy button would hand over as if it were whole.
		if (parserExport && !parserExport.complete) parserExport = null;
		if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) return;
		void cancelFontFaceParserExport(exportId).catch(() => undefined);
	}

	function newExportId(): string {
		if (typeof crypto !== 'undefined' && 'randomUUID' in crypto) return crypto.randomUUID();
		return `export-${Date.now().toString(36)}-${Math.floor(Math.random() * 1e9).toString(36)}`;
	}

	async function loadParserJson() {
		const faceId = selectedFace?.id;
		if (!faceId || parserExport?.faceId === faceId || parserLoading) return;
		if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) {
			parserError = 'Parser JSON is available in the desktop app.';
			return;
		}

		const exportId = newExportId();
		activeParserExportId = exportId;
		parserLoading = true;
		parserError = '';
		try {
			await inspector.exportParserJson({ faceId, exportId }, (event) => {
				// A late message from an export the user already moved on from must not
				// overwrite the snapshot now on screen.
				if (activeParserExportId !== exportId) return;
				parserExport = applyParserJsonEvent(parserExport, event);
				// The stream says when it is done, not the command promise. Chunks are
				// delivered over the channel and keep arriving after the command itself
				// has returned, so settling on the promise would drop the tail of them.
				if (event.event === 'finished' || event.event === 'cancelled') {
					activeParserExportId = null;
					parserLoading = false;
				}
			});
			// The command returns once Rust has sent everything, and the queued messages
			// flush just after. If none of them ever settles the stream the export is stuck
			// rather than slow, so say so instead of leaving a progress readout that never
			// moves.
			window.setTimeout(() => {
				if (activeParserExportId !== exportId) return;
				activeParserExportId = null;
				parserLoading = false;
				parserExport = null;
				parserError = 'FontNest could not finish reading that font face.';
			}, PARSER_STREAM_FLUSH_MS);
		} catch (error) {
			if (activeParserExportId === exportId) {
				activeParserExportId = null;
				parserLoading = false;
				parserExport = null;
				parserError = commandErrorMessage(error);
			}
		}
	}

	async function copyParserJson() {
		const text = parserExportText(parserExport);
		if (!text) return;
		try {
			await navigator.clipboard.writeText(text);
			parserCopyLabel = 'Copied';
			window.setTimeout(() => (parserCopyLabel = 'Copy JSON'), 1600);
		} catch {
			parserCopyLabel = 'Copy failed';
		}
	}

	function commandErrorMessage(error: unknown): string {
		if (typeof error === 'object' && error && 'message' in error) {
			return String(error.message);
		}
		return 'FontNest could not inspect this font face.';
	}

	function formatBytes(bytes: number): string {
		if (bytes < 1024) return `${bytes} B`;
		if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
		return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
	}

	function formatInteger(value: number): string {
		return new Intl.NumberFormat().format(value);
	}

	function widthClassName(width: number): string {
		return (
			[
				'',
				'Ultra-condensed',
				'Extra-condensed',
				'Condensed',
				'Semi-condensed',
				'Normal',
				'Semi-expanded',
				'Expanded',
				'Extra-expanded',
				'Ultra-expanded'
			][width] ?? `Class ${width}`
		);
	}

	function embeddingLabel(value: string | null): string {
		if (!value) return 'Not specified';
		return value
			.replace('PreviewAndPrint', 'Preview & print')
			.replace(/([a-z])([A-Z])/g, '$1 $2');
	}

	function formatAxisValue(value: number): string {
		return Number.isInteger(value)
			? String(value)
			: value.toFixed(2).replace(/0+$/, '').replace(/\.$/, '');
	}
</script>

<section class="font-preview-page" aria-labelledby="font-preview-title">
	{#if family}
		<div class="page-inner">
			<header class="preview-header">
				<button type="button" class="back-action" onclick={onBack}>
					<span class="back-icon"><Icon name="chevron" size={15} /></span>
					{backLabel}
				</button>

				<div class="heading-row">
					<div class="heading-copy">
						<h1
							id="font-preview-title"
							class="family-name"
							class:font-pending={titlePending}
							style={`font-family: ${safeFontStack(titleFamily)}; font-weight: ${nameWeight};${noSynthesis}`}
						>
							{family.name}
						</h1>
						<ul class="fact-chips">
							{#if family.catalogue}
								{@const status = catalogueStatus(
									family.catalogue,
									family.fileCount
								)}
								<!-- Said in words and said first: nothing else about the page tells
								     a font that is on this computer from one that is not. -->
								<li class="chip-strong" title={status.description}>
									{status.label}
								</li>
								<li>{family.catalogue.provider}</li>
								<li>{catalogueCategoryLabel(family.catalogue.category)}</li>
								<li>
									{family.fileCount}
									{family.fileCount === 1 ? 'file' : 'files'}
								</li>
								<li title="The licence the catalogue lists for this family.">
									{family.catalogue.license}
								</li>
							{:else}
								<li
									class:chip-strong={!isSystemOnly(family.origins)}
									title={familyOrigin(family.origins).description}
								>
									{familyOrigin(family.origins).label}
								</li>
								{#each family.formats as format (format)}
									<li>{format}</li>
								{/each}
								<li>
									{family.faceCount}
									{family.faceCount === 1 ? 'face' : 'faces'}
								</li>
								<li>
									{family.fileCount}
									{family.fileCount === 1 ? 'file' : 'files'}
								</li>
								<li>{family.monospaced ? 'Monospaced' : 'Proportional'}</li>
							{/if}
							{#if family.variable}
								<li
									class="chip-strong"
									title="One file covers a range of weights or widths."
								>
									Variable
								</li>
							{/if}
							{#if family.hasConflict}
								<li class="chip-warning">
									<Icon name="alert" size={12} /> Conflict
								</li>
							{/if}
						</ul>
					</div>
					<div class="heading-actions">
						<button
							type="button"
							class:pinned
							class="sidebar-action"
							aria-pressed={pinned}
							onclick={onTogglePinned}
						>
							<Icon name="bookmark" size={16} />
							<span>{pinned ? 'Saved' : 'Save to sidebar'}</span>
						</button>
						{@render headerActions?.()}
					</div>
				</div>
				{#if notice}
					<p class="header-notice" role="note">
						<Icon name="alert" size={15} />
						<span>{notice}</span>
					</p>
				{/if}
			</header>

			<span bind:this={sentinelEl} class="scroll-sentinel" aria-hidden="true"></span>

			<div class:stuck class="tester-controls">
				<div class="control-lead">
					{#if activeSection === 'styles'}
						<span class="context-label">
							<strong>Styles</strong>
							<small>
								{#if variableWeightActive}
									{variableWeightRows.length} weights
								{:else}
									{family.faceCount} {family.faceCount === 1 ? 'style' : 'styles'}
								{/if}
							</small>
						</span>
					{:else if variableWeightActive && wghtAxis}
						<label class="size-control weight-slider">
							<span class="control-label">Weight</span>
							<input
								type="range"
								min={wghtAxis.minimum}
								max={wghtAxis.maximum}
								step="1"
								value={heroWeight}
								aria-label="Preview weight"
								aria-valuetext={`${weightName(heroWeight)} ${heroWeight}`}
								oninput={(event) =>
									onPreviewWeight(Number(event.currentTarget.value))}
							/>
							<output>{heroWeight}</output>
						</label>
					{:else}
						<div class="weight-scroller" role="group" aria-label="Preview weight">
							{#each availableWeights as weight (weight)}
								<button
									type="button"
									class:active={previewWeight === weight}
									aria-pressed={previewWeight === weight}
									onclick={() => onPreviewWeight(weight)}
								>
									{weightName(weight)}
									<small>{weight}</small>
								</button>
							{/each}
						</div>
					{/if}
				</div>

				<div class="control-cluster">
					{#if activeSection === 'glyphs'}
						<div
							class="segmented glyph-scope-bar"
							role="group"
							aria-label="Character set size"
						>
							{#each GLYPH_SET_SCOPES as scope (scope.value)}
								<button
									type="button"
									class:active={glyphSetScope === scope.value}
									aria-pressed={glyphSetScope === scope.value}
									onclick={() => (glyphSetScope = scope.value)}
								>
									{scope.label}
								</button>
							{/each}
						</div>
					{/if}
					{#if activeSection === 'styles'}
						<label class="size-control">
							<span class="control-label">Row size</span>
							<input
								type="range"
								min="20"
								max="96"
								step="1"
								value={stylesSize}
								aria-label="Style row size in pixels"
								oninput={(event) =>
									(stylesSize = Number(event.currentTarget.value))}
							/>
							<output>{stylesSize}px</output>
						</label>
					{:else if activeSection === 'glyphs'}
						<label class="size-control">
							<span class="control-label">Glyph size</span>
							<input
								type="range"
								min="16"
								max="64"
								step="1"
								value={glyphSize}
								aria-label="Character grid size in pixels"
								oninput={(event) => (glyphSize = Number(event.currentTarget.value))}
							/>
							<output>{glyphSize}px</output>
						</label>
					{:else}
						<label class="size-control">
							<span class="control-label">Size</span>
							<input
								type="range"
								min="16"
								max="200"
								step="1"
								value={previewSize}
								aria-label="Preview size in pixels"
								oninput={(event) =>
									onPreviewSize(Number(event.currentTarget.value))}
							/>
							<output>{previewSize}px</output>
						</label>
					{/if}

					<div class="segmented" role="group" aria-label="Text alignment">
						<button
							type="button"
							class:active={alignment === 'left'}
							aria-pressed={alignment === 'left'}
							aria-label="Align left"
							onclick={() => (alignment = 'left')}
						>
							<svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
								<path
									d="M4 6.5h16M4 11h10M4 15.5h13"
									fill="none"
									stroke="currentColor"
									stroke-width="1.7"
									stroke-linecap="round"
								/>
							</svg>
						</button>
						<button
							type="button"
							class:active={alignment === 'center'}
							aria-pressed={alignment === 'center'}
							aria-label="Align center"
							onclick={() => (alignment = 'center')}
						>
							<svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
								<path
									d="M4 6.5h16M7 11h10M6 15.5h12"
									fill="none"
									stroke="currentColor"
									stroke-width="1.7"
									stroke-linecap="round"
								/>
							</svg>
						</button>
					</div>

					<div class="segmented text-segmented" role="group" aria-label="Letter case">
						<button
							type="button"
							class:active={letterCase === 'as-typed'}
							aria-pressed={letterCase === 'as-typed'}
							onclick={() => (letterCase = 'as-typed')}>Aa</button
						>
						<button
							type="button"
							class:active={letterCase === 'upper'}
							aria-pressed={letterCase === 'upper'}
							onclick={() => (letterCase = 'upper')}>AA</button
						>
						<button
							type="button"
							class:active={letterCase === 'lower'}
							aria-pressed={letterCase === 'lower'}
							onclick={() => (letterCase = 'lower')}>aa</button
						>
					</div>
				</div>
			</div>

			<div class="tester">
				{#if heroUnavailable}
					<div class="coverage-warning load-failure" role="status">
						<p>
							FontNest could not download this style, so the sample below is in a
							fallback font, not {family.name}.
						</p>
						{#if onRetry}
							<button type="button" onclick={onRetry}>Try again</button>
						{/if}
					</div>
				{/if}
				<!-- svelte-ignore a11y_no_noninteractive_element_to_interactive_role -->
				<p
					bind:this={specimenEl}
					class="specimen"
					class:font-pending={heroPending && !heroUnavailable}
					aria-busy={heroPending && !heroUnavailable ? 'true' : undefined}
					style={heroStyle}
					contenteditable="plaintext-only"
					role="textbox"
					aria-multiline="false"
					aria-label={`Editable ${family.name} preview. Type to change the sample text.`}
					tabindex="0"
					spellcheck="false"
					data-placeholder="Type to preview…"
					oninput={handleSpecimenInput}
					onkeydown={handleSpecimenKeydown}
				></p>
				<button type="button" class="edit-hint" onclick={focusSpecimen}>
					<Icon name="font" size={13} /> Click to edit the sample
				</button>
			</div>

			{#if variableWeightActive && otherAxes.length}
				<section class="axes-section" aria-labelledby="axes-title">
					<div class="axes-head">
						<h2 id="axes-title">
							Variable axes <span class="count">{variationAxes.length}</span>
						</h2>
						<button type="button" class="axes-reset" onclick={resetAxes}>
							Reset to default
						</button>
					</div>
					<div class="axes-grid">
						{#each variationAxes as axis (axis.tag)}
							{@const axisValue =
								axis.tag === 'wght'
									? heroWeight
									: (axisOverrides[axis.tag] ?? axis.default)}
							<label class="axis-field">
								<span class="axis-name">
									<span class="axis-title">
										<strong>{axisLabel(axis.tag)}</strong>
										<code>{axis.tag}</code>
									</span>
									<output>{formatAxisValue(axisValue)}</output>
								</span>
								<input
									type="range"
									min={axis.minimum}
									max={axis.maximum}
									step={axisStep(axis)}
									value={axisValue}
									aria-label={`${axisLabel(axis.tag)} axis`}
									oninput={(event) =>
										axis.tag === 'wght'
											? onPreviewWeight(Number(event.currentTarget.value))
											: setAxisValue(
													axis.tag,
													Number(event.currentTarget.value)
												)}
								/>
								<span class="axis-scale">
									<span>{formatAxisValue(axis.minimum)}</span>
									<span>{formatAxisValue(axis.maximum)}</span>
								</span>
							</label>
						{/each}
					</div>
				</section>
			{/if}

			<SpecimenTemplates
				templates={specimenTemplates}
				familyName={family.name}
				{previewText}
				weight={previewWeight}
				resolveFont={faceFonts ? specimenFont : undefined}
				onNeedFont={faceFonts ? requestSpecimenFont : undefined}
			/>

			<section
				bind:this={stylesSectionEl}
				class="styles-section"
				aria-labelledby="styles-title"
			>
				<div class="section-head">
					<div class="section-title">
						<h2 id="styles-title">
							Styles <span class="count"
								>{variableWeightActive
									? variableWeightRows.length
									: family.faceCount}</span
							>
						</h2>
						{#if variableWeightActive && wghtAxis}
							<p class="section-caption">
								One file, sampled across the weight axis {formatAxisValue(
									wghtAxis.minimum
								)}–{formatAxisValue(wghtAxis.maximum)}. Set the tester with Weight
								up top.
							</p>
						{/if}
					</div>
				</div>

				<ul class="style-list">
					{#if variableWeightActive}
						{#each variableWeightRows as row, index (row.weight)}
							<li class="style-row" style={`--row-index: ${index};`}>
								<div class="style-meta">
									<strong>{weightName(row.weight)}</strong>
									<span class="style-tags">
										<span>{row.weight}</span>
										{#if row.isDefault}<span class="tag-default">Default</span
											>{/if}
										<span class="tag-format">Variable</span>
									</span>
								</div>
								<p class="style-specimen" style={faceVariationStyle(row.weight)}>
									{displayText}
								</p>
							</li>
						{/each}
					{:else}
						{#each family.faces as face, index (face.id)}
							{@const fileFailed = faceFonts?.failed(face.id) ?? false}
							{@const filePending =
								faceFonts !== null && !fileFailed && !faceFonts.family(face.id)}
							<li
								use:contextMenu={() => faceMenu(face)}
								use:loadFaceWhenNear={face}
								class="style-row"
								style={`--row-index: ${index};`}
							>
								<div class="style-meta">
									<strong>{face.styleName || weightName(face.weight)}</strong>
									<span class="style-tags">
										{#if fileFailed}
											<span class="tag-unavailable">Preview unavailable</span>
										{/if}
										<span>{face.weight}</span>
										{#if face.style === 'italic'}<span class="tag-italic"
												>Italic</span
											>{/if}
										<span class="tag-format">{face.format}</span>
									</span>
								</div>
								<p
									class="style-specimen"
									class:font-pending={filePending}
									aria-busy={filePending ? 'true' : undefined}
									style={faceStyle(face)}
								>
									{displayText}
								</p>
							</li>
						{/each}
					{/if}
				</ul>
			</section>

			<section
				bind:this={glyphsSectionEl}
				class="glyphs-section"
				aria-labelledby="glyphs-title"
			>
				<div class="section-head">
					<h2 id="glyphs-title">
						Characters
						{#if faceInspection}
							<span
								class="count"
								title={glyphSetScope === 'basic'
									? `${formatInteger(visibleGlyphCodepoints.length)} basic characters from ${formatInteger(faceInspection.unicodeCodepoints.length)} total`
									: `${formatInteger(faceInspection.unicodeCodepoints.length)} total characters`}
							>
								{formatInteger(visibleGlyphCodepoints.length)}
								{#if glyphSetScope === 'basic'}
									<span class="count-total"
										>/ {formatInteger(
											faceInspection.unicodeCodepoints.length
										)}</span
									>
								{/if}
							</span>
						{/if}
					</h2>
					<div class="character-controls">
						<div
							class="glyph-set-switcher"
							role="group"
							aria-label="Character set size"
						>
							{#each GLYPH_SET_SCOPES as scope (scope.value)}
								<button
									type="button"
									class:active={glyphSetScope === scope.value}
									aria-pressed={glyphSetScope === scope.value}
									onclick={() => (glyphSetScope = scope.value)}
								>
									{scope.label}
								</button>
							{/each}
						</div>
						<div
							class="weight-scroller mini"
							role="group"
							aria-label="Character weight"
						>
							{#each availableWeights as weight (weight)}
								<button
									type="button"
									class:active={glyphWeight === weight}
									aria-pressed={glyphWeight === weight}
									onclick={() => setGlyphWeight(weight)}
								>
									{weight}
								</button>
							{/each}
						</div>
						{#if family.faces.length > 1}
							<label class="face-control">
								<span>Face</span>
								<select
									value={selectedFace?.id ?? ''}
									onchange={(event) =>
										selectInspectionFace(event.currentTarget.value)}
								>
									{#each family.faces as face (face.id)}
										<option value={face.id}
											>{face.styleName} · {face.weight}</option
										>
									{/each}
								</select>
							</label>
						{/if}
					</div>
				</div>

				<div class="glyph-layout">
					<div class="glyph-catalogue" style={`--glyph-size: ${glyphSize}px;`}>
						{#if coverageRenderingApproximate && family.catalogue}
							<p class="coverage-warning" role="status">
								FontNest could not download this file, so the characters below are
								drawn in a fallback font and do not show what {family.name} looks like.
							</p>
						{:else if coverageRenderingApproximate}
							<p class="coverage-warning" role="status">
								FontNest could not load this face's own file, so the characters
								below are drawn through the installed family name. Your system can
								substitute another font for anything this face is missing, which
								makes a character look supported when it is not. The listed
								characters still come from the face itself.
							</p>
						{/if}
						{#if inspectionLoading}
							<div class="glyph-coverage-loading" aria-live="polite">
								<span></span><span></span><span></span>
								<p>Reading every mapped character in this face…</p>
							</div>
						{:else if inspectionError}
							<p class="glyph-coverage-message">{inspectionError}</p>
						{:else if glyphCategories.length}
							<div class="glyph-accordions">
								{#each glyphCategories as group (group.key)}
									{@const expanded = expandedGlyphCategories.has(group.key)}
									{@const limit =
										glyphCategoryLimits[group.key] ?? INITIAL_GLYPH_BATCH}
									<section class:expanded class="glyph-accordion">
										<button
											type="button"
											class="glyph-accordion-trigger"
											aria-expanded={expanded}
											aria-controls={`glyph-panel-${group.key}`}
											onclick={() => toggleGlyphCategory(group.key)}
										>
											<span class="glyph-category-copy">
												<strong>{group.label}</strong>
												<small>{group.description}</small>
											</span>
											<span class="glyph-category-count"
												>{formatInteger(group.codepoints.length)}</span
											>
											<span class="glyph-accordion-chevron" aria-hidden="true"
											></span>
										</button>

										{#if expanded}
											<div
												id={`glyph-panel-${group.key}`}
												class="glyph-accordion-panel"
												in:slide={{
													duration: prefersReducedMotion ? 0 : 300,
													easing: quintOut
												}}
												out:slide={{
													duration: prefersReducedMotion ? 0 : 220,
													easing: quintOut
												}}
											>
												<div class="glyphs" style={faceRenderStyle}>
													{#each group.codepoints.slice(0, limit) as codepoint (codepoint)}
														{@const glyph =
															String.fromCodePoint(codepoint)}
														<button
															use:contextMenu={() =>
																glyphMenu(codepoint)}
															type="button"
															class:active={selectedGlyph === glyph}
															class:locked={lockedGlyph === glyph}
															class:codepoint-placeholder={usesCodepointPlaceholder(
																codepoint
															)}
															aria-pressed={lockedGlyph === glyph}
															aria-label={lockedGlyph === glyph
																? `Unlock ${glyphAccessibleName(codepoint)} from the character preview`
																: `Lock ${glyphAccessibleName(codepoint)} in the character preview`}
															title={`${formatCodepoint(codepoint)} · ${lockedGlyph === glyph ? 'Click to unlock hover preview' : 'Click to lock in the preview'}`}
															onclick={() => toggleGlyphLock(glyph)}
															onmouseenter={() => previewGlyph(glyph)}
															onfocus={() => previewGlyph(glyph)}
														>
															{glyphCellText(codepoint)}
														</button>
													{/each}
												</div>

												{#if limit < group.codepoints.length}
													<div class="glyph-batch-actions">
														<p>
															Showing {formatInteger(
																Math.min(
																	limit,
																	group.codepoints.length
																)
															)} of
															{formatInteger(group.codepoints.length)}
														</p>
														<button
															type="button"
															onclick={() =>
																showMoreGlyphs(
																	group.key,
																	group.codepoints.length
																)}
														>
															Show next {formatInteger(
																Math.min(
																	GLYPH_BATCH_SIZE,
																	group.codepoints.length - limit
																)
															)}
														</button>
														<button
															type="button"
															onclick={() =>
																showAllGlyphs(
																	group.key,
																	group.codepoints.length
																)}
														>
															Show all
														</button>
													</div>
												{/if}
											</div>
										{/if}
									</section>
								{/each}
							</div>
						{:else}
							<p class="glyph-coverage-message">
								This face does not expose Unicode-mapped characters.
							</p>
						{/if}
					</div>

					<aside class="glyph-detail" aria-live="polite">
						<div class="glyph-detail-inner">
							<div class="glyph-view-toolbar">
								<span>View</span>
								<div
									class="glyph-view-switcher"
									role="group"
									aria-label="Glyph drawing mode"
								>
									{#each GLYPH_VIEW_MODES as mode (mode.value)}
										<button
											type="button"
											class:active={glyphViewMode === mode.value}
											aria-pressed={glyphViewMode === mode.value}
											onclick={() => (glyphViewMode = mode.value)}
										>
											{mode.label}
										</button>
									{/each}
								</div>
							</div>
							{#if metricChart && faceInspection}
								<div class:tracing={glyphOutlineLoading} class="metric-chart">
									<svg
										viewBox={`0 0 ${metricChart.width} ${metricChart.height}`}
										role="img"
										aria-label={`${selectedGlyph} ${glyphViewMode} view aligned to the font's cap height, x-height, baseline, and descender`}
										preserveAspectRatio="xMidYMid meet"
									>
										{#each metricGuides as guide (guide.label)}
											<g
												class="metric-guide"
												class:derived={guide.source === 'glyph-bounds'}
											>
												<line
													x1="0"
													x2={metricChart.width}
													y1={metricChart.y(guide.value)}
													y2={metricChart.y(guide.value)}
												/>
												<text
													class="metric-label"
													x={metricChart.labelSize * 0.35}
													y={metricChart.y(guide.value) -
														metricChart.labelSize * 0.32}
													style={`font-size: ${metricChart.labelSize}px;`}
													>{guide.label}{guide.source === 'glyph-bounds'
														? '*'
														: ''}</text
												>
												<text
													class="metric-value"
													x={metricChart.width -
														metricChart.labelSize * 0.35}
													y={metricChart.y(guide.value) -
														metricChart.labelSize * 0.32}
													text-anchor="end"
													style={`font-size: ${metricChart.labelSize}px;`}
													>{guide.value}</text
												>
											</g>
										{/each}

										{#if glyphViewMode === 'fill' || !glyphOutline?.outlineAvailable || !glyphOutlineChart}
											<text
												class:fallback={glyphViewMode !== 'fill'}
												class="metric-glyph"
												x={metricChart.width / 2}
												y={metricChart.y(0)}
												text-anchor="middle"
												style={`${faceRenderStyle} font-size: ${metricChart.fontSize}px;`}
											>
												{selectedGlyph}
											</text>
										{:else}
											<g
												class:show-points={glyphViewMode === 'points'}
												class="glyph-outline-layer"
												transform={glyphOutlineChart.transform}
											>
												{#if glyphViewMode === 'points'}
													<g class="glyph-dimensions" aria-hidden="true">
														<line
															x1="0"
															x2="0"
															y1={faceInspection.metrics.descender}
															y2={faceInspection.metrics.ascender}
														/>
														<line
															x1={glyphOutlineChart.advanceWidth}
															x2={glyphOutlineChart.advanceWidth}
															y1={faceInspection.metrics.descender}
															y2={faceInspection.metrics.ascender}
														/>
														{#if glyphOutline.bounds}
															<rect
																x={glyphOutline.bounds.xMin}
																y={glyphOutline.bounds.yMin}
																width={glyphOutline.bounds.xMax -
																	glyphOutline.bounds.xMin}
																height={glyphOutline.bounds.yMax -
																	glyphOutline.bounds.yMin}
															/>
														{/if}
													</g>
													<g class="glyph-handles" aria-hidden="true">
														{#each glyphOutline.handles as handle, index (`${index}-${handle.x1}-${handle.y1}`)}
															<line
																x1={handle.x1}
																y1={handle.y1}
																x2={handle.x2}
																y2={handle.y2}
															/>
														{/each}
													</g>
												{/if}
												<path
													class="glyph-outline-path"
													d={glyphOutline.pathData}
												/>
												{#if glyphViewMode === 'points'}
													<g
														class="glyph-outline-points"
														aria-hidden="true"
													>
														{#each glyphOutline.points as point, index (`${index}-${point.x}-${point.y}`)}
															<circle
																class={point.kind}
																cx={point.x}
																cy={point.y}
																r={glyphOutlineChart.pointRadius}
															/>
														{/each}
													</g>
												{/if}
											</g>
										{/if}
									</svg>
									{#if glyphViewMode !== 'fill' && (glyphOutlineLoading || glyphOutlineError || (glyphOutline && !glyphOutline.outlineAvailable))}
										<p class="glyph-outline-status">
											{glyphOutlineLoading
												? 'Tracing glyph outline…'
												: glyphOutlineError ||
													'No vector outline, so this is the filled glyph.'}
										</p>
									{/if}
								</div>
							{:else}
								<div class="glyph-big" style={faceRenderStyle}>
									{selectedGlyph}
									{#if inspectionLoading}
										<span class="metric-status">Reading font metrics…</span>
									{:else if inspectionError}
										<span class="metric-status">{inspectionError}</span>
									{/if}
								</div>
							{/if}
							<dl class="glyph-facts">
								<div class="selection-state">
									<dt>Selection</dt>
									<dd>{lockedGlyph === null ? 'Hover preview' : 'Locked'}</dd>
								</div>
								<div>
									<dt>Unicode</dt>
									<dd>{selectedCodepoint}</dd>
								</div>
								<div>
									<dt>Weight</dt>
									<dd>{glyphWeight}</dd>
								</div>
								{#if selectedFace}
									<div>
										<dt>Face</dt>
										<dd>{selectedFace.styleName}</dd>
									</div>
								{/if}
								{#if faceInspection}
									<div>
										<dt>Units per em</dt>
										<dd>{faceInspection.metrics.unitsPerEm}</dd>
									</div>
								{/if}
								{#if glyphViewMode !== 'fill'}
									<div>
										<dt>Outline</dt>
										<dd>
											{glyphOutlineLoading
												? 'Reading'
												: glyphOutline?.outlineAvailable
													? `${glyphOutline.contourCount} contours`
													: 'Unavailable'}
										</dd>
									</div>
									{#if glyphOutline?.outlineAvailable}
										<div>
											<dt>Points</dt>
											<dd>{formatInteger(glyphOutline.points.length)}</dd>
										</div>
										{#if glyphOutline.advanceWidth !== null}
											<div>
												<dt>Advance</dt>
												<dd>{glyphOutline.advanceWidth}</dd>
											</div>
										{/if}
										{#if glyphOutline.leftSideBearing !== null}
											<div>
												<dt>Left bearing</dt>
												<dd>{glyphOutline.leftSideBearing}</dd>
											</div>
										{/if}
									{/if}
								{/if}
								{#if hasDerivedMetricGuides}
									<div class="derived-note">
										<dt>* Guide</dt>
										<dd>Measured from H/x</dd>
									</div>
								{/if}
							</dl>
						</div>
					</aside>
				</div>
			</section>

			<section class="details-section" aria-labelledby="details-title">
				<div class="details-heading">
					<h2 id="details-title">Family details</h2>
					{#if selectedFace}
						<p>{selectedFace.styleName} · parsed face {selectedFace.faceIndex}</p>
					{/if}
				</div>
				<div class="details-grid">
					<div class="parsed-summary">
						{#if family.catalogue}
							<!-- What the catalogue says about the family, as distinct from what the
							     parser reads out of the selected file below. -->
							<dl class="summary catalogue-summary" aria-label="Catalogue listing">
								<div>
									<dt>Source</dt>
									<dd>{family.catalogue.provider}</dd>
								</div>
								<div>
									<dt>Licence</dt>
									<dd>{family.catalogue.license}</dd>
								</div>
								<div>
									<dt>Scripts</dt>
									<dd>{family.catalogue.subsets.join(' · ') || 'Not listed'}</dd>
								</div>
								<div>
									<dt>Catalogue version</dt>
									<dd>{family.catalogue.version}</dd>
								</div>
								<div>
									<dt>Updated</dt>
									<dd>{family.catalogue.lastModified}</dd>
								</div>
								<div>
									<dt>Download</dt>
									<dd>
										{family.fileCount}
										{family.fileCount === 1 ? 'file' : 'files'} ·
										{formatBytes(family.catalogue.totalBytes)}
									</dd>
								</div>
							</dl>
						{/if}
						{#if inspectionLoading}
							<div class="details-loading" aria-live="polite">
								<span></span><span></span><span></span><span></span>
								<p>Reading selected face details…</p>
							</div>
						{:else if inspectionError}
							<p class="details-error">{inspectionError}</p>
						{:else if faceInspection && selectedFace}
							<dl class="summary">
								{#if faceInspection.names.fullName}
									<div>
										<dt>Full name</dt>
										<dd>{faceInspection.names.fullName}</dd>
									</div>
								{/if}
								<!-- The catalogue does not list one, so a Discover file has none to
								     show until it is installed and scanned. -->
								{#if !family.catalogue}
									<div>
										<dt>PostScript name</dt>
										<dd>{selectedFace.postScriptName || 'Not provided'}</dd>
									</div>
								{/if}
								{#if faceInspection.names.version}
									<div>
										<dt>Version</dt>
										<dd>{faceInspection.names.version}</dd>
									</div>
								{/if}
								<div>
									<dt>Coverage</dt>
									<dd>
										{formatInteger(faceInspection.properties.glyphCount)} glyphs ·
										{formatInteger(
											faceInspection.properties.unicodeCodepointCount
										)} characters
									</dd>
								</div>
								<div>
									<dt>OpenType tables</dt>
									<dd>{faceInspection.properties.tableCount}</dd>
								</div>
								<div>
									<dt>Design space</dt>
									<dd>
										{faceInspection.variationAxes.length
											? `${faceInspection.variationAxes.length} variation ${faceInspection.variationAxes.length === 1 ? 'axis' : 'axes'}`
											: 'Static face'}
									</dd>
								</div>
								<div>
									<dt>Width class</dt>
									<dd>{widthClassName(faceInspection.properties.width)}</dd>
								</div>
								<div>
									<dt>Face traits</dt>
									<dd>
										{faceInspection.properties.traits.join(' · ') ||
											'None reported'}
									</dd>
								</div>
								{#if faceInspection.properties.italicAngle !== 0}
									<div>
										<dt>Italic angle</dt>
										<dd>
											{formatAxisValue(
												faceInspection.properties.italicAngle
											)}°
										</dd>
									</div>
								{/if}
								<div>
									<dt>Embedding</dt>
									<dd>
										{embeddingLabel(
											faceInspection.properties.embedding.permissions
										)} ·
										{faceInspection.properties.embedding.subsettingAllowed
											? 'subsetting allowed'
											: 'no subsetting'}
									</dd>
								</div>
							</dl>

							<dl class="metric-summary" aria-label="Selected face metrics">
								<div>
									<dt>UPM</dt>
									<dd>{faceInspection.metrics.unitsPerEm}</dd>
								</div>
								<div>
									<dt>Ascender</dt>
									<dd>{faceInspection.metrics.ascender}</dd>
								</div>
								<div>
									<dt>Cap height</dt>
									<dd>{faceInspection.metrics.capitalHeight ?? '—'}</dd>
								</div>
								<div>
									<dt>X-height</dt>
									<dd>{faceInspection.metrics.xHeight ?? '—'}</dd>
								</div>
								<div>
									<dt>Descender</dt>
									<dd>{faceInspection.metrics.descender}</dd>
								</div>
								<div>
									<dt>Line gap</dt>
									<dd>{faceInspection.metrics.lineGap}</dd>
								</div>
							</dl>

							{#if faceInspection.variationAxes.length}
								<div class="axis-summary">
									<h3>Variation axes</h3>
									<ul>
										{#each faceInspection.variationAxes as axis (axis.tag)}
											<li>
												<strong>{axis.tag}</strong>
												<span
													>{formatAxisValue(axis.minimum)} — {formatAxisValue(
														axis.maximum
													)}</span
												>
												<small
													>default {formatAxisValue(axis.default)}</small
												>
											</li>
										{/each}
									</ul>
								</div>
							{/if}

							{#if faceInspection.names.manufacturer || faceInspection.names.designer || faceInspection.names.license}
								<dl class="credits-summary">
									{#if faceInspection.names.manufacturer}
										<div>
											<dt>Manufacturer</dt>
											<dd>{faceInspection.names.manufacturer}</dd>
										</div>
									{/if}
									{#if faceInspection.names.designer}
										<div>
											<dt>Designer</dt>
											<dd>{faceInspection.names.designer}</dd>
										</div>
									{/if}
									{#if faceInspection.names.license}
										<div>
											<dt>License</dt>
											<dd
												class="license-copy"
												title={faceInspection.names.license}
											>
												{faceInspection.names.license}
											</dd>
										</div>
									{/if}
								</dl>
							{/if}
						{:else}
							<p class="details-error">
								Select a face to inspect its parsed details.
							</p>
						{/if}
					</div>

					<div
						class="faces-table"
						role="table"
						aria-label={family.catalogue
							? 'Font files in this family'
							: 'Installed faces'}
					>
						<div class="faces-head" role="row">
							<span role="columnheader">Style</span>
							<span role="columnheader">Weight</span>
							<span role="columnheader">File</span>
							<span role="columnheader"
								>{family.catalogue ? 'Download' : 'Origin'}</span
							>
						</div>
						{#each family.faces as face (face.id)}
							<div
								class="faces-row"
								class:selected={selectedFace?.id === face.id}
								role="row"
								aria-current={selectedFace?.id === face.id ? 'true' : undefined}
							>
								<span role="cell" class="face-style">
									{face.styleName || weightName(face.weight)}
									{#if face.style === 'italic'}<em>Italic</em>{/if}
									{#if face.variable}<small class="face-variable">Variable</small
										>{/if}
									{#if selectedFace?.id === face.id}<small
											class="selected-face-label">Selected</small
										>{/if}
								</span>
								<span role="cell" class="face-weight">{face.weight}</span>
								<span role="cell" class="face-file" title={face.fileName}
									>{face.fileName}</span
								>
								{#if face.origin}
									<span
										role="cell"
										class="face-origin"
										title={fontOrigin(face.origin).description}
										>{fontOrigin(face.origin).label}</span
									>
								{:else}
									<span
										role="cell"
										class="face-origin"
										title={face.installed
											? 'FontNest has installed this file.'
											: 'Not on this computer.'}
										>{face.installed
											? 'Installed'
											: formatBytes(face.sizeBytes ?? 0)}</span
									>
								{/if}
							</div>
						{/each}
					</div>
				</div>
			</section>

			<section class="parser-section" aria-labelledby="parser-title">
				<details
					ontoggle={(event) => {
						if (event.currentTarget.open) void loadParserJson();
						else cancelActiveParserExport();
					}}
				>
					<summary>
						<span class="parser-heading">
							<strong id="parser-title">Parser JSON</strong>
							<small>
								{selectedFace?.styleName ?? 'No face selected'} · {faceInspection?.parserName ??
									'ttf-parser'}
							</small>
						</span>
						<span class="parser-disclosure">View raw data</span>
					</summary>

					<div class="parser-content">
						{#if parserError}
							<p class="parser-error">{parserError}</p>
						{:else if parserExport}
							<div class="parser-toolbar">
								<p>
									{parserExport.parserName}
									{parserExport.parserVersion} ·
									{formatBytes(parserExport.totalBytes)}
									{#if !parserExport.complete}
										· receiving {Math.round(parserProgress * 100)}%
									{/if}
								</p>
								<button
									type="button"
									onclick={copyParserJson}
									disabled={!parserExport.complete}>{parserCopyLabel}</button
								>
							</div>
							{#if parserTruncationNote}
								<p class="parser-note">
									{parserTruncationNote} Section totals are listed under
									<code>limits</code> in the snapshot.
								</p>
							{/if}
							<div
								class="parser-json"
								role="region"
								aria-label="Raw font parser JSON"
							>
								<pre><code>{parserPreviewText}</code></pre>
							</div>
							{#if parserJsonText.length > parserPreviewText.length}
								<p class="parser-note">
									Showing the first {formatInteger(parserPreviewText.length)} characters
									here. Copy JSON gives you the whole snapshot.
								</p>
							{/if}
						{:else if parserLoading}
							<div class="parser-loading" aria-live="polite">
								<span></span><span></span><span></span>
								<p>Exporting tables, names, Unicode mappings, and glyph metrics…</p>
							</div>
						{:else}
							<button
								type="button"
								class="load-parser-action"
								onclick={loadParserJson}
							>
								Load parser JSON
							</button>
						{/if}
					</div>
				</details>
			</section>
		</div>
	{:else}
		<div class="missing-preview">
			<div class="missing-icon"><Icon name="font" size={24} /></div>
			<h1 id="font-preview-title">This font is no longer available</h1>
			<p>Go back and choose another family to preview.</p>
			<button type="button" onclick={onBack}>Back to {backLabel}</button>
		</div>
	{/if}
</section>

<style>
	.font-preview-page {
		min-height: 100%;
		background: var(--color-surface);
	}

	.page-inner {
		max-width: 1200px;
		margin: 0 auto;
		padding: 16px clamp(20px, 3vw, 40px) 56px;
	}

	/* Header */
	.preview-header {
		padding-bottom: 8px;
	}

	.back-action,
	.sidebar-action,
	.missing-preview button {
		display: inline-flex;
		min-height: 36px;
		align-items: center;
		gap: 7px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-text);
		background: var(--color-control);
		font-size: var(--text-label);
		font-weight: 650;
		cursor: pointer;
		transition:
			color var(--motion-fast),
			background var(--motion-fast),
			border-color var(--motion-fast),
			transform var(--motion-fast);
	}

	.back-action {
		padding: 0 10px 0 8px;
		border-color: transparent;
		color: var(--color-muted);
		background: transparent;
	}

	.back-icon {
		display: inline-flex;
		transform: rotate(180deg);
	}

	.back-action:hover,
	.sidebar-action:hover,
	.missing-preview button:hover {
		color: var(--color-text);
		background: var(--color-hover);
	}

	.back-action:active,
	.sidebar-action:active,
	.missing-preview button:active {
		transform: translateY(1px);
	}

	.heading-row {
		display: flex;
		align-items: flex-end;
		justify-content: space-between;
		gap: 24px;
		margin-top: 8px;
	}

	.heading-copy {
		min-width: 0;
	}

	.family-name {
		margin: 0;
		font-size: clamp(2.25rem, 5vw, 3.5rem);
		line-height: 1.05;
		letter-spacing: -0.03em;
		text-wrap: balance;
		overflow-wrap: anywhere;
		font-optical-sizing: auto;
	}

	/* One quiet line of facts, the way a library row lists them, rather than a row of pills. */
	.fact-chips {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 4px 0;
		margin: 10px 0 0;
		padding: 0;
		list-style: none;
		color: var(--color-muted);
		font-size: var(--text-label);
	}

	.fact-chips li {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		white-space: nowrap;
	}

	.fact-chips li + li::before {
		margin: 0 9px;
		color: var(--color-subtle);
		content: '·';
	}

	.fact-chips .chip-strong {
		color: var(--color-text);
		font-weight: 650;
	}

	.fact-chips .chip-warning {
		color: var(--color-warning);
	}

	.sidebar-action {
		flex: none;
		min-height: 32px;
		padding: 0 12px;
	}

	.sidebar-action.pinned {
		border-color: color-mix(in srgb, var(--color-accent) 58%, var(--color-border));
		background: color-mix(in srgb, var(--color-accent) 10%, var(--color-control));
	}

	.sidebar-action.pinned :global(svg) {
		fill: currentColor;
	}

	/* Save sits first and whatever the family's source adds comes after it, so the page's one
	   primary action (Install, for a Discover family) lands at the outer edge. */
	.heading-actions {
		display: flex;
		flex: none;
		flex-wrap: wrap;
		align-items: center;
		justify-content: flex-end;
		gap: var(--space-sm);
	}

	/* A Discover file still on its way. The text is in the fallback font until it lands, so it is
	   held back: a system font must not pass for the family being inspected. */
	.font-pending {
		opacity: 0.32;
	}

	.family-name {
		transition: opacity var(--motion-standard);
	}

	.header-notice {
		display: flex;
		max-width: 72ch;
		align-items: flex-start;
		gap: var(--space-sm);
		margin: 12px 0 0;
		color: var(--color-warning);
		font-size: var(--text-body-sm);
		line-height: 1.5;
	}

	.header-notice span {
		color: var(--color-muted);
	}

	/* Optically centered on the first line of the notice. */
	.header-notice :global(svg) {
		flex: none;
		margin-top: 2px;
	}

	.load-failure {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-sm) var(--space-lg);
	}

	.load-failure p {
		flex: 1 1 32ch;
		margin: 0;
	}

	.load-failure button {
		flex: none;
		min-height: 32px;
		padding: 0 12px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-text);
		background: var(--color-control);
		font-size: var(--text-label);
		font-weight: 650;
		cursor: pointer;
	}

	.load-failure button:hover {
		background: var(--color-hover);
	}

	.load-failure button:focus-visible {
		outline: 2px solid var(--color-focus);
		outline-offset: 2px;
	}

	.scroll-sentinel {
		display: block;
		height: 1px;
		margin-top: 14px;
	}

	/* Sticky tester controls */
	.tester-controls {
		position: sticky;
		top: 0;
		z-index: var(--z-sticky);
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-lg);
		padding: 10px 0;
		margin: 0 calc(clamp(20px, 3vw, 40px) * -1);
		padding-inline: clamp(20px, 3vw, 40px);
		border-bottom: 1px solid var(--color-border);
		background: color-mix(in srgb, var(--color-surface) 88%, transparent);
		backdrop-filter: blur(12px);
		transition:
			box-shadow var(--motion-standard),
			background var(--motion-standard);
	}

	.tester-controls.stuck {
		background: color-mix(in srgb, var(--color-surface) 94%, transparent);
		box-shadow: 0 8px 20px -12px rgba(0, 0, 0, 0.4);
	}

	.weight-scroller {
		display: flex;
		align-items: center;
		gap: 4px;
		min-width: 0;
		overflow-x: auto;
		padding-bottom: 2px;
		scrollbar-width: none;
	}

	.weight-scroller::-webkit-scrollbar {
		display: none;
	}

	.weight-scroller button {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		flex: none;
		height: 32px;
		padding: 0 11px;
		border: 1px solid transparent;
		border-radius: var(--radius-sm);
		color: var(--color-muted);
		background: transparent;
		font-size: var(--text-label);
		font-weight: 650;
		white-space: nowrap;
		cursor: pointer;
		transition:
			color var(--motion-fast),
			background var(--motion-fast);
	}

	.weight-scroller button small {
		color: var(--color-subtle);
		font-size: var(--text-micro);
		font-variant-numeric: tabular-nums;
	}

	.weight-scroller button:hover {
		color: var(--color-text);
		background: var(--color-hover);
	}

	.weight-scroller button.active {
		color: var(--color-text);
		background: var(--color-selected);
	}

	.weight-scroller button.active small {
		color: var(--color-muted);
	}

	.control-cluster {
		display: flex;
		align-items: center;
		gap: var(--space-md);
		flex: none;
	}

	.size-control {
		display: inline-flex;
		align-items: center;
		gap: 9px;
		color: var(--color-muted);
		font-size: var(--text-micro);
		font-weight: 650;
	}

	.size-control input[type='range'] {
		width: 120px;
		accent-color: var(--color-accent);
	}

	.size-control output {
		min-width: 42px;
		color: var(--color-text);
		font-size: var(--text-label);
		font-variant-numeric: tabular-nums;
	}

	.control-label {
		color: var(--color-subtle);
		text-transform: uppercase;
		letter-spacing: 0.04em;
		font-size: var(--text-micro);
	}

	.segmented {
		display: inline-flex;
		flex: none;
		padding: 2px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		background: var(--color-control);
	}

	.segmented button {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		height: 28px;
		min-width: 30px;
		padding: 0 8px;
		border: 0;
		border-radius: var(--radius-sm);
		color: var(--color-muted);
		background: transparent;
		font-size: var(--text-label);
		font-weight: 650;
		cursor: pointer;
		transition:
			color var(--motion-fast),
			background var(--motion-fast);
	}

	.segmented button:hover {
		color: var(--color-text);
	}

	.segmented button.active {
		color: var(--color-text);
		background: var(--color-selected);
	}

	.text-segmented button {
		font-variant-numeric: tabular-nums;
	}

	/* Hero tester */
	.tester {
		padding: clamp(20px, 3vw, 36px) 0 16px;
	}

	.specimen {
		margin: 0;
		color: var(--color-text);
		line-height: 1.06;
		letter-spacing: -0.02em;
		overflow-wrap: anywhere;
		outline: none;
		cursor: text;
		transition:
			font-size var(--motion-standard),
			opacity var(--motion-standard);
	}

	.specimen:empty::before {
		content: attr(data-placeholder);
		color: var(--color-subtle);
	}

	.specimen:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 6px;
		border-radius: var(--radius-sm);
	}

	.edit-hint {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		margin-top: 12px;
		padding: 2px 0;
		border: 0;
		color: var(--color-subtle);
		background: transparent;
		font-size: var(--text-micro);
		font-weight: 600;
		cursor: text;
		transition: color var(--motion-fast);
	}

	.edit-hint:hover {
		color: var(--color-muted);
	}

	/* Section scaffolding */
	.styles-section,
	.glyphs-section,
	.details-section,
	.parser-section {
		padding-top: 28px;
		border-top: 1px solid var(--color-border);
		margin-top: 8px;
	}

	.section-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-lg);
		margin-bottom: 4px;
	}

	.section-head h2,
	.details-section h2 {
		display: flex;
		align-items: baseline;
		gap: 10px;
		margin: 0;
		font-size: var(--text-heading-sm);
		font-weight: 650;
		letter-spacing: -0.015em;
	}

	.section-head .count {
		color: var(--color-subtle);
		font-size: var(--text-body-sm);
		font-variant-numeric: tabular-nums;
	}

	.section-head .count-total {
		color: var(--color-subtle);
		font-weight: 450;
	}

	/* Contextual bar: the left slot swaps between weight tabs, a variable weight slider,
	   and a plain section label depending on what sits under the bar. */
	.control-lead {
		display: flex;
		min-width: 0;
		flex: 1 1 auto;
		align-items: center;
		gap: var(--space-sm);
	}

	.weight-slider input[type='range'] {
		width: clamp(120px, 22vw, 240px);
	}

	.context-label {
		display: inline-flex;
		align-items: baseline;
		gap: 8px;
	}

	.context-label strong {
		font-size: var(--text-label);
		font-weight: 650;
	}

	.context-label small {
		color: var(--color-subtle);
		font-size: var(--text-micro);
		font-variant-numeric: tabular-nums;
	}

	.section-title {
		display: grid;
		min-width: 0;
		gap: 3px;
	}

	.section-caption {
		margin: 0;
		max-width: 62ch;
		color: var(--color-subtle);
		font-size: var(--text-micro);
	}

	/* Variable axes tester */
	.axes-section {
		padding-top: 28px;
		border-top: 1px solid var(--color-border);
		margin-top: 8px;
	}

	.axes-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-lg);
		margin-bottom: 16px;
	}

	.axes-head h2 {
		display: flex;
		align-items: baseline;
		gap: 10px;
		margin: 0;
		font-size: var(--text-heading-sm);
		font-weight: 650;
		letter-spacing: -0.015em;
	}

	.axes-head .count {
		color: var(--color-subtle);
		font-size: var(--text-body-sm);
		font-variant-numeric: tabular-nums;
	}

	.axes-reset {
		height: 32px;
		flex: none;
		padding: 0 12px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-sm);
		color: var(--color-text);
		background: var(--color-control);
		font-size: var(--text-label);
		font-weight: 650;
		cursor: pointer;
		transition: background var(--motion-fast);
	}

	.axes-reset:hover {
		background: var(--color-selected);
	}

	.axes-reset:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}

	.axes-grid {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(248px, 1fr));
		gap: 14px 24px;
	}

	.axis-field {
		display: grid;
		gap: 10px;
		padding: 13px 15px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		background: var(--color-panel);
	}

	.axis-name {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: 10px;
	}

	.axis-title {
		display: inline-flex;
		align-items: baseline;
		gap: 7px;
	}

	.axis-title strong {
		font-size: var(--text-label);
		font-weight: 650;
	}

	.axis-title code {
		color: var(--color-subtle);
		font-family: ui-monospace, 'Cascadia Code', monospace;
		font-size: var(--text-micro);
	}

	.axis-name output {
		color: var(--color-text);
		font-size: var(--text-label);
		font-variant-numeric: tabular-nums;
	}

	.axis-field input[type='range'] {
		width: 100%;
		accent-color: var(--color-accent);
	}

	.axis-scale {
		display: flex;
		justify-content: space-between;
		color: var(--color-subtle);
		font-size: var(--text-micro);
		font-variant-numeric: tabular-nums;
	}

	/* Styles list */
	.style-list {
		margin: 0;
		padding: 0;
		list-style: none;
	}

	.style-row {
		padding: 20px 0;
		border-bottom: 1px solid var(--color-border);
		animation: style-in var(--motion-standard) both;
		animation-delay: calc(var(--row-index) * 45ms);
	}

	.style-meta {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: 12px;
		margin-bottom: 12px;
	}

	.style-meta strong {
		font-size: var(--text-body-sm);
		font-weight: 650;
	}

	.style-tags {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		color: var(--color-subtle);
		font-size: var(--text-micro);
		font-variant-numeric: tabular-nums;
	}

	.tag-italic {
		font-style: italic;
		color: var(--color-muted);
	}

	.tag-format {
		padding: 1px 7px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-shell);
	}

	.tag-default {
		padding: 1px 7px;
		border: 1px solid color-mix(in srgb, var(--color-accent) 45%, var(--color-border));
		border-radius: var(--radius-shell);
		color: var(--color-text);
	}

	.tag-unavailable {
		color: var(--color-warning);
	}

	.style-specimen {
		margin: 0;
		color: var(--color-text);
		line-height: 1.14;
		letter-spacing: -0.015em;
		overflow-wrap: anywhere;
		transition:
			font-size var(--motion-fast),
			opacity var(--motion-standard);
	}

	/* Glyphs — catalogue on the left, live inspector on the right */
	.glyph-layout {
		display: grid;
		grid-template-columns: minmax(0, 1.55fr) minmax(380px, 0.85fr);
		gap: 32px;
		margin-top: 18px;
		align-items: start;
	}

	.glyph-catalogue {
		min-width: 0;
	}

	.glyph-accordions {
		border-top: 1px solid var(--color-border);
	}

	.glyph-accordion {
		border-bottom: 1px solid var(--color-border);
	}

	.glyph-accordion-trigger {
		display: grid;
		width: 100%;
		min-height: 64px;
		grid-template-columns: minmax(0, 1fr) auto 16px;
		gap: 14px;
		align-items: center;
		padding: 10px 12px;
		border: 0;
		border-radius: 0;
		color: var(--color-text);
		background: transparent;
		text-align: left;
		cursor: pointer;
		transition: background var(--motion-fast);
	}

	.glyph-accordion-trigger:hover {
		background: var(--color-hover);
	}

	.glyph-accordion-trigger:focus-visible {
		position: relative;
		z-index: 1;
		outline: 2px solid var(--focus-ring);
		outline-offset: -3px;
	}

	.glyph-category-copy {
		display: grid;
		min-width: 0;
		gap: 3px;
	}

	.glyph-category-copy strong {
		font-size: var(--text-body-sm);
		font-weight: 650;
		letter-spacing: -0.01em;
	}

	.glyph-category-copy small {
		overflow: hidden;
		color: var(--color-muted);
		font-size: var(--text-micro);
		font-weight: 500;
		line-height: 1.35;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.glyph-category-count {
		min-width: 42px;
		padding: 3px 8px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-shell);
		color: var(--color-muted);
		font-size: var(--text-micro);
		font-weight: 650;
		font-variant-numeric: tabular-nums;
		text-align: center;
	}

	.glyph-accordion-chevron {
		width: 8px;
		height: 8px;
		border-right: 1.5px solid currentColor;
		border-bottom: 1.5px solid currentColor;
		color: var(--color-muted);
		transform: rotate(45deg) translate(-1px, -1px);
		transition: transform 240ms cubic-bezier(0.16, 1, 0.3, 1);
	}

	.glyph-accordion.expanded .glyph-accordion-chevron {
		transform: rotate(225deg) translate(-1px, -1px);
	}

	.glyph-accordion-panel {
		contain: layout paint;
		padding: 0 0 16px;
	}

	.glyphs {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(calc(var(--glyph-size, 28px) * 1.92), 1fr));
		border-top: 1px solid var(--color-border);
		border-left: 1px solid var(--color-border);
	}

	.glyphs button {
		position: relative;
		display: grid;
		aspect-ratio: 1;
		place-items: center;
		padding: 0;
		border: 0;
		border-right: 1px solid var(--color-border);
		border-bottom: 1px solid var(--color-border);
		font-size: var(--glyph-size, 28px);
		font-family: inherit;
		color: var(--color-text);
		background: transparent;
		cursor: pointer;
		transition:
			background var(--motion-fast),
			color var(--motion-fast);
	}

	.glyphs button:hover {
		background: var(--color-hover);
	}

	.glyphs button:focus-visible {
		z-index: 1;
		outline: 2px solid var(--focus-ring);
		outline-offset: -3px;
	}

	.glyphs button.active {
		color: var(--color-accent-ink);
		background: var(--color-accent);
	}

	.glyphs button.locked {
		box-shadow: inset 0 0 0 2px var(--focus-ring);
	}

	.glyphs button.locked::after {
		position: absolute;
		top: 5px;
		right: 5px;
		content: 'LOCKED';
		font-family:
			Geist, 'Segoe UI Variable', 'Segoe UI', Inter, ui-sans-serif, system-ui, sans-serif;
		font-size: 7px;
		font-weight: 750;
		line-height: 1;
		letter-spacing: 0.035em;
	}

	.glyphs button.codepoint-placeholder {
		padding: 4px;
		font-family:
			Geist, 'Segoe UI Variable', 'Segoe UI', Inter, ui-sans-serif, system-ui, sans-serif;
		font-size: 9px;
		font-weight: 650;
		font-variant-numeric: tabular-nums;
		letter-spacing: -0.02em;
	}

	.glyph-batch-actions {
		display: flex;
		min-height: 48px;
		align-items: center;
		justify-content: flex-end;
		gap: 8px;
		padding: 10px 12px 0;
	}

	.glyph-batch-actions p {
		margin: 0 auto 0 0;
		color: var(--color-muted);
		font-size: var(--text-micro);
		font-variant-numeric: tabular-nums;
	}

	.glyph-batch-actions button {
		height: 30px;
		padding: 0 10px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-sm);
		color: var(--color-text);
		background: var(--color-control);
		font-family: inherit;
		font-size: var(--text-micro);
		font-weight: 650;
		cursor: pointer;
		transition: background var(--motion-fast);
	}

	.glyph-batch-actions button:hover {
		background: var(--color-hover);
	}

	.glyph-batch-actions button:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}

	.glyph-coverage-loading {
		display: grid;
		gap: 8px;
		padding: 8px 0;
	}

	.glyph-coverage-loading span {
		display: block;
		height: 64px;
		border-radius: var(--radius-xs);
		background: var(--color-control);
		animation: parser-pulse 1.2s ease-in-out infinite alternate;
	}

	.glyph-coverage-loading span:nth-child(2) {
		width: 92%;
	}

	.glyph-coverage-loading span:nth-child(3) {
		width: 84%;
	}

	.coverage-warning {
		margin: 0 0 var(--space-md);
		padding: var(--space-sm) var(--space-md);
		border: 1px solid var(--color-border);
		border-radius: 10px;
		background: var(--color-panel);
		color: var(--color-muted);
		font-size: var(--text-body-sm);
		line-height: 1.5;
	}

	.glyph-coverage-loading p,
	.glyph-coverage-message {
		margin: 4px 0 0;
		color: var(--color-muted);
		font-size: var(--text-body-sm);
	}

	.glyph-detail {
		position: sticky;
		top: 76px;
		align-self: start;
	}

	.glyph-detail-inner {
		border: 1px solid var(--color-border);
		border-radius: var(--radius-lg);
		background: var(--color-panel);
		overflow: hidden;
	}

	.glyph-view-toolbar {
		display: flex;
		min-height: 44px;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
		padding: 7px 10px 7px 14px;
		border-bottom: 1px solid var(--color-border);
		color: var(--color-muted);
		font-size: var(--text-micro);
		font-weight: 650;
	}

	.glyph-set-switcher,
	.glyph-view-switcher {
		display: inline-flex;
		align-items: center;
		padding: 2px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-sm);
		background: var(--color-control);
	}

	.glyph-set-switcher button,
	.glyph-view-switcher button {
		height: 26px;
		padding: 0 9px;
		border: 0;
		border-radius: var(--radius-xs);
		color: var(--color-muted);
		background: transparent;
		font-family: inherit;
		font-size: var(--text-micro);
		font-weight: 650;
		cursor: pointer;
		transition:
			color var(--motion-fast),
			background var(--motion-fast);
	}

	.glyph-set-switcher button:hover,
	.glyph-view-switcher button:hover {
		color: var(--color-text);
	}

	.glyph-set-switcher button.active,
	.glyph-view-switcher button.active {
		color: var(--color-text);
		background: var(--color-selected);
	}

	.glyph-set-switcher button:focus-visible,
	.glyph-view-switcher button:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}

	.glyph-big {
		position: relative;
		display: grid;
		place-items: center;
		aspect-ratio: 1;
		padding: 20px;
		font-size: clamp(120px, 16vw, 200px);
		line-height: 1;
		color: var(--color-text);
		border-bottom: 1px solid var(--color-border);
	}

	.metric-status {
		position: absolute;
		right: 14px;
		bottom: 12px;
		left: 14px;
		color: var(--color-muted);
		font-family:
			Geist, 'Segoe UI Variable', 'Segoe UI', Inter, ui-sans-serif, system-ui, sans-serif;
		font-size: var(--text-micro);
		font-weight: 600;
		line-height: 1.35;
		text-align: center;
	}

	.metric-chart {
		position: relative;
		display: grid;
		aspect-ratio: 1;
		place-items: stretch;
		border-bottom: 1px solid var(--color-border);
		background: var(--color-panel);
	}

	.metric-chart svg {
		display: block;
		width: 100%;
		height: 100%;
		overflow: visible;
		transition: opacity var(--motion-fast);
	}

	.metric-chart.tracing svg {
		opacity: 0.78;
	}

	.metric-glyph {
		fill: var(--color-text);
		font-optical-sizing: auto;
	}

	.metric-glyph.fallback {
		opacity: 0.22;
	}

	.glyph-outline-layer {
		animation: glyph-outline-reveal 180ms cubic-bezier(0.16, 1, 0.3, 1) both;
	}

	.glyph-outline-path {
		fill: none;
		stroke: var(--color-text);
		stroke-width: 1.35;
		stroke-linejoin: round;
		stroke-linecap: round;
		vector-effect: non-scaling-stroke;
	}

	.glyph-outline-layer.show-points .glyph-outline-path {
		stroke: color-mix(in srgb, var(--color-text) 76%, var(--color-muted));
		stroke-width: 1.05;
	}

	.glyph-handles line {
		stroke: var(--color-subtle);
		stroke-width: 0.8;
		stroke-opacity: 0.72;
		vector-effect: non-scaling-stroke;
	}

	.glyph-dimensions line,
	.glyph-dimensions rect {
		fill: none;
		stroke: var(--color-border);
		stroke-width: 0.8;
		stroke-dasharray: 3 3;
		vector-effect: non-scaling-stroke;
	}

	.glyph-outline-points circle {
		stroke: var(--color-panel);
		stroke-width: 1.5;
		vector-effect: non-scaling-stroke;
	}

	.glyph-outline-points .on-curve {
		fill: var(--color-text);
	}

	.glyph-outline-points .off-curve {
		fill: var(--color-subtle);
	}

	.glyph-outline-status {
		position: absolute;
		right: 12px;
		bottom: 10px;
		left: 12px;
		margin: 0;
		padding: 5px 8px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-sm);
		color: var(--color-muted);
		background: color-mix(in srgb, var(--color-panel) 92%, transparent);
		font-size: var(--text-micro);
		font-weight: 600;
		line-height: 1.35;
		text-align: center;
	}

	@keyframes glyph-outline-reveal {
		from {
			opacity: 0;
		}
		to {
			opacity: 1;
		}
	}

	.metric-guide line {
		stroke: var(--color-border);
		stroke-width: 1;
		vector-effect: non-scaling-stroke;
	}

	.metric-guide.derived line {
		stroke-dasharray: 4 3;
	}

	.metric-label,
	.metric-value {
		fill: var(--color-muted);
		stroke: var(--color-panel);
		stroke-width: 0.3em;
		stroke-linejoin: round;
		paint-order: stroke fill;
		font-family:
			Geist, 'Segoe UI Variable', 'Segoe UI', Inter, ui-sans-serif, system-ui, sans-serif;
		font-weight: 600;
	}

	.metric-value {
		font-variant-numeric: tabular-nums;
	}

	.glyph-facts {
		display: grid;
		margin: 0;
	}

	.glyph-facts div {
		display: flex;
		justify-content: space-between;
		gap: 12px;
		padding: 11px 16px;
		font-size: var(--text-body-sm);
	}

	.glyph-facts div + div {
		border-top: 1px solid var(--color-border);
	}

	.glyph-facts dt {
		color: var(--color-muted);
	}

	.glyph-facts dd {
		margin: 0;
		font-weight: 650;
		font-variant-numeric: tabular-nums;
	}

	.glyph-facts .derived-note {
		color: var(--color-muted);
		font-size: var(--text-micro);
	}

	.weight-scroller.mini {
		flex: none;
		max-width: min(60%, 420px);
	}

	.character-controls {
		display: flex;
		min-width: 0;
		align-items: center;
		justify-content: flex-end;
		gap: var(--space-sm);
	}

	.glyph-set-switcher {
		flex: none;
	}

	.face-control {
		display: inline-flex;
		align-items: center;
		gap: 7px;
		color: var(--color-subtle);
		font-size: var(--text-micro);
		font-weight: 650;
	}

	.face-control select {
		height: 30px;
		max-width: 190px;
		padding: 0 28px 0 9px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-sm);
		color: var(--color-text);
		background: var(--color-control);
		font: inherit;
		font-size: var(--text-micro);
		cursor: pointer;
	}

	.face-control select:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}

	.weight-scroller.mini button {
		height: 28px;
		padding: 0 9px;
		font-variant-numeric: tabular-nums;
	}

	/* Details */
	.details-heading {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: 20px;
	}

	.details-heading p {
		margin: 0;
		color: var(--color-subtle);
		font-size: var(--text-micro);
		font-variant-numeric: tabular-nums;
	}

	.details-grid {
		display: grid;
		grid-template-columns: minmax(360px, 1fr) minmax(440px, 1.2fr);
		gap: 32px;
		margin-top: 16px;
	}

	.parsed-summary {
		min-width: 0;
	}

	.summary {
		display: grid;
		gap: 0;
		margin: 0;
		align-content: start;
	}

	.summary div {
		display: flex;
		justify-content: space-between;
		gap: 18px;
		padding: 10px 0;
		border-bottom: 1px solid var(--color-border);
		font-size: var(--text-body-sm);
	}

	.summary dt {
		color: var(--color-muted);
	}

	.summary dd {
		margin: 0;
		font-weight: 650;
		text-align: right;
		overflow-wrap: anywhere;
	}

	/* The catalogue's listing reads as its own group above what the parser found in the file. */
	.catalogue-summary {
		margin-bottom: var(--space-xl);
	}

	.metric-summary {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		margin: 20px 0 0;
		border-block: 1px solid var(--color-border);
	}

	.metric-summary div {
		min-width: 0;
		padding: 10px 0;
	}

	.metric-summary div:not(:nth-child(3n + 1)) {
		padding-left: 14px;
		border-left: 1px solid var(--color-border);
	}

	.metric-summary div:nth-child(n + 4) {
		border-top: 1px solid var(--color-border);
	}

	.metric-summary dt {
		color: var(--color-subtle);
		font-size: var(--text-micro);
	}

	.metric-summary dd {
		margin: 3px 0 0;
		font-size: var(--text-body-sm);
		font-weight: 650;
		font-variant-numeric: tabular-nums;
	}

	.axis-summary {
		margin-top: 20px;
	}

	.axis-summary h3 {
		margin: 0 0 9px;
		color: var(--color-muted);
		font-size: var(--text-label);
		font-weight: 650;
	}

	.axis-summary ul {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(132px, 1fr));
		gap: 1px;
		margin: 0;
		padding: 1px;
		background: var(--color-border);
		list-style: none;
	}

	.axis-summary li {
		display: grid;
		gap: 2px;
		padding: 9px 10px;
		background: var(--color-surface);
		font-variant-numeric: tabular-nums;
	}

	.axis-summary strong {
		font-family: ui-monospace, 'Cascadia Code', monospace;
		font-size: var(--text-label);
	}

	.axis-summary span,
	.axis-summary small {
		color: var(--color-muted);
		font-size: var(--text-micro);
	}

	.credits-summary {
		display: grid;
		gap: 6px;
		margin: 18px 0 0;
		color: var(--color-muted);
		font-size: var(--text-micro);
	}

	.credits-summary div {
		display: grid;
		grid-template-columns: 88px minmax(0, 1fr);
		gap: 12px;
	}

	.credits-summary dd {
		margin: 0;
		color: var(--color-text);
		overflow-wrap: anywhere;
	}

	.license-copy {
		display: -webkit-box;
		overflow: hidden;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 2;
		line-clamp: 2;
	}

	.details-loading {
		display: grid;
		gap: 9px;
		padding: 4px 0 16px;
	}

	.details-loading span {
		display: block;
		height: 34px;
		border-radius: var(--radius-xs);
		background: var(--color-control);
		animation: parser-pulse 1.2s ease-in-out infinite alternate;
	}

	.details-loading span:nth-child(2) {
		width: 88%;
	}

	.details-loading span:nth-child(3) {
		width: 94%;
	}

	.details-loading span:nth-child(4) {
		width: 76%;
	}

	.details-loading p,
	.details-error {
		margin: 4px 0 0;
		color: var(--color-muted);
		font-size: var(--text-body-sm);
	}

	.faces-table {
		font-size: var(--text-body-sm);
		font-variant-numeric: tabular-nums;
	}

	.faces-head,
	.faces-row {
		display: grid;
		grid-template-columns: minmax(120px, 1fr) 70px minmax(0, 1.4fr) minmax(96px, 0.7fr);
		gap: 16px;
		align-items: center;
		padding: 10px 0;
		border-bottom: 1px solid var(--color-border);
	}

	.face-variable {
		color: var(--color-muted);
		font-size: var(--text-micro);
		font-weight: 650;
	}

	.face-origin {
		overflow: hidden;
		color: var(--color-muted);
		font-size: var(--text-micro);
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.faces-head {
		color: var(--color-subtle);
		font-size: var(--text-micro);
		font-weight: 650;
		text-transform: uppercase;
		letter-spacing: 0.04em;
	}

	.faces-row.selected {
		margin-inline: -8px;
		padding-inline: 8px;
		border-radius: var(--radius-xs);
		background: var(--color-selected);
	}

	.face-style em {
		margin-left: 6px;
		color: var(--color-muted);
		font-size: var(--text-micro);
		font-style: italic;
	}

	.selected-face-label {
		margin-left: 7px;
		color: var(--color-muted);
		font-size: var(--text-micro);
		font-weight: 600;
	}

	.face-weight {
		color: var(--color-muted);
	}

	.face-file {
		overflow: hidden;
		color: var(--color-muted);
		font-size: var(--text-micro);
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	/* Parser snapshot — exhaustive data stays disclosed and lazy. */
	.parser-section details {
		border-bottom: 1px solid var(--color-border);
	}

	.parser-section summary {
		display: flex;
		min-height: 58px;
		align-items: center;
		justify-content: space-between;
		gap: 20px;
		padding: 0 2px;
		cursor: pointer;
		list-style: none;
	}

	.parser-section summary::-webkit-details-marker {
		display: none;
	}

	.parser-section summary:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 3px;
	}

	.parser-heading {
		display: grid;
		gap: 3px;
	}

	.parser-heading strong {
		font-size: var(--text-heading-sm);
		font-weight: 650;
		letter-spacing: -0.015em;
	}

	.parser-heading small,
	.parser-disclosure {
		color: var(--color-muted);
		font-size: var(--text-micro);
	}

	.parser-disclosure {
		display: inline-flex;
		align-items: center;
		gap: 7px;
		font-weight: 650;
	}

	.parser-disclosure::after {
		content: '';
		width: 7px;
		height: 7px;
		border-right: 1.5px solid currentColor;
		border-bottom: 1.5px solid currentColor;
		transform: rotate(45deg) translateY(-2px);
		transition: transform var(--motion-fast);
	}

	.parser-section details[open] .parser-disclosure::after {
		transform: rotate(225deg) translate(-2px, -2px);
	}

	.parser-content {
		padding: 8px 0 24px;
	}

	.parser-toolbar {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 16px;
		margin-bottom: 10px;
	}

	.parser-toolbar p,
	.parser-loading p,
	.parser-note,
	.parser-error {
		margin: 0;
		color: var(--color-muted);
		font-size: var(--text-micro);
	}

	.parser-note {
		margin-bottom: 10px;
	}

	.parser-json + .parser-note {
		margin-top: 10px;
		margin-bottom: 0;
	}

	.parser-note code {
		font-family: var(--font-mono, ui-monospace, monospace);
	}

	.parser-toolbar button,
	.load-parser-action {
		display: inline-flex;
		min-height: 34px;
		align-items: center;
		justify-content: center;
		padding: 0 11px;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-text);
		background: var(--color-control);
		font-size: var(--text-label);
		font-weight: 650;
		cursor: pointer;
	}

	.parser-toolbar button:hover:not(:disabled),
	.load-parser-action:hover {
		background: var(--color-selected);
	}

	.parser-toolbar button:disabled {
		opacity: 0.55;
		cursor: default;
	}

	.parser-json {
		max-height: min(64vh, 680px);
		overflow: auto;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-md);
		color: var(--color-text);
		background: var(--color-bg);
	}

	.parser-json:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}

	.parser-json pre {
		margin: 0;
		padding: 16px;
		font-family: 'Cascadia Code', 'SFMono-Regular', Consolas, monospace;
		font-size: 11px;
		line-height: 1.55;
		tab-size: 2;
		white-space: pre;
	}

	.parser-loading {
		display: grid;
		gap: 8px;
	}

	.parser-loading span {
		display: block;
		height: 8px;
		border-radius: var(--radius-xs);
		background: var(--color-skeleton);
		animation: parser-pulse 1.2s ease-in-out infinite alternate;
	}

	.parser-loading span:nth-child(1) {
		width: 72%;
	}

	.parser-loading span:nth-child(2) {
		width: 54%;
	}

	.parser-loading span:nth-child(3) {
		width: 63%;
	}

	.parser-error {
		color: var(--color-danger);
	}

	/* Missing state */
	.missing-preview {
		max-width: 420px;
		margin: 12vh auto 0;
		text-align: center;
	}

	.missing-icon {
		display: grid;
		width: 52px;
		height: 52px;
		margin: 0 auto 18px;
		place-items: center;
		border: 1px solid var(--color-border);
		border-radius: var(--radius-lg);
		color: var(--color-muted);
		background: var(--color-panel);
	}

	.missing-preview p {
		margin: 7px 0 0;
		color: var(--color-muted);
		font-size: var(--text-body-sm);
	}

	.missing-preview button {
		margin-top: 20px;
		padding: 0 12px;
	}

	@keyframes style-in {
		from {
			opacity: 0;
			transform: translateY(10px);
		}
		to {
			opacity: 1;
			transform: translateY(0);
		}
	}

	@keyframes parser-pulse {
		to {
			opacity: 0.42;
		}
	}

	/* Responsive */
	@media (max-width: 900px) {
		.tester-controls {
			flex-direction: column;
			align-items: stretch;
			gap: var(--space-sm);
		}

		.control-cluster {
			justify-content: space-between;
			flex-wrap: wrap;
			gap: var(--space-sm);
		}

		.details-grid {
			grid-template-columns: 1fr;
			gap: 24px;
		}

		.glyph-layout {
			grid-template-columns: 1fr;
			gap: 20px;
		}

		.glyph-detail {
			position: static;
			order: -1;
		}

		.glyph-big {
			aspect-ratio: auto;
			min-height: 180px;
		}

		.metric-chart {
			aspect-ratio: auto;
			height: min(72vw, 360px);
		}
	}

	@media (max-width: 600px) {
		.page-inner {
			padding: 18px 16px 40px;
		}

		.tester-controls {
			margin-inline: -16px;
			padding-inline: 16px;
		}

		.heading-row {
			align-items: flex-start;
			flex-direction: column;
			gap: 16px;
		}

		.heading-actions {
			width: 100%;
			justify-content: stretch;
		}

		.sidebar-action {
			flex: 1 1 auto;
			justify-content: center;
		}

		.size-control input[type='range'] {
			width: 100%;
			flex: 1;
		}

		.size-control {
			flex: 1;
		}

		.section-head {
			align-items: flex-start;
			flex-direction: column;
		}

		.character-controls {
			width: 100%;
			justify-content: space-between;
			flex-wrap: wrap;
		}

		.weight-scroller.mini {
			max-width: 55%;
		}

		.glyph-accordion-trigger {
			grid-template-columns: minmax(0, 1fr) auto 14px;
			gap: 10px;
			padding-inline: 8px;
		}

		.glyph-category-copy small {
			display: -webkit-box;
			white-space: normal;
			-webkit-box-orient: vertical;
			-webkit-line-clamp: 2;
			line-clamp: 2;
		}

		.glyph-accordion-panel {
			padding-inline: 0;
		}

		.glyph-batch-actions {
			flex-wrap: wrap;
			padding-inline: 8px;
		}

		.glyph-batch-actions p {
			width: 100%;
		}

		.faces-head,
		.faces-row {
			grid-template-columns: 1fr 56px minmax(76px, auto);
		}

		.face-file {
			display: none;
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.style-row {
			animation: none;
		}

		.family-name,
		.specimen,
		.style-specimen,
		.parser-disclosure::after,
		.glyph-accordion-chevron,
		.glyph-accordion-trigger {
			transition: none;
		}

		.glyph-outline-layer {
			animation: none;
		}

		.glyph-set-switcher button,
		.glyph-view-switcher button,
		.metric-chart svg {
			transition: none;
		}

		.parser-loading span,
		.details-loading span,
		.glyph-coverage-loading span {
			animation: none;
		}
	}
</style>
