import type { ResolvedTheme } from '$lib/bindings/ResolvedTheme';

const STYLE_ID = 'fontnest-theme';

// Faces a theme draws the interface in, keyed by family, url, weight and style. Theme fonts
// share one family across several files (a regular and a bold, say), which is why they are kept
// here rather than with the one-face-per-family preview helper.
const themeFaces = new Map<string, FontFace>();

const faceKey = (face: ResolvedTheme['fonts'][number]) =>
	`${face.family}|${face.url}|${face.weight}|${face.style}`;

/**
 * Applies a theme Rust resolved. The stylesheet was generated in Rust from typed values, so it
 * goes in as text; the fonts it names were validated in Rust and load from the preview protocol.
 * Applying the shipped theme removes both.
 */
export async function applyTheme(theme: ResolvedTheme): Promise<void> {
	let style = document.getElementById(STYLE_ID) as HTMLStyleElement | null;
	if (!theme.css) {
		style?.remove();
	} else {
		if (!style) {
			style = document.createElement('style');
			style.id = STYLE_ID;
			document.head.append(style);
		}
		if (style.textContent !== theme.css) style.textContent = theme.css;
	}

	const wanted = new Map(theme.fonts.map((face) => [faceKey(face), face]));
	for (const [key, face] of themeFaces) {
		if (!wanted.has(key)) {
			document.fonts.delete(face);
			themeFaces.delete(key);
		}
	}
	const loads: Promise<unknown>[] = [];
	for (const [key, face] of wanted) {
		if (themeFaces.has(key)) continue;
		const loaded = new FontFace(face.family, `url("${face.url}")`, {
			weight: face.weight,
			style: face.style,
			display: 'block'
		});
		themeFaces.set(key, loaded);
		document.fonts.add(loaded);
		loads.push(loaded.load().catch(() => undefined));
	}
	await Promise.all(loads);
}
