import { describe, expect, it } from 'vitest';

import type { KeyBinding } from '$lib/bindings/KeyBinding';

import { DEFAULT_BINDINGS } from './fallback';
import {
	belongsToTextField,
	chordFromEvent,
	chordLabel,
	commandForChord,
	formatChord,
	splitChord
} from './keys';

const press = (
	key: string,
	modifiers: Partial<Record<'ctrl' | 'alt' | 'shift' | 'meta', boolean>> = {}
) => ({
	key,
	ctrlKey: modifiers.ctrl ?? false,
	altKey: modifiers.alt ?? false,
	shiftKey: modifiers.shift ?? false,
	metaKey: modifiers.meta ?? false
});

describe('key chords', () => {
	// These must match KeyChord::parse in src-tauri/src/customize_keys.rs, or a binding someone
	// writes in keys.json never fires.
	it('spell a press the way Rust normalizes keys.json', () => {
		expect(chordFromEvent(press('/'))).toBe('/');
		expect(chordFromEvent(press('L', { ctrl: true, shift: true }))).toBe('ctrl+shift+l');
		expect(chordFromEvent(press('Escape', { ctrl: true, alt: true, shift: true }))).toBe(
			'ctrl+alt+shift+escape'
		);
		expect(chordFromEvent(press('F12', { meta: true }))).toBe('meta+f12');
		expect(chordFromEvent(press('ArrowUp'))).toBe('arrowup');
		expect(chordFromEvent(press(' '))).toBe('space');
		expect(chordFromEvent(press('+', { ctrl: true }))).toBe('ctrl++');
	});

	it('ignore a modifier pressed on its own', () => {
		expect(chordFromEvent(press('Shift', { shift: true }))).toBeNull();
		expect(chordFromEvent(press('Control', { ctrl: true }))).toBeNull();
	});

	it('split the plus key from its modifiers', () => {
		expect(splitChord('ctrl++')).toEqual({ modifiers: ['ctrl'], key: '+' });
		expect(splitChord('+')).toEqual({ modifiers: [], key: '+' });
		expect(splitChord('ctrl+shift+l')).toEqual({ modifiers: ['ctrl', 'shift'], key: 'l' });
	});

	it('read the way people write them', () => {
		expect(formatChord('ctrl+shift+l')).toBe('Ctrl+Shift+L');
		expect(formatChord('ctrl+alt+shift+escape')).toBe('Ctrl+Alt+Shift+Esc');
		expect(formatChord('ctrl+,')).toBe('Ctrl+,');
		expect(formatChord('arrowup')).toBe('Up');
	});

	it('leave typing to text fields but still run real shortcuts there', () => {
		const field = document.createElement('input');
		expect(belongsToTextField('/', field)).toBe(true);
		expect(belongsToTextField('shift+?', field)).toBe(true);
		expect(belongsToTextField('ctrl+k', field)).toBe(false);
		expect(belongsToTextField('escape', field)).toBe(false);
		expect(belongsToTextField('/', document.createElement('div'))).toBe(false);
	});

	it('find commands and their labels in the bindings', () => {
		const bindings: KeyBinding[] = DEFAULT_BINDINGS;
		expect(commandForChord(bindings, '/')).toBe('library.focusSearch');
		expect(commandForChord(bindings, 'ctrl+alt+shift+escape')).toBe('customize.reset');
		expect(chordLabel(bindings, 'palette.open')).toBe('Ctrl+K');
		expect(chordLabel(bindings, 'fonts.import')).toBeNull();
	});
});
