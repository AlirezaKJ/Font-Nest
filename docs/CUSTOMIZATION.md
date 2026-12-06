# Customization: design and reasoning

How FontNest lets people restyle, rearrange, rebind and extend the window, and why it is built
this way. `docs/ARCHITECTURE.md` says what is true in the code now and the Invariants in
`CLAUDE.md` are the rules; this file keeps the reasoning and the decisions behind them. The guide
people and their coding agents read is `src-tauri/resources/customize/README.md`, which FontNest
writes into the customization folder on every start.

## The model

Customization comes in two kinds, and neither can touch a font.

- **Data**: themes, layouts, key bindings and specimen templates. JSON files that Rust reads,
  parses into typed shapes and hands to the web view. They change how everything looks and where
  everything sits. They cannot run anything.
- **Sandboxed panels (mods)**: small JavaScript programs that run inside Rust, in a QuickJS runtime
  with no file, network, process or IPC access. A mod describes a panel as a tree of FontNest's
  own components, Rust checks the tree, and the web view draws it. A mod can read the catalogue by
  opaque ID and ask for things (select a family, open a preview, open the import review). It can
  never do them itself.

A fixed floor stays out of reach of both: the origin and protection labels, the install review and
the remove, restore and discard confirmations, the ledger rebuild review, the read-only notice,
the title bar with its window controls, the reset chord and the way to Settings, and readable
text.

## Why mods run in Rust

FontNest draws in a web view and keeps a hard line between that and Rust. There were three places
someone else's code could have run:

| Where mod code runs                                 | What it would take                                                                                                                                                                                                                                                                                                                                                                                 | Verdict    |
| --------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------- |
| In the main web view                                | Mod code could call every Tauri command, because `ensure_trusted_window` checks the window, not the script. That breaks invariants 1, 3 and 5 in practice.                                                                                                                                                                                                                                         | No         |
| In a sandboxed iframe                               | Loosening CSP `frame-src 'none'`, and relying on Tauri to keep IPC out of frames ([CVE-2024-35222](https://advisories.gitlab.com/pkg/cargo/tauri/CVE-2024-35222/) was a bypass; on Windows a same-origin frame can still invoke). The frame could not load `fontnest-preview` fonts (CORS answers the trusted origin only), so a mod could not show a real specimen without loosening invariant 2. | No         |
| In Rust, in an embedded JS engine with no authority | A dependency (`rquickjs`) and a thread. Mods describe UI as data, Rust validates it, and the web view draws it with FontNest's own components.                                                                                                                                                                                                                                                     | **Chosen** |

QuickJS was chosen over `boa_engine` (pure Rust but slower and less used for sandboxing) and
`wasmtime`/`extism` (strongest isolation, but a large binary and a compile step for authors, which
works against writing a mod in a minute). `rquickjs` 0.11 is the newest release that builds under
the crate's Rust 1.85 minimum.

## How it fits together

```
<app data>/customize/            the person's files (themes, layouts, specimens, keys.json, mods)
<app data>/customization-state.json   FontNest's own: active theme and layout, mod approvals
<app data>/mod-data/<mod>.json   each mod's storage
```

- **Reading.** `customize.rs` treats every file as untrusted: links and reparse points are refused,
  sizes are capped, every document is parsed with unknown keys refused. A document that fails keeps
  its last good version in place and gets a `<file>.error` beside it. Approvals live outside the
  folder, so copying a folder in can never approve anything.
- **Watching.** A `notify` watcher on the folder, debounced, re-reads everything and re-runs the
  mod host, then emits `customization-changed`. FontNest's own writes (`.error` files, the guide,
  `examples/`) are ignored.
- **Themes** (`customize_theme.rs`) start from the tokens in `src/routes/layout.css`, parsed at
  runtime so Rust can never drift from what the interface draws. Rust writes the stylesheet from
  typed values; nothing from a file reaches CSS as text. Images (`customize_assets.rs`) are decoded
  in full under size and dimension limits, measured, and served by opaque handle on the
  `fontnest-theme` protocol. Theme fonts go through `local_fonts::validate_and_register_pinned` and
  the preview protocol like any font, pinned so preview eviction never takes the interface font.
- **Layouts** (`customize_layout.rs`) are trees of `row`, `column` and `stack` whose leaves are the
  navigation, the view and mod panels. A layout must keep exactly one view, keep the navigation in a
  row or a stack, and fit the 520 x 432 px content area of the smallest window.
- **Keys** (`customize_keys.rs`) map chords to one `CommandId` registry shared with the palette and
  mods. `ctrl+alt+shift+escape` is reserved for putting the shipped theme, layout and keys back.
- **Specimen templates** (`customize_specimen.rs`) are blocks the preview view sets in the open
  family, by its installed name, as the type tester does.
- **Mods** (`mod_host.rs`, `mod_view.rs`): one thread owns one QuickJS runtime per enabled mod,
  each with a 32 MiB memory cap, a 1 MiB stack cap and an interrupt handler for its time budget
  (500 ms to load, 100 ms to render, 250 ms per event). The loader knows the `fontnest` helpers and
  the mod's own pre-read `.js` files only. A capability not granted is a function that throws. Only
  `on` can produce intents, events must match an action the last render declared, and a request
  is limited to `CommandId::requestable_by_mods`.
- **The web view** (`src/lib/customize/`, `src/lib/components/customize/`) applies the snapshot:
  the theme stylesheet and fonts, the layout through `LayoutNodeView` with snippets for the
  navigation, the view and mod panels, the key bindings, the command palette, and Settings.

## Readability is checked, not hoped for

Every theme is checked before it applies (WCAG 2.2 AA: 4.5:1 for text, 3:1 for status colors and
the focus ring). Text tokens are checked against every surface, composited over everything that
can show through a translucent surface: the ground's color, samples along its gradient, or the
darkest and lightest colors of its image measured at 32 px. Text-bearing regions with an image
need a `tint`. `danger` has to read differently from `accent`. A theme that fails is refused with
the pairs named. Mod colors are different: low contrast in a mod is a warning, because a mod is one
panel the person chose and the fixed surfaces never take its colors.

## Rust rules this design leans on

From the vendored `rust-skills` skill: `serde-deny-unknown-fields` on every document (a typo is an
`.error`, not a no-op); `api-parse-dont-validate`, `serde-try-from-validate` and
`type-newtype-validated` (`Color`, `ColorRef`, `KeyChord` parse once); `type-no-stringly` and
`pat-exhaustive-enum` (`ColorToken`, `Region`, `CommandId`, `Capability`, layout and view nodes are
enums matched without `_`); `serde-enum-representation` (internally tagged nodes);
`num-float-compare` (contrast ratios compared unrounded); `mem-drop-order` (a mod's persistent
values are declared before its context and runtime, so they drop first); `err-custom-type`
(`ReadError`) and `async-bounded-channel` (the watcher queue and the mod job queue are bounded).
Where serde cannot refuse unknown keys (across `flatten` in specimen blocks), the keys are checked
by hand before the typed parse.

## Decisions

Settled with the project owner on 2026-11-27.

1. **Mods are sandboxed.** They run in Rust with only the capabilities they declare and the person
   approved. Trusted mods with the person's full permissions were ruled out; they would need
   invariants 1 and 5 loosened.
2. **Themes get every look option**: translucent colors, gradients, background images, blur,
   shadows, radii, spacing and their own fonts. The contrast floor and the fixed surfaces still
   apply. The title bar stays a fixed surface: it carries the window controls, and its ink is not a
   theme token, so a theme painting it could not be checked.
3. **Mods may use raw hex as well as theme colors**, and light and dark pairs. Low contrast in a mod
   is a warning, not a refusal.

## Not built yet

- **Window blur** (the desktop showing through the window). It needs a transparent window, which
  Tauri sets when the window is created, so it means creating the main window in code and checking
  what transparency costs on Windows. In-window blur (`blur` on a region) works today.
- **Sharing**: importing a theme, layout or mod folder through the file dialog with a capability
  review, and signed packages alongside the signed provider extensions in `docs/Todos.md` §11.
- **Layout resizing by hand**: dragging the boundary between two panels and keeping the size.
- **Timers in mods**: a mod redraws when something it reads changes, never on its own clock.
- **A check command** that loads and renders a mod once from the command line.
