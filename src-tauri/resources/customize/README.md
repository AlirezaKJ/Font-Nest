# Customizing FontNest

<!-- FontNest rewrites this file on every start. Edits here don't stick. -->

This folder is where FontNest's look, layout, keys, specimen templates and mods live, as plain
files. Save a file and the window follows within a second. Nothing here can change your fonts:
themes and layouts are data, and mods run in a sandbox with no access to files, the network or the
rest of the app.

```
themes/<name>.json            a theme
themes/<name>/theme.json      a theme with its own images/ and fonts/ beside it
layouts/<name>.json           how the window is arranged
specimens/<name>.json         a specimen template for the preview view
keys.json                     your key bindings
mods/<name>/mod.json          a mod: its manifest
mods/<name>/main.js           and its code
examples/                     one working example of each (FontNest rewrites these too)
fontnest.d.ts                 types for mod code, for your editor
```

To start, copy something from `examples/` into the folder next to it, or use **Duplicate** in
Settings, then edit the copy.

## When something is wrong

A file that doesn't parse never takes effect. FontNest keeps the last version that worked and
writes the reason to `<file>.error` beside it, and Settings lists every problem.
Fix the file and save; the `.error` file goes away by itself.

**Ctrl+Alt+Shift+Escape** always works and can't be rebound. It switches back to the shipped
theme and layout and sets `keys.json` aside as `keys.json.reset-<time>`. Nothing is deleted.

Every document starts with `"version": 1`. Unknown keys are errors, not silently ignored, so a
typo shows up in the `.error` file instead of doing nothing.

## Themes

A theme starts from the shipped Quiet Ledger look and changes what it names.

```json
{
	"version": 1,
	"name": "My theme",
	"description": "Optional, shown in Settings.",
	"appearance": "both",
	"light": { "colors": {}, "paint": {}, "shadow": {} },
	"dark": { "colors": {}, "paint": {}, "shadow": {} },
	"radius": { "xs": 4, "sm": 6, "md": 8, "lg": 12, "xl": 16, "shell": 22 },
	"spacing": 1,
	"fonts": { "ui": "Inter", "display": "fonts/Display.ttf" }
}
```

- `appearance`: `both`, `light` or `dark`. A dark-only theme keeps the window dark whatever the
  system says.
- `colors`: any of `bg`, `surface`, `panel`, `raised`, `control`, `text`, `muted`, `subtle`,
  `border`, `accent`, `accentHover`, `accentInk`, `selected`, `hover`, `focus`, `success`,
  `warning`, `danger`, `skeleton`, `scrollbarThumb`, `scrollbarThumbHover`,
  `scrollbarThumbActive`, `stickyGlass`, `stickyGlassElevated`, `stickyEdge`, as `#rrggbb` or
  `#rrggbbaa`. Translucent colors are fine.
- `paint`: the regions `ground` (behind everything), `navigation` and `view`. The ground shows
  wherever a region or a surface on it is translucent. Each region takes one of:
    - `"color": "#rrggbbaa"` or a color name such as `"panel"`;
    - `"gradient": { "kind": "linear", "angle": 160, "stops": ["#2a1d16", { "color": "panel", "at": 100 }] }`
      (`kind` can be `radial`, with no angle; 2 to 8 stops);
    - `"image": "images/sky.jpg"` with `"fit"` (`cover`, `contain`, `tile`), `"position"`
      (`center`, `top`, `bottom`, `left`, `right`, `topLeft` and so on) and `"tint"`, a color
      laid over the image. The navigation and the view have text on them, so an image there
      needs a `tint`.

    Any region can also take `"blur": 24`, which blurs whatever shows through it (0 to 64 px).

- `shadow`: `floating` (menus, popovers) and `sticky`, each a list of up to three layers:
  `{ "x": 0, "y": 12, "blur": 32, "spread": 0, "color": "#00000080" }`.
- `radius` in pixels, 0 to 48. `spacing` scales every gap, from 0.75 to 1.5.
- `fonts`: `ui` for the whole interface and `display` for the rare large headings. Either an
  installed family name, or `.ttf`/`.otf` files in the theme's `fonts/` folder (a list, for
  several weights). Geist stays behind your choice, so nothing goes unreadable if a font fails.

Images are PNG, JPEG or WebP, at most 16 MB and 8192 px on a side. Fonts are at most 32 MB, one
face per file.

### Readable text is checked

Before a theme applies, FontNest checks every text color against every surface it can sit on,
including whatever shows through translucent surfaces: the ground's gradient along its length, or
the darkest and lightest parts of its image. Text needs WCAG 2.2 AA (4.5:1); status colors and the
focus ring need 3:1; `danger` has to look different from `accent`. A theme that misses anywhere
is refused, with the failing pairs named in its `.error` file. Translucent surfaces over a busy
image usually need more opacity or a darker tint.

## Layouts

A layout arranges the window below the title bar.

```json
{
	"version": 1,
	"name": "Wide view",
	"root": {
		"type": "row",
		"id": "root",
		"gap": 8,
		"padding": 8,
		"children": [
			{ "type": "navigation", "id": "navigation" },
			{
				"type": "view",
				"id": "view",
				"size": { "weight": 1 },
				"paint": { "radius": 14, "shadow": "floating" }
			},
			{ "type": "mod", "id": "notes", "mod": "family-notes", "size": { "weight": 0.35 } }
		]
	}
}
```

- Node types: `row` and `column` (children side by side or stacked, with `gap` and `padding`),
  `stack` (shows one child at a time, with tabs; `active` picks the first), `navigation` (the
  rail; it sits in a row or a stack), `view` (whatever view is open, exactly once) and `mod`
  (a mod's panel, by folder name).
- Every node needs an `id` (lowercase letters, digits, hyphens) and can take `size`
  (`{ "px": 240 }` or `{ "weight": 2 }`), `min` and `max` in pixels, and `paint`: `color` or
  `gradient`, `border` (`{ "width": 1, "color": "border" }`), `radius`, `shadow` (`floating`,
  `sticky`, `none`) and `blur`.
- The window can be as small as 520 by 432 px below the title bar, and a layout has to work
  there. The navigation needs 56 px, the view 264 px and a mod 176 px. A layout that can't fit
  is refused; use weights rather than fixed widths for anything that can grow.

The shipped layouts, Standard and Focus, dock enabled mods on the side their `mod.json` asks for.
Your own layouts place mods where you put them.

## Keys

```json
{ "version": 1, "bindings": { "ctrl+p": "palette.open", "ctrl+k": null } }
```

A chord is any of `ctrl`, `alt`, `shift` and `meta`, then a key: a letter or symbol, `escape`,
`enter`, `tab`, `space`, `backspace`, `delete`, `arrowup` and the other arrows, `home`, `end`,
`pageup`, `pagedown`, `f1` to `f24`. `null` frees a default binding.

Commands: `palette.open`, `library.focusSearch`, `library.clearSearch`, `view.library`,
`view.discover`, `view.duplicates`, `view.preview`, `view.settings`, `view.whatsNew`,
`catalogue.rescan`, `fonts.import`, `fonts.previewFile`, `selection.togglePinned`,
`sidebar.toggle`, `controls.toggle`, `appearance.toggle`, `theme.next`, `theme.previous`,
`layout.next`, `layout.previous`, `customize.openFolder`, `mods.reload`.

The defaults: `/` search, `escape` clear the search, `ctrl+k` command palette, `ctrl+1` to
`ctrl+3` library, discover and duplicates, `ctrl+,` settings, `ctrl+b` sidebar, `ctrl+alt+b` the
controls panel on the right, `ctrl+o` preview a font file, `ctrl+shift+l` next layout,
`ctrl+shift+t` next theme, `ctrl+shift+d` light or dark.

## Specimen templates

```json
{
	"version": 1,
	"name": "Headline proof",
	"blocks": [
		{ "type": "label", "text": "Display" },
		{ "type": "line", "size": 88, "lineHeight": 1, "tracking": -0.025, "weight": 700 },
		{ "type": "waterfall", "sizes": [72, 48, 32, 24, 16] },
		{ "type": "paragraph", "size": 15, "lineHeight": 1.55, "columns": 2 },
		{ "type": "scale", "base": 16, "ratio": 1.25, "steps": 6 }
	]
}
```

Every block but `label` takes `text` (`{sample}` stands for your specimen text; leave it out to
use the sample alone), `weight`, `italic`, `tracking` (em, -0.2 to 0.5), `lineHeight`, `align`
(`start`, `center`, `end`), `uppercase` and `features` (`{ "ss01": 1, "liga": 0 }`). Templates
are set in whichever family is open in the preview view.

## Mods

A mod is a folder in `mods/` with a `mod.json` and some JavaScript. It draws a panel; the
shipped layouts dock it, your own layouts place it.

```json
{
	"version": 1,
	"name": "Family notes",
	"description": "What it does, shown before you enable it.",
	"author": "You",
	"release": "1.0.0",
	"entry": "main.js",
	"place": "right",
	"capabilities": ["selection.read", "storage"],
	"palette": [{ "title": "Clear every family note", "action": "clear" }]
}
```

A mod never runs until you enable it in Settings, which shows what it asks for. If a
later version asks for more, it runs with what you approved until you approve the rest.

| Capability        | Gives                                                                         |
| ----------------- | ----------------------------------------------------------------------------- |
| `catalogue.read`  | `ctx.catalogue.families(query)`, `.family(id)`, `.stats()`                    |
| `selection.read`  | `ctx.selection.family()`, the family selected in the library                  |
| `selection.write` | `ctx.select(familyId)`                                                        |
| `navigate`        | `ctx.navigate(view)` and `ctx.preview(familyId)`                              |
| `storage`         | `ctx.storage.get(key)`, `.set(key, value)`, `.remove(key)`, `.keys()`, 256 KB |
| `request`         | `ctx.request(command)`, for the commands listed below                         |

Families come as names, styles, weights, formats, origins and opaque ids. A mod never sees file
paths or font bytes. `ctx.request` takes `palette.open`, `library.focusSearch`,
`library.clearSearch`, the `view.*` commands, `catalogue.rescan`, `fonts.import`,
`fonts.previewFile`, `selection.togglePinned`, `sidebar.toggle` and `controls.toggle`. Importing
opens the same review you'd see yourself; nothing is installed until you confirm it there.

```js
import { panel, text, button } from 'fontnest';

export default {
	init(ctx) {
		ctx.state.count = ctx.storage.get('count') ?? 0;
	},
	render(ctx) {
		return panel(
			{ title: 'Counter' },
			text(`Clicked ${ctx.state.count} times`),
			button({ id: 'add', label: 'Add one', onClick: 'add' })
		);
	},
	on(ctx, event) {
		if (event.action === 'add') {
			ctx.state.count += 1;
			ctx.storage.set('count', ctx.state.count);
		}
	}
};
```

- `render(ctx)` returns the panel and runs again whenever the selection, the catalogue, the
  theme or the view changes, and after every event. Keep it quick: it gets 100 ms.
- `on(ctx, event)` runs when someone clicks, toggles or types in one of your controls, or picks
  one of your palette entries. `event` is `{ id, action, kind, value }`. It gets 250 ms.
  `ctx.select`, `ctx.navigate`, `ctx.preview` and `ctx.request` work only here.
- `init(ctx)` runs once when the mod loads.
- `ctx.state` is an object that lasts while the mod is loaded. `ctx.storage` survives restarts.
  `ctx.appearance` is `light` or `dark`; `ctx.view` is the view that's open.
- Imports: `fontnest` and your own files (`./ui.js`). There is no `fetch`, no `setTimeout`,
  no file access and no DOM. Each mod gets 32 MB of memory.

Helpers from `fontnest`: `panel`, `column`, `row`, `list`, `text`, `heading`, `caption`,
`button`, `chip`, `toggle`, `field`, `specimen`, `divider`, `icon`, `spacer`. Children that are
`null`, `false` or `undefined` are skipped, so `condition && node` works. Colors can be theme
names (`"accent"`), hex, or `{ "light": "#…", "dark": "#…" }`. Low-contrast text shows as a
warning in Settings. `fontnest.d.ts` in this folder has every option.

Save any file in the mod's folder and it reloads. A save that doesn't load leaves the last
working version running and the reason in Settings.

## What stays fixed

No theme, layout, key or mod can hide or restyle the labels that say whether a font is a system
font, protected, installed by FontNest, a duplicate or a conflict; the install review; the
remove, restore and discard confirmations; the review FontNest shows before it rebuilds a damaged
font ledger; the read-only notice; the window controls; the reset chord; or the way to Settings.
