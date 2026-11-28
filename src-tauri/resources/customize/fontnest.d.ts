// Types for FontNest mods. FontNest rewrites this file on every start.
//
// In a mod's main.js, add this line above `export default` to get completion in most editors:
//   /** @type {import('fontnest').Mod} */

declare module 'fontnest' {
	/** A theme color name, `#rrggbb`, `#rrggbbaa`, or a color for each appearance. */
	export type Color =
		| ThemeColor
		| `#${string}`
		| { light: ThemeColor | `#${string}`; dark: ThemeColor | `#${string}` };

	export type ThemeColor =
		| 'bg'
		| 'surface'
		| 'panel'
		| 'raised'
		| 'control'
		| 'text'
		| 'muted'
		| 'subtle'
		| 'border'
		| 'accent'
		| 'accentHover'
		| 'accentInk'
		| 'selected'
		| 'hover'
		| 'focus'
		| 'success'
		| 'warning'
		| 'danger';

	export type IconName =
		| 'alert'
		| 'bookmark'
		| 'check'
		| 'chevron'
		| 'close'
		| 'copy'
		| 'cut'
		| 'duplicates'
		| 'filter'
		| 'folder'
		| 'font'
		| 'library'
		| 'maximize'
		| 'minimize'
		| 'moon'
		| 'monitor'
		| 'more'
		| 'paste'
		| 'plus'
		| 'refresh'
		| 'restore'
		| 'search'
		| 'select-all'
		| 'settings'
		| 'sidebar'
		| 'sparkle'
		| 'sun'
		| 'upload';

	export type Alignment = 'start' | 'center' | 'end' | 'stretch' | 'between';

	export interface BoxProps {
		/** Pixels between children, 0 to 64. */
		gap?: number;
		/** Pixels inside the edge, 0 to 64. */
		padding?: number;
		/** Corner radius in pixels, 0 to 32. */
		radius?: number;
		background?: Color;
		border?: Color;
		align?: Alignment;
		justify?: Alignment;
	}

	/** Anything a container accepts as a child. `null`, `false` and `undefined` are skipped. */
	export type Child = Node | string | number | null | false | undefined | Child[];

	export type Node =
		| ({ type: 'panel'; title?: string; subtitle?: string; children?: Node[] } & BoxProps)
		| ({ type: 'column'; children?: Node[] } & BoxProps)
		| ({
				type: 'row';
				id?: string;
				onClick?: string;
				selected?: boolean;
				children?: Node[];
		  } & BoxProps)
		| { type: 'list'; label?: string; children?: Node[] }
		| TextNode
		| ButtonNode
		| { type: 'chip'; id?: string; label: string; onClick?: string; selected?: boolean }
		| { type: 'toggle'; id: string; label: string; checked: boolean; onChange: string }
		| FieldNode
		| SpecimenNode
		| { type: 'divider' }
		| { type: 'icon'; name: IconName; size?: number; color?: Color }
		| { type: 'spacer'; size?: number }
		| string;

	export interface TextNode {
		type: 'text';
		text: string;
		size?: 'micro' | 'label' | 'body' | 'title' | 'heading';
		/** 100 to 900. */
		weight?: number;
		color?: Color;
		mono?: boolean;
		truncate?: boolean;
	}

	export interface ButtonNode {
		type: 'button';
		/** Unique among the panel's controls. */
		id: string;
		label: string;
		/** The `action` your `on` handler receives. */
		onClick: string;
		variant?: 'primary' | 'secondary' | 'ghost';
		icon?: IconName;
		disabled?: boolean;
	}

	export interface FieldNode {
		type: 'field';
		id: string;
		label: string;
		value: string;
		placeholder?: string;
		onInput?: string;
		onSubmit?: string;
		multiline?: boolean;
	}

	/** Sets text in an installed family, by the id `ctx.catalogue` gives you. */
	export interface SpecimenNode {
		type: 'specimen';
		family: string;
		text?: string;
		/** Pixels, 8 to 200. */
		size?: number;
		weight?: number;
		italic?: boolean;
	}

	type Props<T> = Omit<T, 'type' | 'children'>;

	export function panel(
		props?: Props<Extract<Node, { type: 'panel' }>>,
		...children: Child[]
	): Node;
	export function panel(...children: Child[]): Node;
	export function column(
		props?: Props<Extract<Node, { type: 'column' }>>,
		...children: Child[]
	): Node;
	export function column(...children: Child[]): Node;
	export function row(props?: Props<Extract<Node, { type: 'row' }>>, ...children: Child[]): Node;
	export function row(...children: Child[]): Node;
	export function list(props?: { label?: string }, ...children: Child[]): Node;
	export function list(...children: Child[]): Node;
	export function text(text: string | number): Node;
	export function text(props: Props<Omit<TextNode, 'text'>>, text: string | number): Node;
	export function heading(text: string): Node;
	export function caption(text: string): Node;
	export function button(props: Props<ButtonNode>): Node;
	export function button(props: Props<Omit<ButtonNode, 'label'>>, label: string): Node;
	export function chip(label: string): Node;
	export function chip(props: Props<Extract<Node, { type: 'chip' }>>, label?: string): Node;
	export function toggle(props: Props<Extract<Node, { type: 'toggle' }>>): Node;
	export function field(props: Props<FieldNode>): Node;
	export function specimen(props: Props<SpecimenNode>): Node;
	export function divider(): Node;
	export function icon(name: IconName, props?: { size?: number; color?: Color }): Node;
	export function spacer(size?: number): Node;

	export type Origin = 'systemDefault' | 'machineInstalled' | 'userInstalled' | 'unknown';

	export interface Face {
		id: string;
		styleName: string;
		weight: number;
		style: string;
		origin: Origin;
		variable: boolean;
	}

	export interface Family {
		id: string;
		name: string;
		faceCount: number;
		styles: string[];
		weights: number[];
		formats: string[];
		origins: Origin[];
		monospaced: boolean;
		variable: boolean;
		hasConflict: boolean;
		faces: Face[];
	}

	export interface FamilyQuery {
		/** Matches part of the family name, ignoring case. */
		query?: string;
		origin?: Origin;
		variable?: boolean;
		monospaced?: boolean;
		conflicts?: boolean;
		/** At most 500; 100 when left out. */
		limit?: number;
		offset?: number;
	}

	export type View = 'library' | 'discover' | 'duplicates' | 'preview' | 'settings' | 'whatsNew';

	export type RequestableCommand =
		| 'palette.open'
		| 'library.focusSearch'
		| 'library.clearSearch'
		| 'view.library'
		| 'view.discover'
		| 'view.duplicates'
		| 'view.preview'
		| 'view.settings'
		| 'view.whatsNew'
		| 'catalogue.rescan'
		| 'fonts.import'
		| 'fonts.previewFile'
		| 'selection.togglePinned'
		| 'sidebar.toggle'
		| 'controls.toggle';

	export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

	export interface Ctx {
		/** Lasts while the mod is loaded. It holds any value, so it is typed loosely on purpose. */
		// eslint-disable-next-line @typescript-eslint/no-explicit-any
		state: Record<string, any>;
		appearance: 'light' | 'dark';
		view: View;
		/** Needs `catalogue.read`. */
		catalogue: {
			families(query?: FamilyQuery): Family[];
			family(id: string): Family | null;
			stats(): { families: number; faces: number; conflicts: number };
		};
		/** Needs `selection.read`. */
		selection: { family(): Family | null };
		/** Needs `selection.write`. Only from `on`. */
		select(familyId: string): void;
		/** Needs `navigate`. Only from `on`. */
		navigate(view: View): void;
		/** Needs `navigate`. Only from `on`. */
		preview(familyId: string): void;
		/** Needs `request`. Only from `on`. */
		request(command: RequestableCommand): void;
		/** Needs `storage`. Writes only from `init` and `on`; 256 KB in all. */
		storage: {
			get(key: string): Json | null;
			set(key: string, value: Json): void;
			remove(key: string): void;
			keys(): string[];
		};
	}

	export interface ModEvent {
		/** The control's id, or an empty string for a palette entry. */
		id: string;
		action: string;
		kind: 'click' | 'change' | 'input' | 'submit' | 'palette';
		/** A toggle's new state, or a field's text. */
		value: boolean | string | null;
	}

	export interface Mod {
		init?(ctx: Ctx): void;
		render(ctx: Ctx): Node;
		on?(ctx: Ctx, event: ModEvent): void;
	}
}
