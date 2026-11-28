import type { CustomizationSnapshot } from '$lib/bindings/CustomizationSnapshot';
import type { KeyBinding } from '$lib/bindings/KeyBinding';
import type { LayoutNode } from '$lib/bindings/LayoutNode';

// What the window uses before Rust answers, and all it has in browser-only development, where
// there is no customization folder. It mirrors the shipped defaults in `customize_keys.rs` and
// `customize_layout.rs`; on the desktop, Rust's snapshot replaces it before the window shows.

const frame = (id: string, weight: number | null = null) => ({
	id,
	size: { px: null, weight },
	min: null,
	max: null,
	style: ''
});

export const STANDARD_LAYOUT_ROOT: LayoutNode = {
	type: 'row',
	gap: 0,
	...frame('root'),
	children: [
		{ type: 'navigation', ...frame('navigation') },
		{ type: 'view', ...frame('view', 1) }
	]
};

const binding = (chord: string, command: KeyBinding['command']): KeyBinding => ({
	chord,
	command,
	custom: false
});

export const DEFAULT_BINDINGS: KeyBinding[] = [
	binding('/', 'library.focusSearch'),
	binding('escape', 'library.clearSearch'),
	binding('ctrl+k', 'palette.open'),
	binding('ctrl+1', 'view.library'),
	binding('ctrl+2', 'view.discover'),
	binding('ctrl+3', 'view.duplicates'),
	binding('ctrl+,', 'view.settings'),
	binding('ctrl+b', 'sidebar.toggle'),
	binding('ctrl+alt+b', 'controls.toggle'),
	binding('ctrl+o', 'fonts.previewFile'),
	binding('ctrl+shift+l', 'layout.next'),
	binding('ctrl+shift+t', 'theme.next'),
	binding('ctrl+shift+d', 'appearance.toggle'),
	binding('ctrl+alt+shift+escape', 'customize.reset')
];

export function fallbackSnapshot(): CustomizationSnapshot {
	return {
		revision: 0,
		available: false,
		readOnly: false,
		themes: [
			{
				id: 'builtin:quiet-ledger',
				name: 'Quiet Ledger',
				description: 'The shipped look.',
				builtin: true,
				coverage: 'both'
			}
		],
		activeTheme: {
			id: 'builtin:quiet-ledger',
			name: 'Quiet Ledger',
			coverage: 'both',
			css: '',
			fonts: [],
			lightColors: {},
			darkColors: {}
		},
		layouts: [
			{
				id: 'builtin:standard',
				name: 'Standard',
				description: 'The navigation rail beside the view.',
				builtin: true
			}
		],
		activeLayout: {
			id: 'builtin:standard',
			name: 'Standard',
			description: null,
			root: STANDARD_LAYOUT_ROOT
		},
		keys: { bindings: DEFAULT_BINDINGS, warnings: [] },
		specimens: [
			{
				id: 'builtin:waterfall',
				name: 'Waterfall',
				description: 'The sample at every size from display to caption.',
				builtin: true,
				blocks: [
					{
						type: 'waterfall',
						sizes: [96, 72, 56, 40, 32, 24, 18, 14, 12],
						text: null,
						weight: null,
						italic: null,
						tracking: null,
						lineHeight: null,
						features: null,
						align: null,
						uppercase: null
					}
				]
			}
		],
		mods: [],
		problems: []
	};
}
