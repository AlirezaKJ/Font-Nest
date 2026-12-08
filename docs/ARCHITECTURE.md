# How FontNest works

This is the current state of the system: where state lives, how data moves between Rust and the
web view, where the trust boundaries are, and which module owns what. It is not a roadmap
(`docs/Todos.md`) or a history (commit messages). The hard rules are the **Invariants** list in
`CLAUDE.md`; this file explains them.

Keep it current. If you change something fundamental, update this file and the Invariants list in
the same change (see `CLAUDE.md`). If you find it disagreeing with the code, fix whichever is
wrong.

Last checked against the code: 2026-12-08 for managed fonts on Windows and Linux (install, import,
removal, read-only mode, the platform adapter), for the CSP, and for application updates and the
release builds, 2026-12-07 for Discover, the
inspector and saved previews, 2026-12-06 for the ledger, its saved copies, rebuilding it and
startup recovery, 2026-11-30 for the catalogue scan, 2026-11-27 for the rest (v0.1.5, with
customization).

## The shape

Two halves with one boundary between them:

- **Rust (`src-tauri/src/`)** owns everything trusted: the filesystem, the SQLite ledger, font
  parsing, putting a font where the operating system looks for it (registration on Windows, the
  font folder on Linux), the network, and the rules about what may be installed or removed.
- **The web view (`src/`)** is a SvelteKit SPA that presents and asks. It has no filesystem or
  network access of its own. It talks to Rust only through Tauri commands, and it gets font bytes
  only through the `fontnest-preview` protocol.

### IPC

- Commands are implemented in `commands.rs` and registered in `lib.rs` (`generate_handler!`).
  Every one has a typed wrapper in `src/lib/tauri/commands.ts`. Components call the wrapper, never
  `invoke` directly.
- DTOs are Rust types with `#[ts(export)]` in `dto.rs`, `local_import.rs` and `preferences.rs`.
  `pnpm typegen` writes them to `src/lib/bindings/`, which is generated and never hand-edited.
  `CommandError` is not exported; the frontend sees its serialized shape.
- Blocking work (scans, parsing, file IO, SQLite) runs in `tauri::async_runtime::spawn_blocking`
  so the command thread stays free.
- Streaming uses `tauri::ipc::Channel`: parser JSON export (`FontParserJsonEvent`) and update
  download progress (`AppUpdateEvent`).
- One app event goes from Rust to the web view: `customization-changed`, after the customization
  folder or a mod changed on disk. It carries nothing; the web view asks for a new snapshot.
- App commands need no capability entry (`build.rs` declares no allowlist). Plugin permissions
  live in `src-tauri/capabilities/default.json` and are kept to the window controls, event
  listen/unlisten, and the open dialog. There is no shell permission.

### Adding a command

1. Implement it in `commands.rs`. Start with `ensure_trusted_window(&window)?`, then validate
   every argument (`validate_face_id`, `validate_artifact_id`, `validate_export_id`,
   `validate_glyph_selection`, `google_fonts::is_safe_id`, `google_fonts::is_valid_page_request`,
   `preferences::session_is_within_bounds`, and so on).
   If it mutates managed fonts, call `ManagedStorage::ensure_writable()` next and do the work
   through `run_managed_operation`, which waits for the command's turn (see One operation at a
   time). The test `every_command_that_changes_managed_fonts_waits_for_its_turn` lists the commands
   that do. A command that cannot otherwise fail still returns `Result` so the window check can
   refuse it. `rebuild_ledger` is the one command that writes the ledger without that gate: it
   exists for a session that is not writable (see Rebuilding a damaged ledger).
2. Register it in `lib.rs`. The test `every_command_checks_its_window_before_anything_else` in
   `commands.rs` reads both files: it fails for a command whose first statement is not the window
   check, and for a registered command it cannot find in `commands.rs`.
3. Add the typed wrapper in `src/lib/tauri/commands.ts`.
4. If it introduces a DTO, export it with ts-rs and run `pnpm typegen`.

## Trust boundary

### What the web view is allowed to do

The CSP in `tauri.conf.json` (checked by `src/lib/tauri-config.spec.ts`):

- `connect-src` is IPC only. The web view cannot fetch anything from the network. The remote
  changelog is fetched by Rust (`fetch_remote_changelog`) for that reason.
- `font-src` is `'self'` (the bundled interface fonts in `static/fonts/`) plus the preview
  protocol. `data:` is deliberately absent so a font sent as text cannot render.
- `img-src` adds the theme image protocol, and nothing else for customization. There is no
  `script-src`, so nothing from the customization folder can run in the web view.
- Each of the two protocols is listed in both of its spellings, because a custom protocol's address
  depends on the web view: `http://fontnest-preview.localhost` and `http://fontnest-theme.localhost`
  on Windows, `fontnest-preview:` and `fontnest-theme:` on Linux and macOS. Tauri does not turn one
  into the other, and with only the Windows spelling every preview on Linux was blocked and drawn
  in a fallback font. Both spellings reach the same handler, so neither admits anything the other
  does not.
- `object-src`, `frame-src` are `'none'`; `freezePrototype` is on.
- The web view opens no web page. The one page FontNest opens in the browser is the release page,
  through `open_release_page`, whose address is a constant in `app_update.rs` and which refuses
  in any copy that was not installed from a `.deb` or `.rpm`.

### Which windows are trusted

`ensure_trusted_window` checks the calling window's URL with `is_trusted_app_origin`: it must be
`tauri://localhost` or `http(s)://tauri.localhost`, or, in debug builds only, the exact origin of
the configured dev server. The dev URL is read from the running config because `pnpm desktop`
picks a free port at launch. Release builds never trust a dev origin.

### What crosses the boundary

The web view names things by opaque ID, never by path:

| ID                         | Shape / source                                   | Resolved by                           |
| -------------------------- | ------------------------------------------------ | ------------------------------------- |
| `face:<32 hex>`            | `font_identity.rs`                               | the in-memory catalogue only          |
| `family:<32 hex>`          | `font_identity.rs`                               | the in-memory catalogue only          |
| Google family/artifact IDs | must pass `is_safe_id` and exist in the manifest | the bundled manifest                  |
| Managed record IDs         | `<provider>:<artifact>`, `is_installation_id`    | a lookup in the ledger                |
| `copy:<32 hex>`            | `QuarantinedFont::copy_id`, a path digest        | compared to the row's own             |
| `rebuild:<32 hex>`         | `ledger_rebuild::is_plan_id`, a digest of a plan | compared to the plan worked out again |
| Export IDs                 | alphanumeric or `-`, at most 64 chars            | never touch the filesystem            |

A Google family ID is `gf:<slug>` and an artifact ID is `gf:<slug>:<12 hex>`. The inspector names
a file that is not installed by its artifact ID, in the place an installed face's `face:` ID would
go, and Rust answers with the artifact ID standing where the face ID would. A saved preview holds a
family ID of either kind; the frontend tells them apart by shape (`isDiscoverFamilyId` in
`src/lib/discover/family-ids.ts`, the characters and length `is_safe_id` accepts, with no second
colon), and Rust checks each one again when a command names it.

Paths cross in exactly these places:

- **In**, from a file dialog the person used: `validate_font_file` (preview a picked file),
  `preflight_font_import` and `import_font_files`. Rust treats them as a question, not an
  authority: it re-reads the file, caps the size, and re-parses. Import re-reviews every file at
  import time, so a file that changed after review is refused.
- **Out**: `font_face_file_path`, used only by the Copy file path action. Catalogue summaries carry
  a sanitized file name, not a path. `reveal_font_face_file` resolves the path inside Rust and
  never returns it. Import review results echo back the `sourcePath` the person chose.

## Font bytes to the screen

Every route ends in the same place: validated bytes in `local_fonts::PreviewStore`, a handle, and
a URL on the `fontnest-preview` protocol (`http://fontnest-preview.localhost/<handle>` on Windows,
`fontnest-preview://localhost/<handle>` elsewhere).

| Source            | Command                       | Before registration                                                                                                                       |
| ----------------- | ----------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| Installed face    | `preview_font_face(faceId)`   | path resolved from the catalogue, 64 MiB cap, a face in a collection rebuilt as a standalone SFNT, then `validate_and_register`           |
| Picked local file | `validate_font_file(path)`    | must be a file, 64 MiB cap, then `validate_and_register`                                                                                  |
| Google preview    | `prepare_google_font_preview` | artifact must be in the manifest; bytes from cache or download must match its size and Git blob hash; then `font_platform::validate_font` |

A font that is not installed is also read in the backend, for the inspector. The bytes never
cross: only what the parser read does, in the shapes an installed face answers with.

| Command                                      | Reads                                                         |
| -------------------------------------------- | ------------------------------------------------------------- |
| `inspect_google_font_face(artifactId)`       | metrics, names, axes and character coverage                   |
| `inspect_google_font_glyph_outline(request)` | one glyph's outline at the axis values asked for              |
| `export_google_font_parser_json(request)`    | the bounded parser snapshot, streamed and cancellable as ever |

All three get their bytes from `google_fonts::artifact_bytes`, which is the read
`prepare_google_font_preview` makes (`held_artifact`): the artifact must be in the manifest, and
the bytes come from the preview store if it holds them under the artifact's Git blob digest, else
from the cache or a download that matched the manifest's size and digest and then parsed. An entry
is registered under that digest only after that check, so finding one needs no second
verification, and what the inspector reports is about the file the web view is drawing.

- `validate_and_register` rejects a whole collection if any face fails: every face must parse,
  have glyphs, and carry family and PostScript names.
- `serve_preview_bytes` (`lib.rs`) answers 404 to any handle that is not 40 hex chars or is
  unknown, sends `Cache-Control: no-store`, and grants CORS only to a trusted origin.
- The store holds at most 24 entries / 192 MiB and evicts the oldest. Fonts a theme draws the
  interface in are registered with `validate_and_register_pinned`; eviction skips them until
  `unpin_except` lets them go when the theme changes. Google previews are keyed by
  their Git blob digest, so asking twice reuses the same entry, and `PreviewStore::keyed` hands the
  backend the bytes held under a digest (reading an entry refreshes it, so a font being inspected
  glyph by glyph is not the next one evicted).
- Each registration gets a synthetic family name (`FontNestPreview-<hex>` for local and installed,
  `FontNestRemote<hex>` for Google). Face-exact surfaces (glyphs, character grid, metrics) render
  under that name so the OS can never pick a duplicate installed family or fall back to a system
  font. For an installed family the type tester and weight rows use the installed family name on
  purpose, because they compare cuts across a family. A variable installed family is the
  exception: its tester draws through the loaded file, the only way its axes interpolate.
- A Discover family has no installed name to draw by, so every surface of its inspector is drawn
  from its own files: the tester, the title, the weight rows and specimen templates as well as the
  face-exact ones. `FaceFonts` (`src/lib/inspector/face-fonts.svelte.ts`) loads each file under
  the synthetic name Rust returned for it, three at a time, and only when a part of the page is
  about to draw it; nothing is fetched for a saved tab until it is opened. For a static family the
  tester picks the upright file nearest the chosen weight (`nearestFace`), and a variable family
  draws through its one file. Either way it draws with `font-synthesis: none`, so the web view
  cannot fake a bold or an italic the family does not ship, and a surface whose file has not
  arrived is held back rather than shown in a fallback font. Closing the page releases every face
  it loaded. The browser dev build has no files to load and draws by name.
- On the frontend, `src/lib/fonts/local-fonts.ts` reference-counts `FontFace` objects and removes
  them when the last holder lets go. `session-fonts.ts` registers newly installed Google fonts
  under their real family name for the current session, so Library shows them without a restart.

## Installed-font catalogue

- `catalogue.rs` scans with fontdb `load_system_fonts()` in `spawn_blocking` and groups faces into
  families. The result replaces `CatalogueState` (a `Mutex<Option<FontCatalogueStore>>`) in memory.
  The catalogue is rebuilt on every scan and not persisted yet.
- One scan runs at a time (`CatalogueScans`, a `SingleFlight` in `commands.rs`). A
  `scan_installed_fonts` that arrives while a scan is running gets that scan's result instead of
  starting another; one that arrives after it finished starts a new scan. `run_managed_operation`
  expires the running scan when an operation ends: whoever is already waiting still gets its
  result, and the next request gets one scan that starts after it, shared by everyone who asks
  meanwhile. So a rescan asked for because of an operation never returns the catalogue from before
  it. Changes made outside FontNest during a scan are still only seen by the next one.
- `font_identity.rs` decides when two fonts are the same font. A face is its file identity (volume
  serial plus file index on Windows, device plus inode elsewhere) plus its face index plus its
  PostScript name, so a rename keeps the ID and a byte-identical copy elsewhere does not share it.
  A family is its name normalized for case and whitespace. IDs are the first 128 bits of a
  versioned SHA-256, so they leak neither paths nor names. The scan records them in the ledger's
  `font_identities` table, except in read-only mode.
- `font_origin.rs` classifies origin from the path plus a list of families Windows ships. There is
  no "managed" origin: whether FontNest installed something comes from the ledger.
- `font_variations.rs` detects variable faces cheaply from the `fvar` table entry.
- `font_inspection.rs` produces metrics, glyph outlines, and the parser JSON export. The export is
  bounded: over 4 MiB it is rebuilt without per-glyph and per-codepoint arrays rather than cut, and
  at most 8 exports run at once, each cancellable. It reads bytes and a face index and knows
  nothing about where they came from, so the same code answers for an installed face and for a
  verified Google Fonts file (see Font bytes to the screen).

## Managed fonts: install, remove, restore

### Scope

Windows and Linux, current user only. A font file is named `FontNest-<12 hex>-<stem>.<ttf|otf>`
on both, and everything from the journal to the ownership proof is the same code. What differs is
where the file goes and how other programs learn of it, and all of that is in `font_platform.rs`:

- **Windows.** Files go to `<LocalAppData>\Microsoft\Windows\Fonts` and are registered under
  `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Fonts`. `<LocalAppData>` is the account's
  known folder (`FOLDERID_LocalAppData`), asked of the shell by `font_platform::known_folder`,
  never the `LOCALAPPDATA` variable: whatever starts FontNest can set that to anything. The
  machine font directory that imports refuse to copy from is `FOLDERID_Fonts` the same way, not
  `%SystemRoot%\Fonts`.
- **Linux.** Files go to `FontNest/` inside the per-user font folder: `$XDG_DATA_HOME/fonts` when
  that variable is an absolute path, `~/.local/share/fonts` otherwise (`linux_font_directory`).
  There is no registry and nothing to register. fontconfig reads the folders inside a font folder,
  so a font is in service when its file is in that folder and out of service when it is not. A
  folder of FontNest's own keeps its files apart from fonts the person or another program put
  beside them. The environment is trusted no further than on Windows: the startup check below
  refuses a folder that does not classify as a per-user font folder by its own path.
- **Anywhere else** (macOS) the `font_platform.rs` functions return `UnsupportedPlatform`, so
  nothing installs or removes, and `managed_storage_status` says so (`platform: "unsupported"`).

`managed_storage_status` carries which of the three this build is (`FontPlatform` in `dto.rs`).
The web view keeps it in `lib/fonts/platform.svelte.ts` and takes every sentence that depends on
it from `lib/fonts/platform.ts`, where each is written out whole for each system: a person on
Linux is never told a font was registered for their Windows account. Discover offers no Install
where the build is `unsupported`.

### The ledger

- `<app data>/fontnest.sqlite3`, owned by `managed_installations.rs`. WAL, `synchronous = FULL`,
  foreign keys on, a 5-second busy timeout. Every connection makes its transactions `IMMEDIATE`
  (the write lock is taken at `BEGIN`): `SQLite` never waits to turn a read into a write, so a
  transaction that reads first, like a scan's identity lookup, would fail at once whenever
  another writer had the ledger.
- Tables: `managed_installations` (what FontNest owns), `managed_operations` and
  `managed_operation_steps` (the journal), `quarantined_fonts`, `font_identities`.
- Migrations are the numbered `MIGRATIONS` list stamped into `PRAGMA user_version`, forward only,
  each in its own transaction. `SCHEMA_VERSION` must equal the migration count (a test checks).
  A ledger from a newer build is `SchemaTooNew` and left untouched.
- Every launch checks the file before working from it (`initialize`): `PRAGMA integrity_check`
  and `PRAGMA foreign_key_check` before migrating, and after migrating that every table and column
  this build reads is there (`EXPECTED_SHAPE`, which a test holds to what the migrations build).
  A ledger that fails any of these is `LedgerError::Damaged`, and so is one that turns out to hold
  a value of the wrong kind wherever it is read later. Trouble reaching the file (busy, I/O) is
  `Unavailable` instead: trying again can fix that, and never damage. FontNest never changes or
  deletes a damaged ledger and acts on nothing in it. It stays where it is until the person
  confirms a rebuild, which moves it aside untouched (see Rebuilding a damaged ledger).
- The ledger is a claim, not a proof. Anyone can edit the file, so nothing that removes a font
  trusts a path stored in it (see Removal).

### Writer lock and read-only mode

At startup `ManagedStorage::initialize` (`managed_storage.rs`) decides whether this session may
change managed fonts. It runs four checks in order (`Session::start`, then `Session::open` once
the lock is held), and the first that fails makes the whole session read-only with that reason:

1. Take `<app data>/fontnest.lock`: a handle opened for exclusive access on Windows, an exclusive
   `flock` on Linux (through `rustix`, because `File::try_lock` needs a newer compiler than
   `rust-version` allows). Both go when the process ends, however it ends. `Locked` when another
   FontNest has it. A read-only session holds no lock.
2. Verify and migrate the ledger (see The ledger). `SchemaTooNew`, `LedgerDamaged`, or
   `LedgerUnavailable` when it cannot be reached. Just before this, with the lock held, a rebuilt
   ledger that an earlier run confirmed and did not live to put in place is put in place
   (`ledger_rebuild::finish_staged`), so the ledger that is verified is the one that will be used.
3. Check the two folders a managed font is ever written to or taken from
   (`verify_managed_folders`). The per-user font folder may be absent (the first install makes
   it), but if it is there it must be a folder, and what it resolves to must classify as
   user-installed (`font_origin::classify`), which is the question removal asks of every font. A
   folder that leads anywhere else would be given fonts that could never be removed again. A
   folder that is not there yet is asked the same question of where it would be made: the nearest
   folder above it that exists is resolved and the missing names put back on
   (`where_it_would_be_made`). On Linux the first install makes `FontNest/`, so without this a
   font folder that is a link to somewhere else would pass at the first launch and fail at the
   second. A second spelling of the same folder, such as the junction a moved profile leaves,
   passes. `<app data>/quarantine` is made here and must be a plain folder, not a file or a link,
   because restore and discard prove a file is inside it. Where FontNest installs fonts, an
   account whose font folder cannot be named fails too. `ManagedFolderUnusable`.
4. Settle the journal (see Startup recovery). If the journal cannot be read, or the ledger fails
   while an entry is being settled, the session is read-only (`LedgerDamaged` or
   `LedgerUnavailable`) and what was left stays in the journal for a launch that can finish it.

Install, uninstall, remove, restore, discard and import then refuse via `ensure_writable()`.
`managed_storage_status` tells the interface why, so it can explain instead of offering actions
that will be refused, and which system this build installs fonts on (see Scope). The decision is made once: a ledger that starts failing later fails each
operation on its own. The one exception is a session whose ledger was damaged. A rebuild the
person confirmed ends by running `Session::open` again: the same checks, in the same order, with
the lock the rebuild took. So does asking for a rebuild, or for its plan, when the ledger turns
out to be sound after all because another FontNest rebuilt it. Those are the only ways a session
becomes writable after it started.

### The computer behind `ManagedEnvironment`

Where the per-user font folder is, what the registry says, and every change to the registry or to
what the system has loaded are reached through one trait, `ManagedEnvironment`
(`managed_ownership.rs`): the reads ownership is proven from, registering and unregistering, and
planning, installing, rolling back and announcing an install. `SystemEnvironment` is the real
computer and only forwards to `font_platform.rs`; it is what `commands.rs` and
`ManagedStorage::initialize` pass. Nothing else in a managed operation calls the Windows font
functions or runs `fc-cache`. The trait has no default methods, so a stand-in that forgets one
cannot fall through to the machine.

The trait is the Windows shape, and Linux answers it with less. There is no registry, so the
registration a font is given is read back as absent, nothing can conflict with it, and registering
and unregistering change nothing: the file being in the folder is the whole of it. What is left of
announcing a change is the fontconfig cache. Every step that would register, unregister or
announce on Windows asks for `fc-cache` to be run on the per-user font folder instead
(`refresh_font_cache`). The requests made within 750 ms are folded into one run on a thread of its
own, so a family of eighteen files runs it once. Nothing waits for it and nothing depends on it:
a program that uses fontconfig checks the folder against the cache when it starts, so the run only
saves the next program that work, and a failure is logged and nothing else. `fc-cache` is found on
`PATH` and given the folder as its one argument, with no shell in between. A program that was
already open may not list a new font until it is opened again, which the import result says.

The parts of installing that only touch files (`write_font_file`, `remove_staged_copy`,
`remove_installed_file`, `plan_installation_in`, `is_managed_path_in`) take the font folder as an
argument, so the test stand-in runs the code that ships in a folder of its own (see Tests).

### One operation at a time

The writer lock keeps other processes out. Inside this one, `managed_operations.rs` keeps the
operations from overlapping each other, in two parts.

**The queue.** `OperationQueue` lets one operation change the computer at a time, in the order they
asked. It covers the whole computer rather than one font, because fonts are not independent: two
different fonts can want one registration name, and one file imported from disk and installed from
Google Fonts wants one path. The only way in is `ManagedStorage::run_operation`, which checks the
session is writable first and lends the work an `OperationTurn`. `begin_operation` needs that turn
and nothing else can make one, so an operation cannot skip the queue.

- In `commands.rs`, `run_managed_operation` does this on the blocking pool for all six commands:
  `install_google_font`, `uninstall_google_font`, `import_font_files`, `remove_managed_font`,
  `restore_managed_font`, `discard_managed_font`. Waiting is all they do about each other; none
  refuses because another is running.
- Everything an operation decides is decided after the wait. What can be slow and changes nothing
  comes before it: `google_fonts::prepare_install` downloads and `ImportBatch::prepare` reads files,
  and `complete_install` and `ImportBatch::install` ask the ledger again once they have the turn.
- The work runs to the end on its thread, so a reloaded window cannot lose the turn halfway. An
  operation that panics gives it up; its journal entry stays open.
- The application update takes a turn too (`run_between_operations`), after downloading and before
  installing, because installing ends the process on Windows. It holds the turn, so nothing starts
  behind it, and it works in a read-only session. While it waits the web view gets
  `waitingForFonts`.

**The claims.** An operation that failed and could not be undone leaves its journal entry open, and
the next launch acts on it. Until then `begin_operation` refuses (`BeginError::Unfinished`) an entry
that names anything an open one holds: an installed path, a registration name, or a set-aside copy.
A discard holds only the copy. An entry of a kind this build does not know holds everything it
names. An entry recovery has given up on (`quarantined`) holds nothing. The check and the entry are
one transaction.

- An import and a family removal leave out the fonts that are held and go ahead with the rest. A
  Google Fonts install is refused whole. Each says the font is unfinished and that FontNest has to
  restart.
- Removal, restore and discard ask before their other checks, because what an unfinished operation
  left behind fails some of those and would be reported as that instead.

**Asking twice.** A request is recognized by what it is about, not by a stored key. A removal, a
restore or a discard that finds its work already done says so (`alreadyRemoved`, `alreadyRestored`,
`alreadyDeleted`) instead of failing. A font ID cannot tell one set-aside copy of a font from a
later one, so restore and discard take the copy's ID as well (`restore_copy`, `discard_copy`) and
refuse with `CopyChanged` when a different copy is set aside now. A discard never falls back to
another copy, and refuses with `PutBack` when the font is installed again.

### The journal

A managed operation resolves every target path and registry value up front, writes that plan with
`begin_operation` before touching anything, and finishes with a commit that changes the ledger and
closes the journal entry in one transaction (`commit_operation`, `commit_uninstall`,
`commit_restore`, `commit_discard`). FontNest only claims a font it can prove it placed.

The kinds are `install`, `uninstall`, `restore` and `discard`. The kind is stored as text, so a new
one needs no migration, and a build that meets a kind it does not know leaves that entry alone.
Every check that can refuse runs before the entry opens, so a refusal leaves nothing for recovery.

### Install (Google Fonts)

`google_fonts::prepare_install`, then `google_fonts::complete_install`:

1. Check the request against the bundled manifest (at most 32 files, 128 MiB). Skip what the
   ledger already has.
2. Fetch the licence and the fonts together, each font from cache or download (see Network),
   verified, at most `DOWNLOAD_CONCURRENCY` (4) at a time. The first failure ends the request.
   Everything up to here is `prepare_install`, before the turn; the rest is `complete_install`,
   with it.
3. Skip what the ledger has by now. Plan the target file names and registry values. Refuse the
   whole install if any target path already holds something (`font_platform::is_occupied`), then
   journal the plan. The order matters: recovery removes what is at the paths an install
   journalled, so a file that was there first must never be named.
4. For each font (`ManagedEnvironment::install_font`, which is
   `font_platform::install_planned_user_font`): refuse if the target exists, write a
   hidden staged copy beside it, fsync, rename into place (`write_font_file`, the same on both
   systems). Windows then refuses if the registry value already names another file, sets it, and
   calls `AddFontResourceExW`; on Linux the file in place is the install. The staged copy is
   `.<file name>.<digest of the operation ID>.tmp` (`font_platform::staging_path`), so it can be
   worked out again from the journal without the journal naming it. Its name starts with a dot,
   which fontconfig skips, so a half-written file is never offered as a font.
5. Once every font is in, `font_platform::announce_font_change` tells the rest of the computer
   once, for the whole batch: other windows on Windows, the fontconfig cache on Linux.
6. Commit. On failure, roll back in reverse order. The journal stays open if the rollback was not
   clean, so startup recovery finishes it.

On Windows `WM_FONTCHANGE` goes out with `SendNotifyMessageW`, which posts to every top-level
window and returns without waiting for any of them. FontNest needs nothing back, and the blocking
`SendMessageTimeoutW` it replaced could hold an install for up to a second per busy window, per
file. A rollback, removal or restore still announces each font it changes, the same way.

The licence is kept at `<app data>/licenses/google-fonts/`.

### Import (local files)

`local_import.rs`, provider `"local"`:

- `review` (preflight) gives each file one verdict decided from its bytes: `installable`,
  `alreadyInstalled`, `repeatedSelection`, `previewOnly`, `unreadable`, `tooLarge`,
  `systemOwned`, `missing`.
- Folder walks skip symlinks, go at most 4 deep, and stop at 500 candidates. System font folders
  are refused. Collections (`.ttc`/`.otc`) are preview only. Files over 64 MiB are refused.
  Duplicates are detected by content hash.
- `ImportBatch::prepare` reviews every file again and keeps the bytes it decided from.
  `ImportBatch::install` then installs each one independently, leaving out what the ledger has by
  now and, for the same reason as a Google Fonts install, any font whose target path already holds
  something; each file's outcome is reported. Like a Google Fonts install, it announces the change
  once when the batch is done.

### Removal

`managed_uninstall::uninstall_family`:

1. Every artifact goes through `managed_ownership::authorize_uninstall`, which only reads. For a
   Google font it derives the expected file name and hash from the bundled manifest; for a local
   import (no manifest) it takes only the file name from the ledger, and only if it is a managed
   `FontNest-<12 hex>-` name, whose hex prefix the bytes' hash must then match. The folder always
   comes from the platform, never the ledger. It refuses reparse points and files with extra hard
   links, requires canonical containment directly in the user font folder, checks the content
   hash, recomputes the registry name from the bytes, requires any existing registry value to point
   at this file, and requires the file to classify as user-installed. Anything unproven is reported
   and left alone.
2. Journal the plan, including where each file will be set aside.
3. Unregister. `unregister_user_font` deletes a registry value only when it still resolves to the
   exact proven file.
4. Move the file to `<app data>/quarantine/<operation>/`. The file identity is checked before and
   after the move; a cross-volume move falls back to copy, verify, remove. If the original cannot
   be removed (another program has it open), the copy is taken back, so a removal that fails
   leaves no second copy in the quarantine.
5. In one transaction: delete the ledger rows, add `quarantined_fonts` rows, close the journal.

**Restore** (`restore_quarantined_font`) checks the hash against the stored one, requires the
original path to be empty and a managed name in the font folder, and refuses with
`RegistryConflict` if the registry value now names another file. Then it journals, moves the file
back, re-registers, and moves the row back while closing the journal (`commit_restore`). If
anything fails after the file moved, `undo_restore` sets it back aside on the spot. Both
directions move the file with `move_file`, which takes back its own copy when a copy-then-remove
cannot remove the original: otherwise the place the file goes back to would be taken, and the
restore could never be undone.
`font_platform::register_user_font` refuses a value that names another file as well, so recovery
cannot overwrite one either. A removal and a restore both record the installed path the way
installation spells it (`managed_destination`), never the resolved one: where the font folder is
reached through a junction or a short name the two differ, and the proof derives the first.

**Discard** (`discard_quarantined_font`) is the only permanent delete: the file must not be a
symlink and must sit inside the quarantine folder. It journals, deletes the file, then forgets the
row while closing the journal (`commit_discard`).

### Startup recovery

`managed_recovery::recover_interrupted_operations` runs once the lock is held, the ledger is
verified and the folders are checked, before any command can act. It settles every open journal
entry so the computer matches what the ledger still says:

- **install**: rolled back (`roll_back_installation`, which is `rollback_user_font`), including a
  staged copy a crash mid-write left behind. Its name is worked out from the journalled path and
  operation ID, and only when that path passes `is_managed_installation_path`.
- **uninstall**: the font is put back (`restore_uninstalled_font`).
- **restore**: the font is unregistered if the value still names it, and moved back into the
  quarantine path the journal names, which must be empty and inside `quarantine/`
  (`undo_restore`).
- **discard**: a delete cannot be undone, so this goes whichever way the file says. If the file is
  still there, nothing happened and the font stays listed; if it is gone, the row is forgotten
  (`finish_interrupted_discard`).

Install and restore steps are skipped when the ledger already records an installation at that
path, so a stale entry can never take away an owned font. Every undo is idempotent.

Two kinds of trouble come out differently. A font that will not go back is trouble with that one
operation: its entry stays open, the attempt is counted, and the rest are still settled. An
operation that fails 3 launches in a row is marked quarantined and not retried; the count is
reported through `managed_storage_status`. A ledger that cannot be read or written is trouble with
all of them: recovery stops and returns the `LedgerError`, and the session is read-only (see
Writer lock and read-only mode). That covers a journal that cannot be read, an entry that cannot
be closed after its undo, and an attempt that cannot be counted.

### Saved copies of the ledger

`ledger_backup.rs` keeps copies of the ledger in `<app data>/ledger-backups/`, so that a damaged
ledger is not the only record of what FontNest installed.

- A copy is saved after every managed operation, with the turn still held
  (`ManagedStorage::run_operation`), so copies are written in the order the operations ran. One
  is also saved at a start that settled an unfinished operation, finished a rebuild, or found no
  copy at all, and after a rebuild. A read-only session saves none.
- A copy is `VACUUM INTO` a hidden `.writing.sqlite3`, checked as a ledger
  (`ManagedInstallationRepository::verify_copy`: integrity, foreign keys, schema), synced, then
  renamed to `ledger-<session>-<written>.sqlite3`. A write that was cut short never carries a
  copy's name.
- Each session keeps only its newest copy, and the newest copy of each of the last 4 sessions is
  kept (`SESSIONS_KEPT`). Only files with a copy's name are ever pruned. The folder must be a
  plain folder, and a file over 64 MiB is not taken for a copy.
- A copy that cannot be saved is logged and costs nothing else. The operation it followed has
  already finished.
- A copy is a claim, like the ledger. Anyone who can write the app data folder can write one, and
  an old one describes a computer that has changed. Nothing reads a copy except a rebuild, which
  proves every row.

### Rebuilding a damaged ledger

A session that is read-only because its ledger is damaged (`LedgerDamaged`) can rebuild it. No
other session can: `ManagedStorage::rebuild_plan` and `rebuild_ledger` refuse with `NotDamaged`.
It happens only when the person confirms it in Settings, in two steps.

**The plan** (`ledger_rebuild_plan`, `ledger_rebuild::plan`) only reads:

1. Take the writer lock for as long as the plan takes, and ask the ledger again whether it is
   damaged (`begin_rebuild`). A second FontNest may have rebuilt it since this one started. A
   ledger that has become sound is opened, not rebuilt over, and one that cannot be read just now
   is not treated as damaged.
2. Check the font folder and the quarantine the way startup does (`verify_managed_folders`).
3. Read the newest saved copy that is a sound ledger. Each copy is copied into
   `<app data>/ledger-rebuild/` and opened there, never in place. A copy written by a newer build
   stops the rebuild (`SavedByNewerVersion`): this build would work from less, and its own copies
   would push the newer ones out. No sound copy is not an error.
4. Put every installed row of that copy to `managed_ownership::authorize_uninstall`, the proof a
   removal demands. A row that does not pass now is left out. A set-aside row is kept only while
   its file is a plain file inside `<app data>/quarantine/` whose hash is the one the row states.
5. Look through the per-user font folder for files with a managed name that no kept row covers,
   and put each to `managed_ownership::authorize_adoption`. That is the same proof with no row
   behind it: a name FontNest derives, directly in the font folder, not a link and not linked
   twice, holding the bytes its name says (or the bytes the bundled manifest publishes under
   exactly that name), registered under nothing but itself or not registered, and classified as
   user-installed. A font that passes is recorded as the provider's when the manifest names the
   file, and as a local import otherwise. One that does not pass is counted and left where it is.
6. Name the plan: `rebuild:` plus a digest of where it came from and every row it would write.

So a saved copy only suggests what to check, and a rebuild with no copy is the same procedure
with nothing suggested. The web view gets the plan's ID and counts (`LedgerRebuildPlan`), never a
path or a file name.

**The rebuild** (`rebuild_ledger`, `ManagedStorage::rebuild_ledger`) holds the operation queue's
turn and the writer lock throughout:

1. Refuse a plan ID that is not one (`is_plan_id`). Do steps 1 to 6 again and refuse with
   `PlanChanged` unless the ID is the one the person confirmed, so what is recorded is what was
   on screen.
2. Build a new ledger from this build's migrations in the working folder, write the rows
   (`record_rebuilt`), and write it out as one checked file, `fontnest.sqlite3.rebuilding`.
3. Rename that to `fontnest.sqlite3.rebuilt`. That name is the record that a rebuild was
   confirmed. From here `finish_staged` owns the swap, now or at the next start.
4. `finish_staged` verifies the waiting file, then moves the damaged ledger's `-wal`, `-shm` and
   `-journal` and then the ledger itself into `<app data>/ledger-damaged/<time>/`, and renames
   the waiting file into the ledger's place. The sidecars go first because SQLite would replay a
   log it found beside the new file. If a file will not move, the ones already moved are put
   back and the waiting file keeps waiting. A waiting file that is not a sound ledger is moved
   aside too and never used. Nothing in `ledger-damaged/` is ever overwritten or deleted.
5. Run `Session::open` again (see Writer lock and read-only mode) and save a copy.

A rebuilt ledger carries no journal entries. An entry in a saved copy describes work on a
computer that has moved on, and startup recovery would undo it by removing whatever is at the
paths it names. A rebuild changes nothing on the computer except FontNest's own files in the app
data folder: no font is installed, moved, registered or unregistered.

A waiting `fontnest.sqlite3.rebuilt` is trusted exactly as far as a ledger is. Somebody who can
write the app data folder can plant one, as they can edit the ledger, and what it says is a claim
that removal proves again.

`rebuild_ledger` does not call `ensure_writable()` or `run_managed_operation`, because it runs
only in a session that is not writable. Its gate is `begin_rebuild`. Neither command is a
`CommandId`, so no key, palette entry or mod can reach them, and the only caller is the
confirmation in Settings (`SettingsView`, driven by `LedgerRebuild` in
`src/lib/fonts/ledger-rebuild.svelte.ts`).

## Online catalogue and network

- The Google Fonts catalogue is a pinned snapshot, `src-tauri/resources/google-fonts.json`,
  compiled in with `include_str!` and validated at load (schema 1, `.ttf` only, at most 64 MiB per
  artifact, unique IDs, URLs under the pinned commit). `shipped_manifest_tests` run against the
  real file.
- `pnpm fonts:refresh` regenerates it from the GitHub tree API and the Google Webfonts API, keeping
  only OFL, Apache and UFL families. The API key comes from `.env.local` (gitignored) and is used
  only by that script. `pnpm fonts:fixture` builds a six-family fixture.
- Network calls, all from Rust:
    - Fonts and licences: `https://raw.githubusercontent.com/google/fonts/<sourceCommit>/...` only.
      HTTPS, no redirects, 30 s timeout, streamed size cap, then exact size and Git blob SHA-1
      against the manifest before anything parses the bytes. One `reqwest::Client`
      (`google_fonts::download_client`, built on first use) carries every one of these downloads,
      so connections and TLS sessions are reused across files and installs. If it cannot be built,
      every download fails with the ordinary download error.
    - Remote changelog: a fixed GitHub raw URL. HTTPS, at most 3 redirects, 10 s, 512 KiB.
    - Updater: the GitHub release `latest.json`, verified with the minisign public key in
      `tauri.conf.json`. A copy that was not installed from the release page never asks for it
      (`AppUpdateMethod::Elsewhere`), because the feed has nothing that could replace it.
- Downloaded artifacts are cached at `<app cache>/google-fonts/<git blob sha>.ttf`. A cached file
  is re-verified on every read and deleted if it no longer matches.

## Where state lives

| State                                                                                                                                                | Owner       | Where                                                                               |
| ---------------------------------------------------------------------------------------------------------------------------------------------------- | ----------- | ----------------------------------------------------------------------------------- |
| Managed installs, journal, quarantine records, font IDs                                                                                              | Rust        | `<app data>/fontnest.sqlite3`                                                       |
| Writer lock                                                                                                                                          | Rust        | `<app data>/fontnest.lock`                                                          |
| Saved copies of the ledger, the newest of each of the last 4 sessions                                                                                | Rust        | `<app data>/ledger-backups/` (`ledger_backup.rs`)                                   |
| Damaged ledgers a rebuild moved aside, kept as they were                                                                                             | Rust        | `<app data>/ledger-damaged/<time>/` (`ledger_rebuild.rs`)                           |
| A rebuilt ledger waiting to take the ledger's place, and the rebuild's working files                                                                 | Rust        | `<app data>/fontnest.sqlite3.rebuilt`, `.rebuilding`, `<app data>/ledger-rebuild/`  |
| Set-aside font files                                                                                                                                 | Rust        | `<app data>/quarantine/<operation>/`                                                |
| Preserved licences                                                                                                                                   | Rust        | `<app data>/licenses/google-fonts/`                                                 |
| Downloaded Google artifacts                                                                                                                          | Rust        | `<app cache>/google-fonts/`                                                         |
| Settings (theme, density, focus outlines, specimen text, sidebar, controls panel, pinned families, Quick install, last-seen release) and the session | Rust file   | `<app data>/preferences.json` (`preferences.rs`)                                    |
| Log (in every build), up to three files of about 1 MB, never sent anywhere                                                                           | Rust file   | `<app log dir>/FontNest.log` (`tauri-plugin-log`, registered first in `lib.rs`)     |
| Window size, position, maximized                                                                                                                     | Rust file   | `<app data>/window-state.json` (`window_state.rs`)                                  |
| Themes, layouts, keys, specimen templates, mods (the person's files)                                                                                 | Person      | `<app data>/customize/` (read by `customize.rs`, never trusted)                     |
| Active theme and layout, which mods are enabled with which capabilities                                                                              | Rust file   | `<app data>/customization-state.json` (`customize.rs`)                              |
| Each mod's storage                                                                                                                                   | Rust file   | `<app data>/mod-data/<mod>.json` (`mod_host.rs`), 256 KiB each                      |
| Resolved theme, layouts, keys, templates, problems                                                                                                   | Rust memory | `Customizer` (`customize.rs`)                                                       |
| Theme images                                                                                                                                         | Rust memory | `ThemeImageStore` (`customize_assets.rs`)                                           |
| Mod runtimes and their state                                                                                                                         | Rust thread | `fontnest-mods` thread (`mod_host.rs`), one QuickJS runtime per enabled mod         |
| Customization snapshot, command palette                                                                                                              | Frontend    | `Customization` (`src/lib/customize/store.svelte.ts`), `+page.svelte`               |
| Installed-font catalogue                                                                                                                             | Rust memory | `CatalogueState`, rebuilt every scan                                                |
| Preview bytes                                                                                                                                        | Rust memory | `PreviewStore`                                                                      |
| Library search, filters, sort, specimen, display limit                                                                                               | Frontend    | `LibrarySettings` (`src/lib/library/settings.svelte.ts`), saved through the session |
| Discover filters and sort                                                                                                                            | Frontend    | local to `DiscoverView`, not saved                                                  |
| Discover search (the title bar's box searches whichever catalogue is on screen)                                                                      | Frontend    | `discoverSearch` in `+page.svelte`, passed to `DiscoverView`, not saved             |
| Which Discover family the inspector has open, and each saved Discover tab's name and whether it is installed                                         | Frontend    | `discoverPreviewId` and `discoverPins` in `+page.svelte`, not saved                 |
| Current view, selection, toasts, import review, inventory                                                                                            | Frontend    | `src/routes/+page.svelte`                                                           |
| Which managed operation has the turn                                                                                                                 | Rust memory | `OperationQueue` in `ManagedStorage`                                                |
| Which managed fonts are busy in Settings, and why one could not be changed                                                                           | Frontend    | `ManagedOperations` (`src/lib/fonts/managed-operations.svelte.ts`), not saved       |
| The rebuild plan under review in Settings                                                                                                            | Frontend    | `LedgerRebuild` (`src/lib/fonts/ledger-rebuild.svelte.ts`), not saved               |
| Context menu                                                                                                                                         | Frontend    | `src/lib/context-menu/store.svelte.ts`                                              |
| Update state, release notes                                                                                                                          | Frontend    | `svelte/store` writables in `app-updater.ts` and `release-notes/loader.ts`          |

`<app data>` is Tauri's app data directory for `com.fontnest.desktop`; `<app cache>` and
`<app log dir>` are its cache and log directories. The web view's `localStorage` holds nothing on
desktop. What earlier builds left there is read once and carried over: the old preferences record
(`fontnest.preferences.v1`, removed at once) and the last-seen release
(`fontnest.releaseNotes.lastSeenVersion.v1`, removed once `lastSeenRelease` is saved). The browser
dev build keeps its throwaway settings there.

### The settings files

- `preferences.json` is `{ version: 1, ... }`, written through a temp file and a rename. Every
  field has a serde default, and Rust bounds what it hands back (2,000-character specimen, 500
  pins). An unparseable file is moved to `preferences.json.unreadable` and defaults take over. An
  older version loads normally and the next save writes it forward.
- `pinnedFamilyIds` is the saved previews, in the order the navigation shows them. It holds
  installed family IDs and Discover family IDs side by side, so saving a Discover family added no
  field and no new store. The frontend keeps only entries shaped like one or the other
  (`isSavedPreviewId` in `+page.svelte`). An entry whose family is gone (uninstalled, or no longer
  in the bundled catalogue) keeps its place in the list and shows no tab.
- A document from a newer build belongs to that build. `versioned_document` reads only its
  `version` stamp, before the rest is parsed, so a shape this build cannot read is still
  recognized and never moved aside. `preferences::load` then reports `NewerVersion` with defaults,
  and `preferences::save` refuses with `SaveError::NewerVersion` without touching the file. The
  interface explains once and stops asking to save for that session.
- `session` inside it is passed through by Rust uninterpreted. `src/lib/session.ts` checks each
  field on its own, so one bad value is dropped rather than losing the session. It is applied once,
  after the first scan, and `reconcileSession` drops selections the catalogue no longer has. The
  What's New view is never restored.
- Saving: discrete actions save at once; specimen typing and session changes go through a 400 ms
  debounce that flushes when the page hides.
- `window-state.json` is restored before the window is shown, clamped to the current monitors and
  the window's minimum size; a rectangle that would land off every monitor keeps its size and is
  centred. A newer build's file is ignored on load and skipped on save.
- `localStorage` key `fontnest.preferences.v1` is the store in browser-only dev mode. On desktop,
  `src/lib/preferences/store.ts` adopts it once (only if the native file is untouched) and then
  clears it.

## Customization

The design and its reasoning are in `docs/CUSTOMIZATION.md`; the guide people read is
`src-tauri/resources/customize/README.md`, written into the folder on every start along with
`fontnest.d.ts` and `examples/`.

- **Startup.** `start_customization` (`lib.rs`) builds the `Customizer` before the window shows,
  starts the mod host, reads every mod and starts a `notify` watcher on `<app data>/customize/`.
  The frontend loads the snapshot with the preferences, so a custom theme is on the first frame.
- **Reload.** The watcher waits until the folder has been quiet for 200 ms, then
  `refresh_customization` (`commands.rs`) re-reads every document, reloads every mod and emits
  `customization-changed`. FontNest's own writes are ignored: `.error` and `.tmp` files, the
  guide, `examples/` and `keys.json.reset-*`.
- **Documents.** Every read goes through `customize::read_bounded`: no links or reparse points,
  256 KiB per document. Themes, layouts, keys and templates parse with unknown keys refused; a
  failing document keeps its last good version, and the reason is written to `<file>.error`. IDs
  are `builtin:<name>` or `user:<file stem>`.
- **Themes.** `customize_theme::resolve` turns a document into a stylesheet. It reads the shipped
  tokens from `layout.css` at runtime, so the two cannot drift. It paints three regions through CSS
  variables (`--paint-ground` on the body, `--paint-navigation` on the rail, `--paint-view` on
  `<main>`, plus `--blur-*`), and refuses any theme whose text fails WCAG 2.2 AA anywhere (see the
  Invariants). The title bar is not a region: it keeps its fixed colors and window controls.
  Images are decoded under limits (16 MiB, 8192 px, 512 MiB to decode), measured at 32 px for the
  contrast check, and served by SHA-256 handle on `fontnest-theme`; the original bytes are served,
  not a re-encoding.
- **Layouts.** `customize_layout::resolve` builds the tree `LayoutNodeView.svelte` renders: rows,
  columns and stacks of the navigation, the view and mod panels, sized with flex and painted with
  CSS Rust generated. The shipped Standard and Focus layouts dock enabled mods
  (`with_docked_mods`); a person's own layout places them.
- **Keys and commands.** `customize_keys::CommandId` is the one list of commands. The frontend maps
  each to a handler in `+page.svelte` (`commandHandlers`); keys, the command palette
  (`CommandPalette.svelte`) and mod requests all go through it. Nothing in it installs a font
  straight away; see Quick install in Frontend shell. `chordFromEvent`
  (`src/lib/customize/keys.ts`) normalizes a key press the same way Rust normalizes `keys.json`.
- **Mods.** `ModHost` is a handle to the `fontnest-mods` thread. Commands send it jobs over a
  bounded channel and wait for the answer in `spawn_blocking`. Each enabled mod gets a QuickJS
  runtime capped at 32 MiB of memory and 1 MiB of stack, with an interrupt handler for its time
  budget. The module loader knows only `fontnest` (`resources/customize/fontnest-prelude.js`) and
  the mod's own `.js` files, read and size-checked first (1 MiB in all). A render returns JSON;
  `mod_view::check` parses it against a closed list of nodes, turns colors into CSS, records which
  actions each control may send, and adds contrast warnings. Scans hand the mod host a catalogue
  of `ModFamily` summaries: no file names, no paths.

## Frontend shell

- SPA: adapter-static with an `index.html` fallback, `ssr = false`, runes forced. This is
  configured in `vite.config.ts`; there is no `svelte.config.js`.
- No router. `AppView` (`library | discover | duplicates | preview | settings | whatsNew`) is
  declared in `AppNavigation.svelte`, and `+page.svelte` picks the view with an `{#if}` chain.
  Each view is a component in `src/lib/components/`.
- The window below the title bar is the active layout. `+page.svelte` hands `LayoutNodeView` three
  snippets (the navigation, the view inside `<main id="main-content">`, and a mod panel by name),
  so the shell keeps its state wherever the layout puts the regions.
- The catalogue views (`LibraryView`, `DiscoverView`) have no header above the list. Their title,
  counts, actions, filters, sort and specimen controls are `CataloguePanel.svelte`, drawn on the
  right inside `ViewPanel.svelte`: first in the document, so it comes before the rows in reading
  and tab order. The list scrolls in its own element beside it (the one the session's
  `scrollTop` and Discover's preview observers use). The panel folds to an icon rail; whether it
  is folded is `controlsCollapsed` in `preferences.json`, shared by both views, toggled by its
  edge handle, the `controls.toggle` command (`ctrl+alt+b`) and the background context menu.
  Below 1000 px wide it is always the rail and opens over the list instead (not saved).
- Each Discover row has an Install button beside its row toggle, not inside it, since a button
  cannot hold another. It is drawn only where installing can work (desktop, writable), and not for
  a family managed before this visit. With `quickInstall` off, it opens the install review with
  every file not yet installed selected. With it on, it calls `install_google_font` with every
  artifact ID of the family, and Rust leaves out what the ledger already has. A family whose name
  is in the installed catalogue opens the review either way, and the review says why. The row's
  state (`installing`, `installed`) is `rowInstalls` in `DiscoverView`, for this visit only.
- One inspector serves both sources. `FontPreviewView` takes an `InspectedFamily`
  (`src/lib/inspector/family.ts`): an installed `FontFamilySummary` already is one, and
  `inspectDiscoverFamily` builds one from a Discover family's details, with a `catalogue` part
  (provider, licence, subsets, version, download size, how many files are installed) that the
  view reads to tell the two apart. It asks its questions through a `FaceInspector`
  (`inspectors.ts`): `installedFaceInspector` calls the face commands, `createGoogleFaceInspector`
  the Google ones, and lines up every question about a file behind the first one, so drawing a face
  and reading its tables fetch it once. A Discover family shows no file path, reveal or copy-path
  action; there is no path to name.
- A Discover family opens in the inspector from its expanded row (Open preview) or its context
  menu, which also saves it as a tab. The save button at the end of every Discover row
  (`toggleDiscoverPinned`) adds or removes the tab without opening anything or moving the list,
  as the one on a Library row does. `discoverPreviewId` in `+page.svelte` says which one is open;
  while it is set, the `preview` view draws `DiscoverPreviewView` instead of the installed family,
  and leaving the view clears it. The session saves `discover` in its place, so a launch never
  starts by fetching a font. Saved tabs of both kinds are one list in `AppNavigation`, reordered
  together. A Discover tab's name and whether FontNest has installed it are read from the bundled
  catalogue and the ledger (`get_google_font_details`) after each scan, never from a download. One
  that is not installed carries a different icon and says "not installed" in its tooltip and
  accessible name. Installing does not turn the tab into a Library one: it stays the catalogue
  copy, the header's chip changes to Installed, and Show in Library searches the library for the
  family's name.
- `DiscoverPreviewView` adds the header's Install button, drawn only where installing can work
  and while some file is not installed. It follows the row's rule exactly: the review opens unless
  `quickInstall` is on and no installed family has that name, and either way `install_google_font`
  gets every artifact ID of the family. After it the faces are marked installed in place, so the
  page keeps the face the person was reading.
- The install review and the removal confirmation are one component each wherever they appear.
  `ReviewDialog.svelte` is the fixed surface (title, message, facts, confirm and cancel), and
  `InstallReviewDialog.svelte` fills it with the install review's wording; Discover's rows, its
  expanded family and the inspector all open that same dialog. The wording an install shares
  (`asksBeforeInstalling`, the outcome and read-only notices) is `src/lib/discover/install.ts`.
- Quick install skips the review, never a check, and only for the person's own press of Install on
  a row or in a Discover family's preview. It is a setting, not customization: no command in
  `CommandId` installs from Discover, so no key, palette entry or mod can reach it (invariant 22),
  and invariants 18 and 19 are unchanged. With a Discover preview open, `view.preview` does
  nothing, `selection.togglePinned` saves or closes that tab, and a mod is told no family is
  selected.
- After an install Discover does not wait for the installed catalogue. It calls `onInstalled` (a
  full rescan) once, in the background, when the last install still running finishes and at least
  one of them changed the computer.
- `+page.svelte` still owns: the scan and catalogue mode, selection, pinned previews, theme and
  density, toasts, import review, managed inventory (loaded when Settings opens), context-menu
  builders, the command table every key binding runs through, the command palette, what mods ask
  for, revealing the window, the update check, and all persistence.
- The window launches hidden (`visible: false`). The frontend reveals it after the first themed
  frame; Rust shows it after 5 s anyway so the app can never run with no window. The theme is
  applied before first paint.
- Release notes: `CHANGELOG.md` is bundled as raw text and parsed by `release-notes/changelog.ts`.
  The remote copy is used only if it has at least as many entries as the bundled one.
- Updater: checks 8 s after start on desktop. How a copy takes a new version depends on the
  package it was installed from, which the bundler writes into the binary and
  `app_update::current_method` reads back (`tauri::utils::platform::bundle_type`):
    - `windowsInstaller` and `appImage`: `install_app_update` checks again, refuses if the version
      differs from the one the person was shown, downloads, verifies the signature and installs.
      The Windows installer ends the process itself. An AppImage is replaced where it is, so the
      command then restarts the app, still holding the operation turn. An AppImage counts only
      while the AppImage runtime runs it (`APPIMAGE` is set), since that names the file to
      replace. The release AppImage is built through `scripts/linux-release.mjs`, which takes
      Ubuntu's libwayland out of it (WebKit cannot create its EGL display with it on a newer
      Mesa), packs and signs it again, and fails the release if the binary inside has lost its
      AppImage mark.
    - `debPackage` and `rpmPackage`: the feed is checked, and Settings offers the release page
      (`open_release_page`) instead of an install. `install_app_update` refuses them before it
      does anything: installing a package needs an administrator, and the updater plugin would
      ask for one through `pkexec` and then a password box it hands to `sudo`.
    - `elsewhere`: a binary no bundler marked (a build from source, a distribution's own package),
      an unpacked AppImage, or a system FontNest publishes no build for. `check_for_app_update`
      answers without checking, and Settings says updates come from wherever it was installed.

### Browser-only dev mode

`pnpm dev` runs the UI without Tauri. Detection is `'__TAURI_INTERNALS__' in window`, written
inline wherever it is needed. In that mode the library is `src/lib/catalogue/browser-catalogue.ts`
(ten sample families with real-format IDs and one faked conflict), Discover uses sample families
(`src/lib/discover/sample-families.ts`, which the Discover inspector and saved tabs read too),
settings use `localStorage`, the changelog is fetched directly, the updater reports unsupported,
and metrics, outlines, installing and window controls are disabled. A Discover family in the
inspector is drawn by name there, since there are no files to load. `pnpm desktop` runs the real
app.

## Module map

### Rust (`src-tauri/src/`)

- `lib.rs`: app wiring, managed state, the `fontnest-preview` handler, command registry, startup.
- `commands.rs`: the IPC surface, window trust check, argument validation, error mapping.
- `dto.rs`: IPC types and `CommandError`.
- `local_fonts.rs`: the preview trust boundary (validation, `PreviewStore` and reading back what
  it holds by key, face extraction, URLs).
- `catalogue.rs`: fontdb scan, family grouping, face ID to source lookup.
- `font_identity.rs`: stable opaque IDs.
- `font_origin.rs`: origin classification (`systemDefault`, `machineInstalled`, `userInstalled`,
  `unknown`).
- `font_variations.rs`: variable-font detection.
- `font_inspection.rs`: metrics, outlines, bounded parser export, from bytes of either source.
- `font_platform.rs`: where the per-user font folder is and the steps that put a font in service:
  file, registry and GDI on Windows, the file and the fontconfig cache on Linux, stubs elsewhere.
  The file-only halves of an install take the font folder as an argument.
- `google_fonts.rs`: manifest, paging, verified download and cache, preview, the verified bytes
  the inspector reads (`artifact_bytes`), install, uninstall.
- `local_import.rs`: import review and local install.
- `managed_storage.rs`: the startup checks (writer lock, ledger, the font folder and quarantine,
  recovery), the writable gate, the way into the queue, when a copy of the ledger is saved, and
  the gate a rebuild goes through before the checks run again.
- `ledger_backup.rs`: saved copies of the ledger: writing, naming, listing and pruning them.
- `ledger_rebuild.rs`: what a rebuild of a damaged ledger would record, building the new ledger,
  and swapping it in while the damaged one is moved aside.
- `managed_operations.rs`: the queue operations wait in, the turn the journal asks for, and what
  unfinished journal entries hold.
- `managed_installations.rs`: the SQLite ledger, its integrity checks, migrations, journal,
  quarantine rows, font IDs, set-aside copy IDs.
- `managed_ownership.rs`: the read-only ownership proof, with a ledger row
  (`authorize_uninstall`) or without one (`authorize_adoption`, for a rebuild), and
  `ManagedEnvironment`, the one way a managed operation reaches the font folder, the registry and
  GDI.
- `managed_faults.rs` (tests only): a computer a test owns (`FakeComputer`), ledger faults, and
  the fault-injection suite for managed operations.
- `test_fonts.rs` (tests only): the real fonts tests run on, read from the system's font folders.
- `managed_uninstall.rs`: uninstall, restore, discard, putting fonts back during recovery.
- `managed_recovery.rs`: undoing open journal entries at startup.
- `preferences.rs`: `preferences.json`.
- `window_state.rs`: `window-state.json` and restoring the window.
- `customize.rs`: the customization folder, untrusted reads, the `Customizer`, `.error` files,
  `customization-state.json`, the watcher, the guide and examples.
- `customize_color.rs`: colors, compositing and WCAG contrast.
- `customize_theme.rs`: theme documents, the shipped tokens, the stylesheet and the contrast gate.
- `customize_assets.rs`: theme images (decode, measure, `ThemeImageStore`) and theme fonts.
- `customize_layout.rs`: layout documents and the shipped layouts.
- `customize_keys.rs`: `keys.json`, `KeyChord` and the `CommandId` registry.
- `customize_specimen.rs`: specimen templates and the shipped ones.
- `mod_host.rs`: mod manifests, the mod thread, QuickJS runtimes, capabilities, mod storage.
- `mod_view.rs`: checking the panel a mod renders.
- `release_notes.rs`: fetching the remote changelog.
- `app_update.rs`: how this copy takes a new version (`current_method`), and opening the release
  page for a package install.
- `versioned_document.rs`: the `version` stamp on `preferences.json` and `window-state.json`, and
  whether a newer build wrote one.

### Frontend (`src/`)

- `routes/+page.svelte`: the shell and persistence. `routes/fonts.css`, `layout.css`: interface
  typefaces and global styles.
- `lib/components/`: views (`LibraryView`, `DiscoverView`, `FontPreviewView`, which is the
  inspector for both sources, `DiscoverPreviewView`, which loads a Discover family into it and adds
  Install, `ConflictsView`, `SettingsView`, `PatchNotesView`), navigation, title bar, the catalogue
  controls panel (`CataloguePanel` inside the generic `ViewPanel`), the review dialogs
  (`ReviewDialog`, `InstallReviewDialog`), modals, controls.
- `lib/tauri/commands.ts`: one typed wrapper per command.
- `lib/bindings/`: generated from Rust.
- `lib/library/`: library settings, filtering and sorting, specimen helpers.
- `lib/preferences/`: loading, saving, and the one-time `localStorage` migration.
- `lib/session.ts`: parsing and reconciling the stored session.
- `lib/fonts/`: `FontFace` lifetimes, import flow, managed-font helpers and the operations running
  on them (`managed-operations.svelte.ts`), reviewing and confirming a rebuild of the ledger
  (`ledger-rebuild.svelte.ts`, with its wording in `ledger-rebuild.ts`), which system this build
  installs fonts on and the sentences that depend on it (`platform.svelte.ts`, `platform.ts`),
  weights, origins, parser export assembly.
- `lib/discover/`: preview queue, weight choice, recovery notice, what an install says and when it
  asks first (`install.ts`), the shape of a Discover family ID (`family-ids.ts`), the browser
  build's sample families.
- `lib/inspector/`: what the inspector is shown (`family.ts`), who answers its questions
  (`inspectors.ts`), and the files a Discover family's page is drawn in
  (`face-fonts.svelte.ts`).
- `lib/release-notes/`: changelog parsing, loading, unseen-release tracking.
- `lib/app-updater.ts`: the update state machine, and every sentence Settings and the update
  notice say about updates, by the way this copy takes them.
- `lib/context-menu/`: menu store, action, entries, placement, clipboard.
- `lib/catalogue/`: the browser-only sample library.
- `lib/a11y/`: contrast checks.
- `lib/customize/`: the customization snapshot, applying a theme, key chords, command titles, the
  browser-build fallback.
- `lib/components/customize/`: the layout renderer, mod panels, the command palette, specimen
  templates, and the Settings rows for customization.

## Tests and guard specs

- Vitest has two projects (`vite.config.ts`): `server` (node) for `*.spec.ts`, and `client`
  (jsdom) for `*.svelte.spec.ts`. Component tests and tests of runes modules must use the
  `.svelte.spec.ts` suffix or they run in the wrong environment. `requireAssertions` is on.
- Guard specs that encode decisions. If one fails, the change is usually what is wrong:
    - `tauri-config.spec.ts`: CSP `font-src` has the preview protocol in both spellings and no
      `data:`; `img-src` has the theme protocol in both spellings, with no
      `script-src` and `frame-src`/`object-src` set to `'none'`; updater key,
      endpoint and install mode; `dragDropEnabled: false`; `minWidth` reaches every CSS breakpoint.
    - `typography.spec.ts`: every `@font-face` file exists; Geist is variable in both postures;
      Instrument Serif is Regular only.
    - `line-endings.spec.ts`: `.gitattributes`, Prettier, `.editorconfig` and VS Code all say LF, and
      no tracked file has CRLF.
    - `versions.spec.ts`: versions agree across `package.json`, Cargo, Tauri, `CHANGELOG.md`, the
      release workflow and the manifest.
    - `dev-server.spec.ts`: Vite and Tauri get the same port, and a taken port is skipped.
    - `dom-hooks.spec.ts`: every queried `data-*` attribute is rendered somewhere; `/` is still the
      default binding for focusing search, and the command it runs still focuses search.
    - `window-state.spec.ts`: the minimum size matches `tauri.conf.json`; the window is restored
      before it is shown.
- The Discover inspector. `DiscoverPreviewView.svelte.spec.ts` holds its Install to the row's
  rule: the review opens unless Quick install is on and no installed family has the name, and
  every artifact ID is sent either way. `inspectors.spec.ts` checks that a Discover family asks
  only the Google commands and gets a name and a protocol URL back, never bytes. In Rust,
  `every_shipped_family_id_is_recognisably_a_google_fonts_id` keeps the bundled catalogue inside
  the shape the frontend tells a saved Discover tab by, and
  `a_held_artifact_is_read_from_the_preview_store` runs with no cache folder to prove a held file
  is not fetched again.
- Rust: `pnpm rust:test`. CI runs it on `windows-latest` and `ubuntu-latest`
  (`.github/workflows/rust.yml`), because the ownership, journal and recovery tests measure what
  each system does. The tests that need a real font read one or two from the system's own font
  folders (`test_fonts.rs`: Arial on Windows, the first usable `.ttf` files under
  `/usr/share/fonts` on Linux) and pass without checking anything on a machine that has none. CI
  sets `FONTNEST_TESTS_NEED_FONTS`, which makes one test fail when none are found, so the suite
  cannot pass there with most of it skipped. A few tests are Windows only because what they
  measure is: a file another program has open cannot be moved or deleted there, and a path has an
  extended-length spelling. `managed_uninstall` tests tamper with the SQLite file directly to
  prove a doctored ledger cannot remove an arbitrary file.
- No Rust test touches the real per-user font folder, the real registry, GDI or the fontconfig
  cache. A test that runs a managed operation passes `managed_faults::FakeComputer`: a font folder
  in a temporary directory laid out like a profile on the system the test runs on
  (`test_fonts::font_folder_in`), a registry held in memory, and the file halves of installing
  run as shipped. `ManagedStorage::initialize_on` takes the same stand-in. The stand-in keeps a
  registry on Linux too, so the registry steps of the shared code are tested there although the
  real computer has none.
- `managed_faults.rs` breaks every managed operation at each boundary it crosses and holds the
  journal to what it promises. On the computer a step is refused, or the process ends before,
  during or after it. In the ledger a trigger refuses one kind of write (opening an entry, each
  commit, closing an entry, counting an attempt). Under the steps with no seam the obstruction is
  real: a file another program has open (Windows only, where that stops a move), a file where a
  folder should be. Each case then checks
  the same five things: the request reports what happened and either leaves a journal entry or
  leaves the computer as the ledger describes it; asking again while the entry is open is refused
  and changes nothing; the next launch settles the computer (font folder, registry and quarantine
  all compared against the ledger, both ways); the same request then goes through, and once more
  does nothing; and the launch after that finds nothing to do. Recovery is broken the same way.
- `ledger_rebuild.rs` rebuilds on the same stand-in computer (`managed_faults::suite::World`): from
  a saved copy, from the font folder alone, from a copy somebody edited to name another file, with
  a font or a set-aside copy gone or changed, with a journal in the copy, with a rebuild cut short
  before the swap, and with a ledger another program holds open. The swap itself
  (`finish_staged`) is tested on plain files, sidecars included.

## Known gaps

Places where the code does not yet meet the rules above. Delete a line when you close it.

- The theme tokens `stickyGlass`, `stickyGlassElevated` and `stickyEdge`, and the `sticky` shadow,
  are still accepted but style nothing: they painted the catalogue toolbar, which became the
  controls panel (painted with `panel`). A theme that sets them loads as before.
- Startup recovery moves files between the font folder and the quarantine (putting back an
  interrupted removal, setting aside an interrupted restore) without re-checking their hash. It
  does check the managed name, containment, and that the ledger does not own the destination.
- A move that falls back to copy-then-remove (application data on another volume from the font
  folder) is not one step. A process that dies between the copy and the remove leaves two copies.
  For a removal being put back the extra one stays in the quarantine with nothing listing it. For
  a restore, `undo_restore` finds the place the font goes back to taken and refuses, so the entry
  is given up after three launches with both files where they are.
- An operation recovery has given up on stays in the journal as `quarantined`, with its files
  where they were. Nothing in the application finishes it or offers to, and a family whose files
  an abandoned install left in the font folder cannot be installed again until they are removed
  by hand.
- An install checks that its target paths are empty before it journals them, and writes
  afterwards. A file that appears at one of those paths in between is not overwritten, but if the
  process dies before the entry closes, recovery cannot tell it from a file the install wrote and
  removes it.
- The startup folder checks look at what the font folder and the quarantine are and where they
  lead. They do not look at who owns them or who may write to them.
- Where FontNest installs nothing (macOS) the writer lock excludes nothing, so two processes could
  both have the ledger open. Nothing there changes managed fonts, but the Library still offers
  Import, and every file it is given fails on its own instead of the button being absent.
- On Linux a font folder that does not classify as a per-user one leaves the session read-only:
  an `XDG_DATA_HOME` anywhere but `.local/share` under a home folder, or a `~/.local/share/fonts`
  that is a link to somewhere `font_origin::classify` does not call user-installed. The notice
  says a folder cannot be used and does not say which one or why.
- On Linux a font file is flushed before it is renamed into place, but the folder it is renamed
  into, or moved out of, is not flushed afterwards. A power loss just after a commit can leave
  the ledger recording a move the disk has lost. The proof refuses such a row instead of acting
  on it.
- Linux builds are x86_64 only, so an arm64 Linux computer gets no download and no update.
- The AppImage runs through XWayland on a Wayland desktop, because the GTK hook Tauri puts in it
  sets `GDK_BACKEND=x11`. The `.deb` and `.rpm` use Wayland directly.
- The AppImage uses the system's libwayland (`scripts/linux-release.mjs` takes Ubuntu's out), so
  it does not start on a system that has none, such as one whose GTK was built for X11 only.
- A distribution package made by repackaging the `.deb` (an AUR `-bin` package, say) keeps the
  mark the bundler wrote into the binary, so it is told to download a `.deb` from the release page
  instead of being left to its package manager.
- After an AppImage update the new process is started before the old one ends. The old one ends
  straight after, releasing the writer lock, and the new one has its AppImage to mount and a
  window to open before it asks for the lock, so it gets it. Nothing makes it wait if it did not:
  that session would start read-only.
- `quarantined_fonts` is keyed by the font's ID, so it remembers one set-aside copy per font. A font
  that is removed, installed again and removed again replaces the row, and the first copy stays in
  the quarantine folder with nothing listing it.
- A staged copy left by a crash under an earlier build is named after that build's process ID
  (`.<name>.<pid>.tmp`), which recovery cannot know, so it stays in the user font folder. It is
  hidden and never registered.
- FontNest never writes to a damaged ledger, but opening it to check it lets SQLite remove or
  replace a `-wal` or `-shm` file beside it. What is kept untouched, and moved aside by a rebuild,
  is the ledger file itself and whichever sidecars are still there.
- A rebuild keeps a set-aside copy only when the saved copy it starts from lists it. A file in
  the quarantine that no saved copy lists is not looked for, so it stays there with nothing
  listing it, and with no saved copy every set-aside font is left that way.
- A font adopted by a rebuild has no licence path recorded, and one imported from a file that a
  provider also publishes byte for byte is recorded as the provider's.
- A rebuilt ledger starts with an empty `font_identities` table. The IDs are derived, so they do
  not change, but when each font was first seen starts again from the next scan.
- Nothing prunes `<app data>/ledger-damaged/`. Each rebuild adds one folder holding one ledger.
- Two requests for the same Google Fonts file that both find it missing each download it. The
  inspector avoids that for its own questions on the frontend (`createGoogleFaceInspector`), and
  either download is verified, but Rust does not yet share one fetch between callers.
