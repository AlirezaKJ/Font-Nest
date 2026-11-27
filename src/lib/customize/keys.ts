import type { CommandId } from '$lib/bindings/CommandId';
import type { KeyBinding } from '$lib/bindings/KeyBinding';

const NAMED_KEYS: Record<string, string> = {
	Escape: 'escape',
	Esc: 'escape',
	Enter: 'enter',
	Tab: 'tab',
	' ': 'space',
	Spacebar: 'space',
	Backspace: 'backspace',
	Delete: 'delete',
	ArrowUp: 'arrowup',
	ArrowDown: 'arrowdown',
	ArrowLeft: 'arrowleft',
	ArrowRight: 'arrowright',
	Home: 'home',
	End: 'end',
	PageUp: 'pageup',
	PageDown: 'pagedown',
	Insert: 'insert'
};

const MODIFIER_KEYS = new Set(['Shift', 'Control', 'Alt', 'Meta', 'AltGraph', 'CapsLock', 'OS']);

/**
 * The chord a key press spells, normalized exactly the way Rust normalizes `keys.json`:
 * modifiers in the order ctrl, alt, shift, meta, then the key in lowercase. Returns `null` for
 * a press of a modifier on its own.
 */
export function chordFromEvent(
	event: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'metaKey'>
): string | null {
	if (MODIFIER_KEYS.has(event.key) || event.key === 'Unidentified' || event.key === 'Dead') {
		return null;
	}
	let key = NAMED_KEYS[event.key];
	if (!key) {
		const functionKey = /^F([1-9]|1[0-9]|2[0-4])$/.exec(event.key);
		if (functionKey) key = `f${functionKey[1]}`;
		else if ([...event.key].length === 1) key = event.key.toLowerCase();
		else return null;
	}
	const modifiers = [
		event.ctrlKey ? 'ctrl' : '',
		event.altKey ? 'alt' : '',
		event.shiftKey ? 'shift' : '',
		event.metaKey ? 'meta' : ''
	].filter(Boolean);
	return [...modifiers, key].join('+');
}

/** Splits a normalized chord into its modifiers and its key; `ctrl++` is ctrl and plus. */
export function splitChord(chord: string): { modifiers: string[]; key: string } {
	const prefix = /^(?:(?:ctrl|alt|shift|meta)\+)*/.exec(chord)?.[0] ?? '';
	const key = chord.slice(prefix.length);
	if (!key) {
		// The whole chord was modifiers followed by `+`: the last `+` is the key.
		const modifiers = prefix.split('+').filter(Boolean);
		return { modifiers, key: '+' };
	}
	return { modifiers: prefix.split('+').filter(Boolean), key };
}

/** Whether a press inside a text field should stay with the field rather than run a command. */
export function belongsToTextField(chord: string, target: EventTarget | null): boolean {
	const element = target as HTMLElement | null;
	const editing =
		element?.matches?.(
			'input, textarea, select, [contenteditable="true"], [contenteditable=""]'
		) ?? false;
	if (!editing || chord === 'escape') return false;
	// A chord with ctrl, alt or meta is a command even while typing; anything else is text.
	return !splitChord(chord).modifiers.some((modifier) => modifier !== 'shift');
}

export function commandForChord(bindings: KeyBinding[], chord: string): CommandId | null {
	return bindings.find((binding) => binding.chord === chord)?.command ?? null;
}

/** The first chord bound to a command, written the way people read it: `Ctrl+Shift+L`. */
export function chordLabel(bindings: KeyBinding[], command: CommandId): string | null {
	const chord = bindings.find((binding) => binding.command === command)?.chord;
	return chord ? formatChord(chord) : null;
}

export function formatChord(chord: string): string {
	const { modifiers, key } = splitChord(chord);
	const names: Record<string, string> = {
		ctrl: 'Ctrl',
		alt: 'Alt',
		shift: 'Shift',
		meta: 'Meta'
	};
	const keyName =
		key === 'escape'
			? 'Esc'
			: key.startsWith('arrow')
				? key.slice('arrow'.length).replace(/^./, (first) => first.toUpperCase())
				: key.length === 1
					? key.toUpperCase()
					: key.replace(/^./, (first) => first.toUpperCase());
	return [...modifiers.map((modifier) => names[modifier] ?? modifier), keyName].join('+');
}
