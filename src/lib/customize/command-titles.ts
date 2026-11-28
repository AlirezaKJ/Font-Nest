import type { CommandId } from '$lib/bindings/CommandId';

export type CommandGroup = 'Go to' | 'Fonts' | 'Window' | 'Customize';

/** How each command reads in the command palette and in Settings. */
export const COMMANDS: Record<CommandId, { title: string; group: CommandGroup }> = {
	'palette.open': { title: 'Open the command palette', group: 'Window' },
	'library.focusSearch': { title: 'Search the library', group: 'Go to' },
	'library.clearSearch': { title: 'Clear the library search', group: 'Go to' },
	'view.library': { title: 'Library', group: 'Go to' },
	'view.discover': { title: 'Discover', group: 'Go to' },
	'view.duplicates': { title: 'Duplicates', group: 'Go to' },
	'view.preview': { title: 'Preview the selected family', group: 'Go to' },
	'view.settings': { title: 'Settings', group: 'Go to' },
	'view.whatsNew': { title: 'What’s new', group: 'Go to' },
	'catalogue.rescan': { title: 'Scan installed fonts again', group: 'Fonts' },
	'fonts.import': { title: 'Import font files…', group: 'Fonts' },
	'fonts.previewFile': { title: 'Preview a font file…', group: 'Fonts' },
	'selection.togglePinned': { title: 'Pin or unpin the selected family', group: 'Fonts' },
	'sidebar.toggle': { title: 'Show or hide the sidebar labels', group: 'Window' },
	'controls.toggle': { title: 'Show or hide the controls panel', group: 'Window' },
	'appearance.toggle': { title: 'Switch between light and dark', group: 'Window' },
	'theme.next': { title: 'Next theme', group: 'Customize' },
	'theme.previous': { title: 'Previous theme', group: 'Customize' },
	'layout.next': { title: 'Next layout', group: 'Customize' },
	'layout.previous': { title: 'Previous layout', group: 'Customize' },
	'customize.openFolder': { title: 'Open the customization folder', group: 'Customize' },
	'customize.reset': { title: 'Put the shipped theme, layout and keys back', group: 'Customize' },
	'mods.reload': { title: 'Reload themes, layouts and mods', group: 'Customize' }
};
