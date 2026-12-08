---
title: FontNest Todos
type: todo
status: active
created: 2026-06-05
updated: 2026-12-07
tags:
    - project
    - todo
    - fontnest
---

# FontNest — Master Todo

> [!info] Purpose
> This is the authoritative, living product and engineering roadmap for [[FontNest]]. It includes the Windows-first release path, the wider font-system feature surface, cross-platform work, and deliberately separated research ideas. It is an inventory, not a promise that every optional item belongs in the same release. Last competitive audit: 2026-12-07, against other desktop font managers.

> [!tip] Status and priority
>
> - `[x]` — shipped and verified in the repository.
> - `[ ]` — not shipped, partially shipped, or still needs release-grade verification.
> - **P0** — safety, data-integrity, or release blocker.
> - **P1** — core FontNest capability.
> - **P2** — valuable product expansion.
> - **P3** — optional polish or specialist workflow.
> - **R&D** — validate feasibility, licensing, and product fit before committing.

> [!success] Current usable slice — audited 2026-07-18
> FontNest has a Tauri 2 / Svelte 5 shell, native installed-font discovery, generated TypeScript DTOs, a Quiet Ledger catalogue and inspector, search and filters, read-only conflict hints, saved preview settings, light/dark/system themes, Google Fonts discovery and verified previews, and guarded Windows per-user Google Fonts installation with a SQLite ownership ledger. The bundled Google Fonts snapshot currently contains 1,928 families and 3,571 artifacts.

> [!warning] Current release blockers
> Installed-catalogue persistence, streamed batches, true virtualization, and the rest of safe uninstall (rollback-failure repair tasks, staging containment, full operation provenance) are not complete. The preview trust boundary is closed as of 2026-08-19: local files, installed faces, and provider artifacts all reach the WebView as validated bytes served by opaque handle through `fontnest-preview`, and `font-src` no longer permits a data URL.

Related: [[FontNest]] · [[Font Explorer Doc]] · [Product contract](PRODUCT.md) · [Quiet Ledger design contract](DESIGN.md)

---

## 0. Product guardrails and scope

- [x] Adopt Tauri 2 + Svelte 5 / SvelteKit SPA + TypeScript + Rust 2024.
- [x] Keep Rust responsible for filesystem access, SQLite, font parsing, OS registration, provider trust, and destructive-operation invariants.
- [x] Keep the frontend responsible for presentation and interaction; it never receives authority through raw filesystem paths.
- [x] Adopt Quiet Ledger, dark and light parity, Geist for product UI, and Instrument Serif only for restrained brand, onboarding, and empty-state moments.
- [x] Make Windows the first fully supported platform.
- [x] Default to current-user installation; system-wide installation is outside v1.
- [x] Treat system, protected, package-owned, and unproven fonts as non-removable.
- [x] Keep online discovery opt-in and the installed catalogue local-first.
- [x] Keep performance figures as targets until measured on representative 1k / 5k / 10k-face corpora.
- [ ] **P0** Write the explicit v0.1 acceptance contract: read-only installed catalogue, exact preview, safe local/provider import, managed install/uninstall, conflicts, settings, diagnostics, and Windows installer.
- [ ] **P0** Define the ownership proof required before FontNest may modify, update, quarantine, restore, or remove a font.
- [ ] **P1** Define supported formats separately for inspect, preview, install, activate, export, and convert workflows.
- [ ] **P1** Define the legal boundary: FontNest reports metadata and warnings but does not guarantee that a licence permits embedding, redistribution, conversion, or team sharing.
- [x] Keep accounts, cloud sync, team libraries, marketplace behavior, font editing, and AI features outside the core release path; optional research remains separately gated below.

## 1. Verified foundation and immediate stabilization

### Shipped foundation

- [x] Scaffold the desktop app and configure SvelteKit static SPA mode with strict TypeScript.
- [x] Initialize Git and connect the GitHub remote.
- [x] Configure pnpm, Vite, Prettier, ESLint, rustfmt, Clippy, Rust 2024, and editor settings.
- [x] Exclude `src-tauri` from Vite file watching to avoid Windows rebuild contention.
- [x] Configure a restrictive CSP, frozen prototypes, minimal Tauri capabilities, and no shell permission.
- [x] Move native discovery off the command thread with Tauri async work plus `spawn_blocking`.
- [x] Generate TypeScript DTOs from Rust with `ts-rs`; generated bindings are not hand-edited.
- [x] Implement the Quiet Ledger application shell, custom title bar, navigation, catalogue, preview view, conflict view, Discover view, and Settings view.
- [x] Implement browser fixtures for frontend development without native commands.
- [x] Persist theme, density, default specimen, and saved previews.
- [x] Generate the current favicon and Tauri application icon assets from the supplied branding.
- [x] Add Google Fonts catalogue refresh tooling and a commit-pinned release manifest.

### Immediate cleanup and correctness

- [x] **P0** Route every user-selected local font through a Rust `validate_font_file` command before the WebView can load it; return an opaque preview handle rather than raw bytes or a path.
- [x] **P0** Add a durable operation journal and startup recovery before enabling managed uninstall or update. Done 2026-08-18: the ledger carries a journal (`managed_operations` and `managed_operation_steps`, schema 2) and an install writes its whole intent there before it touches the filesystem or the registry. Every target path and registry value name is resolved up front by `plan_user_font_installation`, so recovery works from a record instead of a guess about how far the run got, and `synchronous = FULL` means that record is really on the disk first. `commit_operation` inserts the ledger rows and deletes the intent record in one transaction, so `FontNest` only ever claims a font it can prove it placed. At startup `ManagedStorage` holds the writer lock and the ledger is at a schema it understands, so anything still open belongs to a run that died: `managed_recovery` undoes it before the first command can act. Undo is deliberate about what it removes. A registry value is deleted only when it still points at the exact journalled file, a file is deleted only when it is named `FontNest-`, sits in the real user font directory (checked by canonicalizing both) and is not a symlink or junction, and a step whose path the ledger already records is left alone, so a stale entry can never take away an owned font. An operation that fails three launches in a row is quarantined rather than retried forever, and both counts reach the interface through `ManagedStorageStatus` so Discover can say what was cleaned up and what was not. Tests cover the journal surviving until commit, a failed ledger write leaving the operation open, the committed-installation guard, and the retry-then-quarantine path.
- [x] **P0** Make uninstall authorization independent of editable SQLite paths: verify canonical containment, reparse-point status, managed filename, content hash, registry mapping, provider identity, and protection state. Done 2026-08-19: `managed_ownership.rs` decides this, and it never acts on a path the ledger supplied. The path is derived instead, from the provider's bundled manifest (compiled into the binary) and the per-user font directory the platform reports, using the same `managed_file_name` derivation installation used, hash segment included; the ledger's own `installed_path` is then compared against that and a disagreement is a refusal rather than something to reconcile. The rest is measured against the computer as it is now: `symlink_metadata` refuses any reparse point by attribute rather than by asking whether it is a symlink, so junctions and mount points answer too, and a second hard link refuses for the same reason; both the derived path and the font directory are canonicalized so containment settles case, short names and `..`; the declared artifact size gates a bounded read whose Git blob digest must equal the manifest's; the registry value name is recomputed from those bytes rather than read from the ledger, and the value must still resolve to the same file; and the resolved path must classify as user-installed, which is what notices a font directory pointed somewhere Windows keeps its own fonts. The proof carries the file identity taken from the handle the bytes were read through, so the removal can confirm it is acting on the file that was verified. Every one of those checks has a test that a genuine installation passes and a tampered one does not.
- [x] **P0** Bound, cancel, and page/stream the in-progress parser JSON export; do not build every codepoint and glyph into one unbounded pretty-JSON IPC string or hold catalogue state locked throughout parsing. Done 2026-08-18: every heavy section is capped (4,096 Unicode mappings, 4,096 glyph records, 2,048 codepoint ranges, 1,024 table records) with a 4 MB ceiling that rebuilds the document without its per-entry arrays rather than cutting the string into invalid JSON, and the caps are reported to the caller and written into the snapshot's `limits` so a partial list never reads as the whole face. `export_font_face_parser_json` now takes a caller-generated export ID and a `Channel`, and delivers `started` / `chunk` / `finished` (or `cancelled`) in 256 KB pieces instead of one IPC string; `cancel_font_face_parser_export` flips a `CancelToken` that the builder checks between sections and every 512 entries, and the frontend cancels when the panel closes, the face changes, or the view is destroyed. `CatalogueState::face_source` clones the `fontdb` `Source` under a short lock and the read and parse happen with the lock released, so an export no longer blocks every other font command. Concurrent exports are capped at 8 and a live export ID cannot be claimed twice. Tests cover the caps against a real 19 MB CJK collection, cancellation, the export registry, and a chunk round trip that must reassemble into parseable JSON.
- [x] **P1** Finish and verify the in-progress inspection backend: format/Clippy clean, derive the parser version, cap output, generate bindings, add frontend adapters/tests, and integrate the UI. Closed 2026-10-03. Everything but one item had already shipped and the item was never ticked: the output caps landed 2026-08-18, the bindings and the frontend adapters exist with their own tests, and the preview view has carried family details, variation axes, style lists, glyph coverage, metrics and the streamed parser snapshot for some time. What was left was the parser version, which was a hand-written constant rather than derived, so a dependency bump would have left `FontNest` reporting a parser that was no longer doing the work, in the interface and in every snapshot it writes. A test now reads the version out of `Cargo.toml` and fails if the two disagree, which is the same shape as the version drift check the repository already runs over its release pins.
- [x] **P0** Replace display-name-derived family IDs and scan-local path-derived face IDs with rename-stable, collision-resistant, database-backed IDs. Done 2026-08-18: `font_identity.rs` settles what makes two scanned fonts the same font before any summary is built. A file is identified by the record the filesystem keeps for it (volume serial number plus file index through `GetFileInformationByHandle` on Windows, device plus inode elsewhere), which survives a rename and a move within the volume and stays distinct for two byte-identical copies, so a duplicate installed in two places is still two faces and the conflict view keeps working. A face is that file identity plus its index in the file and its `PostScript` name, so a font replaced in place by a different font is correctly a different face; a family is its name normalized for case and repeated whitespace, because a family has no identity beyond its name. Every ID is the first 128 bits of a versioned SHA-256 over that key, prefixed `family:` or `face:`, so nothing leaks a path or a display name and `validate_face_id` checks one shape instead of a SHA-1 length. Ledger schema 3 adds `font_identities` (`UNIQUE(kind, identity_key)`, ID as primary key) and `resolve_font_identities` hands back the ID an identity already carries or records the derived one in a single transaction, which is what will let a later rename or an explicit family merge keep an ID that no longer matches its derivation. A derived ID already taken by a different key is a real digest collision: it is logged and the newcomer moves to a disambiguated ID rather than shadowing the row that got there first. IDs are derived rather than minted, so a session in read-only recovery produces the same IDs without writing anything, and the scan orders faces by file and index so a disambiguating ordinal means the same thing on every run. Tests cover rename stability, two copies staying separate, per-face collection IDs, in-place replacement, opacity, the ledger returning the same IDs on a second scan, the collision path, and a real scan of this machine's fonts proving every ID is well formed, unique, and identical across two scans. Saved family pins from before the change no longer match and are dropped on load.
- [ ] **P1** Replace the one-response installed catalogue with cached SQLite summaries, pagination, and ordered Channel batches.
- [x] **P0** Restore a visible WCAG 2.2 focus indicator to editable specimen, search, and wrapped text controls.
- [x] **P0** Correct light-mode tertiary text contrast for small labels and verify every foreground/surface token pairing.
- [ ] **P1** Add keyboard and assistive-technology reordering for saved previews.
- [x] **P1** Make glyph coverage truthful; never let system fallback masquerade as coverage in the selected font. Done 2026-08-18: the character grid, the glyph drawing, and the metric chart render through the selected face's own bytes under its synthetic family name with `font-synthesis: none`, so a character the face lacks is drawn as missing rather than substituted, and no cut or posture is faked. When the exact bytes cannot be loaded, a native build says the rendering is no longer authoritative instead of falling back silently.
- [x] **P1** Reconcile Tauri's `minWidth: 920` with the CSS breakpoints so Windows Snap and compact layouts are actually reachable. Done 2026-08-07: `minWidth` is 520 and `minHeight` 480, so every authored `max-width` breakpoint is reachable; `tauri-config.spec.ts` fails if a narrower breakpoint is ever added.
- [x] **P1** Make preview size controls accurate below 40px instead of clamping rendered output to 40px.
- [x] **P2** Release every dynamically loaded local `FontFace` and revoke associated object URLs when previews change or close. Done 2026-08-07: `activateLocalFontPreview` counts holders and `releaseLocalFontPreview` removes the face from the document when the last one lets go. No object URLs exist to revoke yet; provider previews still arrive as data URLs and local previews render through the `fontnest-preview` protocol, so revocation lands with the binary transport work in section 7.
- [x] **P2** Apply the resolved theme before first paint to prevent a light-theme startup flash.
- [x] **P2** Bundle the approved Geist and Instrument Serif WOFF2 assets locally with complete `@font-face` definitions and system fallbacks. Done 2026-09-29: `src/routes/fonts.css` declares twelve faces served from `static/fonts`, so the interface no longer depends on what the machine has installed. Geist is the variable build (`@fontsource-variable/geist` 5.3.0), which is what the interface actually needs: it asks for 450, 550, 650 and 750 in 70 places, and a set of static cuts would have snapped every one of them to the nearest weight. It ships upright and italic across latin, latin-ext, cyrillic, cyrillic-ext and vietnamese, each with its own `unicode-range`, so a Cyrillic or Vietnamese family name is set in the same typeface as the rest of the frame and the italic tags on italic faces are a real italic rather than a slant the renderer invented. Instrument Serif (`@fontsource/instrument-serif` 5.3.0) ships upright Regular only, which is all the design contract allows it to be. Both are OFL-1.1, with their licences beside the files and named in `NOTICE`; neither joins the user's catalogue. The display style lives once in `layout.css` as `.type-display` and reaches exactly two brand moments, no installed fonts and no conflicts found. Checked in the running app rather than from the stylesheet: the first attempt rendered the serif at panel-title size, because a bare `h2` rule in `ConflictsView` carries Svelte's scope class and so outranks a global class. Both call sites now exclude the display heading explicitly. `src/lib/typography.spec.ts` fails if a declared face has no file, if Geist loses a posture or its weight axis, or if Instrument Serif grows a style the contract does not allow.
- [ ] **P2** Announce blocking errors assertively and keep safe technical details copyable.
- [ ] **P2** Remove slider/layout animations that lag direct manipulation; remove decorative style-row entrance choreography.
- [ ] **P3** Split the roughly 2,000-line route and Discover component into feature views, stores, domain adapters, and reusable controls. The route half shipped 2026-10-03: the library was the one view still written inline while every other branch was a single component call, so it moved to `LibraryView.svelte`, taking 400 lines of markup and 850 of CSS with it, and the route dropped from 2,704 lines to 1,181. The CSS was the risky part, since Svelte scopes it per component and a selector left on the wrong side of the move fails silently: it was split rule by rule, including inside media and container queries, with keyframes following the rules that play them, and checked by comparing all 147 rules before and after for identical declarations. The store followed on the same day: the library's search, five filters, sort order, specimen mode, size and weight and display depth were eleven separate pieces of route state, which is why the view first needed a prop for each and a callback for every way of changing them. They are now one `LibrarySettings` class in `settings.svelte.ts` with 11 tests of its own, and the filter controls moved into the view, which took the view from 34 props to 22 and the route from 1,181 lines to 1,005. The 22 that remain are not settings: they are the catalogue, the eight actions that belong to the route, and the two context menus. The store deliberately does not validate a restored session, because `$lib/session` already does and a second copy of those rules would be the one that drifts. Discover is untouched, and `FontPreviewView` is now the largest file at 3,717 lines.
- [ ] **P3** Consolidate duplicated CSS, shared filter controls, specimen utilities, `AppView` definitions, and safe font-stack code. The specimen utilities and the font-stack code went into `$lib/library/` on 2026-10-03, and the weight-name table, which was declared in three files with two different meanings, became one module that states the difference: a weight a font declares keeps its number, a weight a control asks for gets the nearest standard name. Shared filter controls, `AppView` and the remaining duplicated CSS are still outstanding.
- [x] **P3** Remove the scaffold greeting command/tests and either integrate or delete the unused `FontInspector` component. Done 2026-08-07: the `greet` command, `Greeting` DTO and binding, the `invalid_name` error, and `FontInspector.svelte` are all gone.
- [x] **P3** Remove unused CSS selectors and restore a clean `pnpm lint` baseline without overwriting unrelated work. Done 2026-09-29: the line-ending decision is `.gitattributes` with `* text=auto eol=lf`, so every text file is checked out as LF whatever `core.autocrlf` says on the machine, and `endOfLine: 'lf'` states the same thing in `prettier.config.js` next to `.editorconfig`'s existing `end_of_line = lf`. `.vscode/settings.json` pins `files.eol` to a newline as well, because a new file in VS Code otherwise takes the Windows default unless the reader happens to have the EditorConfig extension installed. The repository was already all LF (166 text files, no CRLF in any committed blob); only the working tree was converted on checkout, so converting this tree to LF changed not one byte of content and the whole fix is a checkout rule. That left the four files with real formatting problems, which `prettier --write` reflowed to the 100-column width: `glyph-categories.ts` and its spec, `font-preview-accessibility.spec.ts`, and one mis-indented import in `+layout.svelte`. The three ESLint errors in `FontPreviewView.svelte` are fixed rather than silenced where silence would be wrong: `expandedGlyphCategories` is a `SvelteSet` now and mutated in place, which also drops the copy-and-reassign dance it used before. The other two are deliberate and carry a reason: the glyph outline cache stays a plain `Map` because the effect that reads it also writes it, and a reactive map would make that effect depend on its own write; and the specimen's `textContent` is written by hand because `bind:textContent` would write on every keystroke and move the caret. `pnpm lint` and `pnpm check` are both clean, and `src/lib/line-endings.spec.ts` fails if the rule, either setting, or a CRLF file ever comes back. Previously, half done 2026-08-19: `pnpm check` is at 0 errors and 0 warnings. The two dead `.section-label` rules (`ConflictsView.svelte`, `+page.svelte`) were copies of a rule that is still used in `PatchNotesView` and `SettingsView`, so deleting them changed nothing on screen. `pnpm lint` is still dirty, and not because of anything in the source: `core.autocrlf` rewrites checkouts to CRLF and Prettier wants LF, so a repository-wide `--write` would rewrite every file and bury real work. That needs a line-ending decision (`.gitattributes` plus `endOfLine`), not a formatting pass.
- [ ] **P3** Tokenize and document the intentionally dark title bar, including Windows close-button colors.
- [ ] **P3** Disable custom scrollbar styling in forced-colors mode and reconsider it on platforms where native behavior is clearer.
- [x] **P1** Add a single source of truth and CI drift check for package, Cargo, Tauri, manifest, and release versions. Done 2026-08-18: `package.json` is the source of truth and `scripts/versions.mjs` checks every copy against it — `src-tauri/Cargo.toml`, the `fontnest` entry in `Cargo.lock`, `tauri.conf.json`, the newest released `CHANGELOG.md` section and its comparison links, plus the pins that decide how a release is built (`rust-toolchain.toml` against the workflow's `toolchain:`, `packageManager` against its pnpm version, `engines.node` against its `node-version:`) and the Google Fonts manifest schema across the generator, the snapshot and `MANIFEST_SCHEMA_VERSION`. `pnpm version:set x.y.z` moves the four version files at once and deliberately leaves the changelog to a person, so the check keeps failing until the release notes exist. A `Version drift` workflow runs it on every push and pull request, the release workflow runs it again with `--tag` in place of its old inline PowerShell, and `src/lib/versions.spec.ts` covers the real repository plus fixture roots for each kind of drift. It immediately found one: the `## [0.1.4]` heading was deleted right after the tag, so everything that shipped in 0.1.4 was showing as unreleased in What's New. Restored.

## 2. Repository, governance, and developer experience

- [x] **P1** Choose and add the project licence.
- [ ] **P1** Add `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, issue templates, and pull-request templates.
- [ ] **P1** Document the architecture, trust boundaries, generated-code policy, migration policy, and platform adapter contract.
- [x] **P1** Add an automated changelog/release-note path (repo `CHANGELOG.md` plus the in-app What's New view backed by the changelog parser and remote/bundled loader).
- [ ] **P1** Add Conventional Commit guidance.
- [ ] **P1** Pin and automatically update Rust, Node, pnpm, Cargo, and JavaScript dependencies with reviewed lockfile changes.
- [ ] **P1** Verify generated Rust/TypeScript bindings in CI and fail on drift.
- [ ] **P1** Add checks for formatted code, lint, type safety, tests, licences, vulnerabilities, generated resources, and docs links. Partly shipped 2026-09-29: `frontend.yml` runs `pnpm lint`, `pnpm check` and `pnpm test` on every push and pull request, on `windows-latest` because that is the only runner that can prove `.gitattributes` still wins over `core.autocrlf`. Licences, vulnerabilities, generated-resource drift and docs links have no check yet.
- [ ] **P2** Add reproducible local developer setup scripts and a fixture mode with small, medium, and pathological catalogues.
- [x] **P1** Declare supported Node and pnpm versions through `engines`/`packageManager`, stop suppressing `svelte-kit sync` failures, and add one fail-fast local verification command. Done 2026-08-18: `package.json` declares `packageManager: pnpm@11.13.1` and `engines` (Node >=24, pnpm >=11), both checked against the release workflow by `pnpm version:check`. `prepare` is plain `svelte-kit sync` now, so a failed sync fails the install instead of being swallowed by `|| echo ''`. `pnpm verify` runs version check, `check`, `lint`, `test`, `rust:fmt`, `rust:clippy` and `rust:test` in that order and stops at the first failure. It ran red at `lint` until 2026-09-29, on line endings rather than on anything in the source; the line-ending decision above cleared that and the command passes from `version:check` through `rust:test`.
- [ ] **P2** Record architecture decision records for IDs, SQLite migrations, preview transport, activation, uninstall recovery, and provider policy.
- [ ] **P2** Add a dependency and third-party font licence inventory. Started 2026-09-29: `NOTICE` records the two interface typefaces, their copyright holders, the packages they came from and where their OFL text sits. Dependencies are still uninventoried.
- [ ] **P3** Add contributor fixtures and a documented process for legally adding test fonts.

## 3. Rust domain model and service boundaries

- [ ] **P1** Define invariant-rich domain entities with private fields and validated constructors:
    - [ ] `FontFile` — opaque ID, canonical identity, source, protection, format, size, timestamps, quick fingerprint, optional content hash.
    - [ ] `FontCollection` — TTC/OTC container identity, face count, and per-face indices.
    - [ ] `FontFace` — names, style coordinates, metadata state, collection index, axes, features, and coverage.
    - [ ] `FontFamily` — typographic/WWS grouping, aliases, localized names, and explicit user grouping overrides.
    - [ ] `ManagedInstallation` — immutable ownership proof, operation provenance, licence receipt, and current state.
    - [ ] `ActivationSession` — scope, consumers, selected faces, start/end policy, and recovery state.
    - [ ] `DuplicateGroup` — conflict kind, evidence, confidence, members, and resolution state.
    - [ ] `ProviderArtifact` — provider identity, source revision, digest, style/axes, licence, and cache state.
    - [ ] `ScanRun` and `ManagedOperation` — generation, progress, cancellation, journal state, warnings, and outcome.
- [ ] **P1** Add validated newtypes for file, collection, face, family, installation, provider, artifact, scan, operation, collection, and project IDs.
- [ ] **P1** Make opaque IDs stable across ordinary rescans and renames without exposing raw paths or display names.
- [ ] **P1** Separate native domain entities, persistence records, IPC DTOs, and view models.
- [ ] **P1** Add exhaustive enums for format, technology, source, install scope, protection reason, validation state, activation state, operation state, and conflict kind.
- [ ] **P1** Define repository, parser, scanner, platform, provider, preview, hashing, and diagnostics interfaces with deterministic test fakes.
- [ ] **P1** Keep Tauri command functions thin: validate DTOs, call an application service, map typed errors, and return bounded results.
- [ ] **P1** Add stable error codes with category, retryability, suggested recovery, safe message, internal cause, and correlation ID.
- [ ] **P1** Add progress, cancellation, timeout, and idempotency semantics to every long-running command.
- [ ] **P2** Model domain events for catalogue generation published, file changed, operation recovered, installation changed, and provider snapshot changed.
- [ ] **P2** Make invalid or incomplete states explicit rather than representing them with nullable strings and booleans.

## 4. Durable catalogue, SQLite, scanning, and watching

### Database and migrations

- [x] **P0** Replace the managed-installation ledger's ad hoc table creation with numbered, forward-tested migrations before destructive management ships. Done 2026-08-08: `managed_installations.rs` carries a numbered `MIGRATIONS` list stamped into `PRAGMA user_version`, each step committed with its version so an interrupted upgrade stays on the previous one. Migration 1 adopts pre-migration ledgers (schema 0) without touching their rows; tests cover fresh, repeated, legacy-adoption, and forward-schema runs.
- [ ] **P1** Extend the same migration system to the complete catalogue and user metadata schema.
- [ ] **P1** Normalize tables for files, collections, faces, localized names, families, axes, named instances, features, coverage, licences, provider artifacts, managed installations, conflicts, scan roots, scan runs, tags, user collections, projects, and operation journal entries.
- [ ] **P1** Add foreign keys, unique constraints, indexes, busy timeout, WAL policy, and consistent connection initialization. Partly done 2026-11-29: the ledger opens every connection the same way (WAL, `synchronous = FULL`, foreign keys, a 5-second busy timeout) and now makes every transaction `IMMEDIATE`. Scans had been failing with "database is locked" because their identity lookup read before it wrote, and `SQLite` does not wait to turn a read into a write. The rest waits on the catalogue schema in the items above.
- [ ] **P1** Add FTS5 indexes for names, aliases, PostScript names, foundries, tags, features, licences, notes, and paths where disclosure is allowed.
- [ ] **P1** Stage reconciliation into a scan generation and atomically publish only a completed generation.
- [ ] **P1** Preserve per-file parse errors and partial success without failing the complete catalogue.
- [ ] **P1** Model stale, missing, offline-volume, externally removed, and tombstoned records.
- [x] **P0** Add a single-instance/interprocess writer lock so two FontNest processes cannot mutate the catalogue or managed font state concurrently. Done 2026-08-08 on Windows: `managed_storage.rs` opens `fontnest.lock` in the application data directory with `share_mode(0)` at startup and holds the handle for the process lifetime, so a second FontNest falls into read-only recovery instead of mutating managed font state. Windows releases the handle on exit, including after a crash, so a stale lock file never locks the next launch out. The non-Windows branch only proves the directory is writable; a real advisory lock lands with the macOS and Linux adapters, which are the first builds that can mutate font state there. There is no persisted catalogue yet, so the lock covers managed font state only. Linux got its lock on 2026-12-08 with the Linux adapter: an exclusive `flock` on the same file through `rustix`, which the kernel drops when the process ends. `File::try_lock` would have needed no crate but needs Rust 1.89, and `rust-version` is 1.85. macOS still has the placeholder.
- [x] **P0** Refuse unknown forward schema versions and define tested downgrade/rollback behavior. Done 2026-08-08: a `user_version` above the supported one returns `LedgerError::SchemaTooNew` and the file is left exactly as found. FontNest never downgrades a ledger and never guesses at a schema it does not know; it fails closed into read-only recovery until a build that understands the schema runs. A test asserts the refusal keeps both the forward version stamp and the rows the newer build wrote.
- [x] **P0** Fail closed into an explicit read-only recovery mode when ledger migration, integrity verification, operation journal, or managed-root initialization fails; disable install, update, uninstall, repair, and restore commands. Partially shipped 2026-08-08: `ManagedStorage` resolves at startup and the `install_google_font` command refuses with a reason when the writer lock or ledger migration fails; Discover reads `managed_storage_status` and explains the reason instead of offering an install that will be refused. The operation journal shipped 2026-08-18, and install, import, uninstall, remove, restore and discard all refuse through the same gate as of 2026-10-01. Done 2026-12-06: the three paths that were left now end in the same mode. The ledger is verified at every start (`integrity_check`, `foreign_key_check`, then the tables and columns this build reads, a list a test holds to what the migrations build), and one that fails is `LedgerDamaged` and left as found. The per-user font folder and the quarantine are checked before anything moves through them (`ManagedFolderUnusable`): the font folder has to resolve to somewhere removal would accept a font from, and the quarantine has to be a plain folder, not a file or a link. Startup recovery returns a ledger failure instead of logging it, so a journal that cannot be read, an entry that cannot be closed after its undo and an attempt that cannot be counted each leave the session read-only with the entry still in the journal. Discover names both new reasons. Not part of this: who owns those folders and who may write to them (§19), and any way back from a damaged ledger (the next item).
- [x] **P0** Add managed-ledger integrity verification, rotating backup, recovery preview, and reconciled restore that never blindly treats restored paths as ownership proof. Integrity verification shipped 2026-12-06 with read-only recovery (the item above): every start checks structure, foreign keys and shape, and a damaged ledger is refused and kept. Done 2026-12-06: the rest shipped as one thing, rebuilding the ledger. `ledger_backup.rs` saves a checked copy of the ledger after every managed operation and keeps the newest from each of the last four sessions. When the ledger is damaged, Settings offers a rebuild, and `ledger_rebuild.rs` works out what it would record before anything is written: each row of the newest sound copy is put to the proof a removal demands (`authorize_uninstall`) and left out if it fails, so a copy only suggests what to check and an edited one cannot point the ledger at another file. The person sees the counts, and confirming sends back the plan's ID, so a computer that changed in between is refused rather than recorded differently. The new ledger is built from this build's migrations, checked, and swapped in while the damaged one is moved untouched into `ledger-damaged/`. A swap that is cut short is finished by the next start. The session then runs the startup checks again and is writable without a restart. Three decisions were the user's. The damaged ledger is moved aside rather than left in place, which reworded invariant 23. A rebuild is offered even when no saved copy is sound. And a font in the font folder that no row lists is adopted when the file alone proves it (`authorize_adoption`: a `FontNest-<digest>-` name its own bytes match, with every other check a removal makes), which widened invariant 8 to say so. It was not called restore because nothing is restored: no journal entry is carried over, since recovery would undo it against a computer that has moved on, and no font is touched. Not done: a set-aside copy that no saved copy lists is not looked for, and adopted rows have no licence path.
- [ ] **P1** Add catalogue rebuild-index, salvage, WAL checkpoint, vacuum, cache reset, last-known-good generation, and corruption-recovery workflows.
- [ ] **P1** Preserve tags, collections, notes, projects, and managed ownership proof when rebuilding derived catalogue data.
- [ ] **P2** Expose schema version, database size, generation, health, and pending recovery work in diagnostics.

### Cached-first discovery and reconciliation

- [ ] **P1** Show cached family summaries first, then reconcile filesystem and platform state in the background.
- [ ] **P1** Record canonical path, platform file ID/inode where available, size, modified time, creation time, face count, and a quick fingerprint.
- [ ] **P1** Parse only new/changed files; remove or mark missing files without discarding user metadata.
- [ ] **P1** Defer BLAKE3, glyph coverage, script coverage, axes, features, and deep table inspection until needed or idle.
- [ ] **P1** Enumerate every face in TTC/OTC collections.
- [ ] **P1** Replace path-substring provenance with platform-native enumeration and protection metadata.
- [ ] **P1** Distinguish installed, active, disabled, missing, shadowed, protected, FontNest-managed, externally managed, preview-only, provider-available, and offline states.
- [ ] **P1** Handle Unicode normalization, case folding, long paths, non-UTF-8 paths where supported, hardlinks, symlinks, junctions/reparse points, network shares, removable media, inaccessible files, and locked files.
- [ ] **P1** Handle cloud-placeholder files (OneDrive Files On-Demand and similar): detect dehydrated placeholders, never trigger mass hydration during a scan, and label cloud-only fonts distinctly instead of treating them as missing.
- [ ] **P1** Add user-configurable watched folders, project folders, one-time scan roots, and exclusion rules.
- [ ] **P1** Debounce watcher storms and reconcile rename pairs as one change.
- [ ] **P1** Detect OS registration and font-cache changes in addition to directory changes.
- [ ] **P1** Add scan generation IDs, cancel, pause/resume, retry, partial-success warnings, and manual full rebuild.
- [x] **P1** Prevent concurrent full scans and conflicting reconciliation with single-flight coordination. Done 2026-11-29: `CatalogueScans` in `commands.rs` lets one scan run at a time, and a request that arrives during it gets its result rather than starting a second scan. We chose sharing over queueing one more scan, so a rescan asked for mid-scan, even right after an install, can return the catalogue from before it. Reconciliation will run inside the scan once the catalogue is stored, so it is covered by the same rule. Revised 2026-11-30 for one case: when a managed operation ends it expires the running scan, so a rescan asked for after it gets one more scan instead of the older result. Requests still share in every other case. Queueing several removals in Settings made the stale answer ordinary rather than rare.
- [ ] **P2** Add scan history and a calm “new, changed, removed since last scan” summary.
- [ ] **P2** Add a “why is this font here?” provenance trail.
- [ ] **P2** Let users temporarily disconnect slow/network roots without losing their catalogue metadata.
- [ ] **P2** Let a person point a scan root at its new place when its folder has moved or its drive letter has changed, and keep the tags, notes, collections and saved previews of the fonts in it attached, instead of treating every font as removed and then found again.

### Scalable IPC and scheduling

- [ ] **P1** Stream scan begin, batch, progress, warning, complete, and cancelled messages through a Tauri Channel.
- [ ] **P1** Query, filter, sort, facet, and page in Rust/SQLite instead of shipping every face to JavaScript.
- [ ] **P1** Return minimal family summaries and load face/file details on demand.
- [ ] **P1** Add backpressure and bounded queues between discovery, stat, parse, hash, persistence, and IPC stages.
- [ ] **P1** Use bounded I/O work and a separate bounded CPU pool for parsing and hashing.
- [ ] **P1** Prioritize visible-family metadata and explicit user requests over background enrichment.
- [ ] **P1** Track cancellation latency and avoid locks across awaits or unbounded `spawn_blocking` work.

## 5. Font formats, parsing, metadata, and diagnostics

### Format matrix

- [ ] **P1** Inspect and preview desktop SFNT fonts: TTF, OTF, TTC, and OTC.
- [ ] **P1** Inspect and preview web fonts: WOFF and WOFF2; keep them preview-only until an explicit conversion workflow is approved.
- [ ] **P1** Extend the local validation boundary to WOFF and WOFF2. Decode the container to SFNT bytes in Rust, under the same resource limits, before `validate_font_file` parses it, so decoded bytes still cross the trust boundary and preview through the `fontnest-preview` protocol. Keep them preview-only (no install/convert). Local import is SFNT-only today (`ttf`/`otf`/`ttc`/`otc`) because `ttf-parser` cannot read compressed containers. Crate options researched 2026-07-19: WOFF v1 is per-table zlib and is decodable with `flate2` or `allsorts`; for WOFF2 the choices are the pure-Rust `woff2` crate (`convert_woff2_to_ttf`, decode-only, but does not yet handle `hmtx` table transforms so it rejects some real fonts), `woofwoof` (wraps Google's reference WOFF2 C++ decoder with pure-Rust brotli, most correct but adds a C++ build step), or `allsorts` (pure Rust, parses WOFF and WOFF2 fully but pulls in a large shaping/subsetting dependency). Decode to SFNT then reuse the existing `local_fonts` validator; do not add a second parser path.
- [ ] **P1** Support TrueType outlines, CFF, CFF2, static fonts, variable fonts, and named instances.
- [ ] **P1** Detect COLR/CPAL v0/v1, SVG, sbix, CBDT/CBLC, bitmap strikes, and emoji/symbol fonts.
- [ ] **P1** Validate every face in a collection, not only face index zero.
- [ ] **P2** Inspect legacy Type 1, dfont, suitcase, or bitmap formats read-only only where a maintained parser and legal fixture corpus exist.
- [ ] **R&D** Evaluate safe conversion of unsupported legacy formats on a work-on-copy basis; never silently mutate originals.
- [ ] **P1** Never infer safety or capability only from an extension; validate the container signature and table directory.

### Names and descriptive metadata

- [ ] **P1** Preserve legacy, typographic/preferred, WWS, full, PostScript, unique, and localized family/subfamily names.
- [ ] **P1** Record version strings plus normalized comparable versions.
- [ ] **P1** Record manufacturer, designer, foundry/vendor ID, description, copyright, trademark, vendor/designer URLs, licence text, and licence URL.
- [ ] **P1** Read OS/2 embedding permissions and explain install, preview, print, editable embedding, restricted embedding, conversion, and redistribution implications without legal guarantees.
- [ ] **P1** Record weight, width/stretch, slant, italic angle, fixed-pitch state, PANOSE, IBM family class, Unicode ranges, and code pages.
- [ ] **P1** Record units per em, ascender, descender, line gap, cap height, x-height, underline, strikeout, caret metrics, advances, and bounding box.
- [ ] **P1** Record glyph count, cmap subtables, scripts, inferred languages, variation sequences, and missing/replacement-glyph behavior.
- [ ] **P1** Parse `fvar`, `avar`, `STAT`, named instances, registered/custom axes, and axis flags.
- [ ] **P1** Parse GSUB/GPOS scripts, languages, feature tags, kerning, ligatures, alternates, numeral features, small caps, mark positioning, and vertical layout.
- [ ] **P1** Parse GDEF, BASE, JSTF, VORG, legacy `kern`, vertical metrics, MATH constants/glyph construction, and `meta` records for specialist inspection.
- [ ] **P1** Record color palettes, color-font versions, bitmap strikes, hinting technology, `gasp`, table checksums, DSIG/signature status, and modification fingerprints.
- [ ] **P1** Finish the current Phase-1 Rust parser snapshot for core metrics, names, variation axes, table records, Unicode mappings, and glyph advances/bounds; persist or page the useful results instead of returning one unbounded document.
- [ ] **P2** Build a bounded expert OpenType viewer/export UI over the Rust parser snapshot.
- [ ] **P2** Track parser/enrichment version so derived metadata can be invalidated after upgrades.

### Validation and font-system diagnostics

- [ ] **P0** Enforce file, face-count, table-count, offset, decompression, memory, CPU-time, and output-size limits for untrusted fonts.
- [ ] **P0** Validate table bounds/overlaps, collection integrity, required names, control characters, checksums where applicable, and selected provider metadata.
- [ ] **P1** Classify corrupt, truncated, malformed, oversized, suspicious, unsupported, and partially readable fonts with actionable reasons.
- [ ] **P1** Add an explicit quarantine/review path; never register a font that only partially validated.
- [ ] **P1** Add font-system health checks for registered-but-missing files, unregistered files, stale registry entries, broken collections, corrupt fonts, and cache problems.
- [ ] **P1** Add safe repair recommendations and restore points; never silently edit OS state.
- [ ] **P2** Integrate optional FontBakery-style quality checks or a compatible local validator behind a clearly labelled expert workflow.
- [ ] **P2** Add plain compatibility notes to the inspector, each one measured from the file: whether the embedding bits let the font into a PDF, whether its styles will group as one family in application font menus (style linking and the legacy name records), whether the hhea, typo and win vertical metrics agree (applications read different ones, so line height differs between them when they do not), and whether the operating system will register the format at all. Say what was measured and promise nothing about a particular application.
- [ ] **R&D** Evaluate parser isolation in a constrained helper process before registering arbitrary third-party fonts with the OS.

## 6. Identity, grouping, search, filters, and catalogue views

### Identity and family grouping

- [ ] **P1** Include file identity and collection face index in local face identity.
- [ ] **P1** Reconcile stable identity across rename, move, watcher events, duplicate paths, and external changes.
- [ ] **P1** Group with typographic family/subfamily first, then WWS and legacy fallbacks; do not group solely by the first display family name.
- [ ] **P1** Preserve localized names and aliases without creating duplicate families.
- [ ] **P2** Allow explicit user merge/split/alias overrides and make them reversible.
- [ ] **P2** Explain why faces were grouped and flag ambiguous naming metadata.
- [ ] **P2** Suggest merges for families that naming has split (one design under two slightly different family names), with the evidence shown, as a suggestion the person accepts or dismisses. It uses the reversible merge above and never merges by itself.

### Search and discovery inside the local catalogue

- [ ] **P1** Add fuzzy, token, prefix, quoted-phrase, negation, diacritic-insensitive, Unicode-normalized, and locale-aware search.
- [ ] **P1** Search family/subfamily, localized names, PostScript name, filename, foundry, designer, licence, version, path, tags, notes, features, and Unicode characters.
- [ ] **P1** Add structured search tokens for format, source, state, weight, width, style, variable, color, monospaced, script, language, feature, glyph, conflict, duplicate, and update status.
- [ ] **P1** Add filters for weight range, italic/oblique, width/stretch, static/variable, color/bitmap, collections, format, foundry, licence, version, location, scope, protected state, recent changes, corruption, exact duplicates, and semantic conflicts.
- [ ] **P1** Add facets with result counts and match highlighting.
- [ ] **P1** Add sorts for name, recent install/change/view, file size, glyph count, foundry, version, axes, conflict severity, and custom order.
- [ ] **P2** Add expert metric filters for x-height, cap height, proportion/width, density, and other measurable classification traits when normalized data is available.
- [ ] **P2** Add a consumer-grade visual classification browse (serif, sans-serif, slab, script/handwriting, monospaced, display, symbol) derived locally from PANOSE, OS/2, and post table data, with visible confidence and reversible manual correction.
- [ ] **P2** Add recent search history, saved searches, and smart collections backed by reusable predicates.
- [ ] **P2** Add “find fonts covering this pasted text, Unicode range, script, or language.”
- [ ] **P2** Add a coverage-aware fallback-stack builder.
- [ ] **P2** Add filters measured from the outlines where no table states them: stroke contrast (low, regular, high), the default figure style (lining or old-style), and backslant, beside the x-height filter above. Label each choice with a small drawing of what it means, since the words say little to someone who has not studied type.
- [ ] **P2** Add filter controls for the number of styles in a family and for the OpenType features a font carries (small caps, stylistic sets, tabular figures, fractions, swashes), not only as search tokens.
- [ ] **P3** Let people pin the filters they use most to the filter row and put them in their own order.
- [ ] **P3** Add a shuffled order, for looking through a large library without always starting at A.
- [ ] **R&D** Evaluate classifying from the outlines themselves with a small model that runs on the computer, for the many fonts whose PANOSE and OS/2 data is empty or wrong. Go down to the kind (didone, geometric, humanist, transitional, slab, handwritten, stencil, pixel), show the confidence, leave a font unclassified below a threshold rather than guess, and keep every result correctable by hand. No font bytes leave the device.

### Catalogue presentation and selection

- [ ] **P1** Replace progressive 120-family windows with true variable-height virtualization and stable scroll anchoring.
- [ ] **P1** Load only visible plus overscan preview faces and keep a bounded byte-aware LRU.
- [ ] **P1** Preserve focus, selection, scroll, and expanded rows during incremental reconciliation.
- [ ] **P1** Add specimen, compact list, metadata table, and coverage-focused views.
- [ ] **P2** Add resizable/reorderable columns and persist visibility and widths.
- [ ] **P1** Add multi-selection, range selection, “select all filtered,” and safe bulk actions.
- [ ] **P1** Add keyboard-complete roving focus that works across virtualized content.
- [ ] **P2** Group by family, foundry, source, folder, collection, tag, script, or status.
- [ ] **P2** Label system, protected, user, preview-only, FontNest-managed, provider-managed, shadowed, and unavailable records explicitly. Partially shipped 2026-07-22: every face carries a `FontOrigin` (system default, all users, current user, unknown), families report mixed origins, and the label appears in the library list, inspector, preview view, and Conflicts view. Preview-only, FontNest-managed, provider-managed, shadowed, and unavailable states are still unlabelled.
- [x] Mark variable families in the library, preview view, and style lists, and expose a Technology filter (variable/static) plus a `variable` search term.
- [x] Replace the row of filter dropdowns in Library and Discover with one Filters popover carrying an active-filter count, keep Sort separate, and move active-filter chips next to the search box.
- [x] Add a library toolbar Weight slider that redraws every specimen (static families snap to their nearest available weight, variable families move through their range) with Reset all returning to Regular.
- [ ] **P2** Add quick actions for preview, compare, favorite, collect, copy identifier, reveal, export metadata, activate, and managed uninstall.
- [ ] **P3** Add a calm library overview: family/face counts by format, source, foundry, static/variable, color capability, and disk usage, presented as archival summary rather than a dashboard.
- [ ] **P2** Add accessible result counts, `aria-busy`, and virtualized-list semantics without flooding screen readers.
- [ ] **P2** Add a card grid beside the list: one card per family, as many columns as the window fits, with the pointer or the arrow keys stepping through a family's styles on its card. Choosing a style on a card makes preview, copy and save act on that style alone.
- [ ] **P2** Let the specimen in the list wrap as running text at a chosen measure (narrow, medium, wide), so rows can be compared as paragraphs and not only as one line.
- [ ] **P2** Show a family that has no Latin letters in a script it does cover. Choose the default specimen from the font's own coverage, so an Arabic, Devanagari or symbol font is not drawn as its Latin name in a fallback face.
- [ ] **P3** Scale down a specimen whose ascenders or descenders reach past its row, and mark that it was scaled, instead of clipping it.
- [ ] **P3** Keep group headers in view while a grouped list scrolls, with keys for the previous and next group, and add classification and date added to the ways to group.
- [ ] **P3** Change specimen size with Ctrl+scroll and a touchpad pinch, step through saved specimen texts from the keyboard, and paste the clipboard as the specimen with one key when focus is not in a field.

## 7. Exact preview infrastructure and specimen workspace

### Trusted exact-face preview transport

- [x] **P0** Serve local and provider bytes through a scoped internal protocol keyed only by opaque face/artifact IDs. Done 2026-08-19: provider bytes now take the same route the local ones already took. `prepare_google_font_preview` verifies the artifact against the bundled manifest's digest, parses it with the installer's validator, registers it in `PreviewStore` and returns a `fontnest-preview` URL; the bytes never enter the IPC response, so nothing about a provider preview is different from a local one at the boundary. The registration key is the artifact's Git blob digest, which makes the store content addressed for provider fonts: asking for a family a second time answers with the handle already held instead of a second resident copy, and reuse refreshes the entry so a font still on screen is not the next one evicted. `font-src` in the CSP no longer allows `data:`, and `tauri-config.spec.ts` fails if it is ever added back, so a font that arrives as text in the page cannot render even if a future change tries to send one. The `base64` crate is gone from the dependency tree with its last caller. Partially shipped 2026-08-18: user-selected files and every scanned installed face went through `fontnest-preview` keyed by opaque handle (`preview_font_face` resolves a face ID to validated bytes inside the backend).
- [x] **P0** Use synthetic preview family names so duplicate installed families cannot resolve to the wrong OS-selected face. Done 2026-08-18: face-exact surfaces in the preview render under the `FontNestPreview-*` family the backend mints per registration, so no family-name lookup reaches the OS. The tester and the weight rows still use the installed family name on purpose: they compare cuts across a family, and only a variable family renders from its file.
- [x] **P0** Include collection face index and optional variation coordinates in preview resolution. Done 2026-08-18: `extract_face_sfnt` rebuilds the requested face of a `.ttc`/`.otc` as a standalone SFNT (own table directory, per-table checksums preserved, `head.checkSumAdjustment` recomputed, `DSIG` dropped) before registration, because a `FontFace` in the web view can only load face zero. Tested against a real four-face collection for identical glyph counts, PostScript names, and per-codepoint coverage. Variation coordinates ride on the loaded face through `font-variation-settings`; the face registers with a `1 1000` weight range so the axis drives the render instead of a synthetic bold.
- [x] **P0** Never accept a frontend path or return a raw filesystem path as preview authority. Done 2026-08-18: the preview view no longer round-trips through `font_face_file_path` + `validate_font_file`; it calls `preview_font_face` with the opaque face ID and the path never leaves the backend. `font_face_file_path` remains only for the user-initiated Copy file path and Show in file manager actions.
- [ ] **P1** Add MIME, byte-size, cache, request-rate, origin, window-label, and cancellation controls to the protocol.
- [x] **P1** Replace provider Base64 IPC/data URLs with binary/object-URL-backed transport. Done 2026-08-19: the provider preview response carries a `fontnest-preview` URL instead of a Base64 data URL, so the bytes are fetched from the backend rather than encoded into the response and held in the document. An object URL is not needed on top of that: the protocol already serves the bytes without the page ever holding them.
- [ ] **P1** Add single-flight requests, visible/overscan priority, queued-work cancellation, and a bounded byte-aware memory/disk cache.
- [ ] **P1** Add cache quota, expiry, orphan cleanup, manual clear, and low-disk behavior.
- [ ] **P1** Detect fallback/tofu and explicitly state when the selected face did not render.
- [ ] **P2** Evaluate on-demand preview subsetting for very large CJK/color fonts only after measurement.

### Specimens and proofing

- [ ] **P1** Build a fuller "preview a font file" dialog. The shipped one shows a single specimen line, the container format, and a face list. It should let the user edit the specimen text inline, change size, tracking, line height, and alignment, preview every face in the file under its own style instead of only face zero (needs collection face index in preview resolution), drive variable axes and named instances, toggle OpenType features, inspect glyph coverage and metrics, switch between waterfall and paragraph layouts, copy the reproducible CSS declaration, and continue into installing the file. Keep the trust boundary unchanged: everything still renders from validated bytes served by opaque handle.
- [ ] **P1** Add built-in specimens for family name, pangram, paragraph, headline, UI copy, numerals/currency, code, punctuation, diacritics, and multilingual text.
- [ ] **P1** Add waterfall, paragraph, poster, type scale, UI component, code editor, print proof, and custom multi-block layouts.
- [ ] **P1** Let users add, duplicate, rename, reorder, save, import, and export specimen blocks/presets.
- [ ] **P1** Add numeric size plus px/pt/rem units, tracking, line height, measure, word spacing, alignment, case, direction, writing mode, and columns.
- [ ] **P1** Add restrained text/background color controls and print-safe modes.
- [ ] **P1** Select face, weight, width, slant, and style independently.
- [ ] **P1** Remember controls per family and offer an explicit reset to defaults.
- [ ] **P1** Add calm load/error/retry states that never silently substitute a fallback.
- [x] **P2** Debounce preference writes instead of persisting on every specimen keystroke. Done 2026-08-07: typing coalesces into one write after 400ms and flushes on `pagehide`/hidden; discrete actions still persist immediately.
- [ ] **P2** Export specimen sessions as JSON and proof sheets as PNG/PDF/print.
- [ ] **P2** Add dynamic language-aware pangrams, bidirectional samples, vertical writing, and custom specimen libraries.
- [ ] **P2** Add classic kerning and spacing proof texts (kern-king-style pair strings and spacing samples) to the built-in specimen library.
- [ ] **P3** Add underline, strikethrough and outlined text to the specimen controls, drawn at the position and thickness the font itself declares, so the result shows the font's own values and not the browser's.
- [ ] **P3** Preview specimen text over a user-supplied local image backdrop for poster and photography proofing; the image never leaves the device.
- [ ] **P3** Auto-refresh preview-only fonts when the underlying file changes on disk so type designers can iterate on work-in-progress fonts, with every reload still crossing the Rust validation boundary.
- [ ] **P3** Add pixel/DPI rendering tests and optional WebView-versus-native rendering comparison.

## 8. Variable fonts, OpenType features, glyphs, and color fonts

### Variable-font controls

- [ ] **P1** Add sliders and numeric input for every supported axis with min/default/max and reset.
- [ ] **P1** Support named instances, `STAT` names, `avar` mappings, registered-axis labels, custom-axis tags, and hidden axes.
- [ ] **P1** Link or unlink registered weight/width/slant/italic/optical-size controls from generic preview controls.
- [ ] **P1** Save named coordinate presets and copy CSS `font-variation-settings`.
- [ ] **P2** Add restrained axis animation/proofing with pause, speed, range, export, and reduced-motion compliance.
- [ ] **P2** Add two-axis maps and controlled axis sweeps for exploring interactions between variable dimensions.
- [ ] **P2** Compare static faces, named instances, and arbitrary variable coordinates.

### OpenType feature and shaping controls

- [ ] **P1** Show only features supported by the selected face/script/language.
- [ ] **P1** Add controls for kerning, standard/discretionary/historical ligatures, small/petite caps, fractions, ordinals, superscripts/subscripts, numeral style/width, swashes, contextual alternates, character variants, and stylistic sets.
- [ ] **P1** Expose human-readable names while preserving four-character tags for experts.
- [ ] **P1** Select shaping script, language, direction, and vertical orientation where supported.
- [ ] **P1** Copy CSS `font-feature-settings`, higher-level CSS properties, and the complete reproducible preview declaration.
- [ ] **P2** Inspect ligature substitution, GSUB/GPOS lookup effects, kerning pairs, alternates, and mark positioning.
- [ ] **P2** Use a deterministic shaping engine such as rustybuzz/HarfBuzz for diagnostic glyph runs and compare its output with WebView/platform shaping where useful.

### Glyph and Unicode browser

- [ ] **P1** Parse the real cmap and display actual glyph and Unicode coverage.
- [ ] **P1** Build a virtualized glyph browser grouped by script, block, category, and plane.
- [ ] **P1** Search by character, scalar/code point, Unicode name, glyph name, glyph ID, block, script, and category.
- [ ] **P1** Filter assigned, unassigned, private-use, combining, color, alternate, and missing glyphs.
- [ ] **P1** Show Unicode name/sequence, glyph ID, advance, side bearings, bounds, components, anchors, and variation information.
- [ ] **P1** Copy character, Unicode notation, HTML entity, CSS escape, UTF-8/UTF-16 values, or glyph name.
- [ ] **P2** Export a selected glyph as SVG or PNG artwork and copy it to the clipboard, surfacing the embedding-permission and licence warning before export.
- [ ] **P1** Add “paste text to test coverage” with an exact missing-character report.
- [ ] **P1** Add complex-shaping specimens for Arabic, Indic scripts, combining marks, vertical text, bidirectional text, and variation selectors.
- [ ] **P2** Add confusing-character proof sets such as `I/l/1`, `O/0`, quotes, punctuation, currencies, and diacritics.
- [ ] **P2** Compare language/script/glyph coverage between fonts and export character maps.
- [ ] **P1** Use grid/roving-tabindex semantics and meaningful accessible glyph labels without thousands of tab stops.
- [ ] **P3** State which Unicode version the glyph browser's names, blocks and scripts come from, and keep that data current.

### Color, emoji, metrics, and outlines

- [ ] **P1** Preview COLR/CPAL, SVG, CBDT/CBLC, sbix, bitmap strikes, palettes, and emoji sequences accurately.
- [ ] **P1** Add palette selection and show whether palettes are light/dark/usability variants.
- [ ] **P2** Add baseline, x-height, cap height, ascender, descender, line-box, side-bearing, advance, and bounds overlays.
- [ ] **P2** Add zoomable outline inspection with components, points, anchors, and hinting indicators without becoming a glyph editor.
- [ ] **P2** Export metrics, palette, feature, and coverage reports.

## 9. Duplicates, conflicts, versioning, and repair

- [ ] **P1** Distinguish same-file aliases, hardlinks, exact byte duplicates, canonical equivalents, duplicate PostScript names, family/style conflicts, version conflicts, registration conflicts, variable/static overlap, and benign multi-file families.
- [ ] **P1** Use BLAKE3 for exact local hashes; retain provider Git SHA values only as provider provenance.
- [ ] **P1** Include width, slant, axes, named instances, PostScript name, version, foundry, file identity, coverage, and collection index in semantic signatures.
- [ ] **P1** Detect OS shadowing/precedence where only one conflicting face is actually selected.
- [ ] **P1** Store conflict evidence and confidence rather than one `has_conflict` boolean.
- [ ] **P1** Show every member with full metadata, hash, path, source/scope, ownership, protection, validation, and current registration.
- [ ] **P1** Add exact-face specimen, version, metadata, outline, and coverage comparison before resolution.
- [ ] **P1** Recommend a preferred copy based on protection, ownership, version, integrity, format, coverage, licence, and source, with the reasoning visible.
- [ ] **P1** Never offer destructive resolution for protected, system, package-owned, unproven, or externally managed files.
- [ ] **P1** Add dry run, choose-which-to-keep, ignore/acknowledge, bulk resolve, notes, audit receipt, and reversible quarantine/restore.
- [ ] **P1** Recalculate affected groups incrementally after file or registration changes.
- [ ] **P2** Add outline/glyph-content divergence detection for same-name versions.
- [ ] **P2** Export conflict and font-system health reports.
- [ ] **P2** Add rule-based selection inside a duplicate group: pick the extra copies that are older versions, smaller files, named like a copy ("copy", "(1)") or not in use, and show how many files and how much space the choice covers before anything happens. Selecting is all it does. Removal stays the reviewed, reversible path and reaches only copies FontNest can prove it installed; every other copy is listed with a way to reveal it.
- [ ] **P2** When a duplicate is resolved, carry its favourite mark, tags, notes, classification and collection memberships over to the copy that is kept.
- [ ] **R&D** Evaluate explainable visual similarity using local PANOSE, metrics, coverage, and outline features.

## 10. Local import, managed install, update, uninstall, and activation

> [!note] Fonts imported from this computer, 2026-09-30
> An imported font has no bundled manifest behind it, which is what the ownership proof normally
> derives a file name and digest from. `managed_ownership.rs` gained a second source of expectation
> for them: the name `FontNest` gave the file carries the first twelve characters of the digest of
> the bytes it was installed from, so a file in the per-user font directory whose own name states
> what its contents hash to is making a claim only `FontNest` writes. Weaker than a manifest,
> deliberately, because nothing stronger exists for a file off somebody's own disk; what it still
> guarantees is that only a file in that directory, under a name `FontNest` derived, holding bytes
> that hash to what the name says, registered under a value recomputed from those same bytes, can
> ever be proven. Removing an imported font from inside the application is not wired up yet, so
> that proof is currently exercised only by its tests.

### Import and preflight

- [ ] **P1** Add trusted file, multi-file, folder, watched-folder, and drag/drop import. Partly shipped 2026-09-30: single files, several files at once, and a chosen folder all import. The folder search is bounded (four levels, 500 files, never through a link), because pointing at a downloads folder should not turn into reading a drive. Watched folders are not built. Drag and drop is not either, and not by oversight: `tauri.conf.json` sets `dragDropEnabled: false` on purpose so HTML drag and drop stays available for reordering saved previews, and `tauri-config.spec.ts` asserts it. Turning it on to collect dropped paths would break that, so a drop will have to read the bytes in the web view and hand those over instead, which is a different mechanism from the path-based one built here.
- [ ] **P1** Add staged ZIP/archive import with entry-count and expanded-size caps plus traversal, absolute-path, symlink, reparse-point, and archive-bomb defenses.
- [x] **P1** Distinguish preview-only, installable, unsupported, corrupt, duplicate, and conflicting files before mutation. Done 2026-09-30 apart from conflicting: `local_import.rs` returns one of eight verdicts per file, decided from the bytes rather than the extension. Installable, already installed (by content digest, so the same font under a new name is still the same font), chosen twice within one selection, preview only (a real font in a format Windows does not install from a file, which is collections and web fonts), unreadable, too large, owned by the operating system, and missing. Conflicting, meaning a family and style already installed from somewhere else, is not among them: it needs the scanned catalogue rather than the file, and it is advice rather than a safety decision, so it was left for the pass that has the catalogue to hand.
- [x] **P1** Support TTC/OTC face review and make collection installation semantics explicit. Done 2026-09-30, by being explicit that they are not installed: a collection's faces are all read and reported, and the verdict is preview only. Windows registers the faces in a collection together under names taken from inside the file, which is a different operation from installing one face, and guessing at it would install something nobody chose.
- [x] **P1** Show a preflight plan with faces, versions, licences, embedding rights, conflicts, destination, expected bytes, and protected boundaries. Done 2026-09-30 apart from conflicts, as above: the review names every face with its family, style, version, PostScript name, weight and glyph count, the licence description and URL the font states about itself, the OS/2 embedding permission in words, the file's size, the exact name it would be installed under, and for anything refused, which boundary refused it. Nothing is written until somebody says so.
- [x] **P1** Validate selected metadata against parsed bytes instead of trusting filenames or frontend labels. Done 2026-09-30: every verdict, every name and the install target are derived by parsing the file. Paths arrive from the interface because a person chose them in a dialog, and they are treated as a question: the review answers it, and the import asks the whole question again from the files themselves, so a file that changed between being reviewed and being imported is refused rather than installed on an older reading.
- [ ] **P1** Add per-file and batch progress, cancel, retry, partial-success reporting, and final audit summary. Partly shipped 2026-09-30: every file is reported on its own, and one that fails does not undo the ones that worked, because importing twenty fonts and losing nineteen to the twentieth is not a service to anybody. The result says what was installed and what was not, with the reason. Streaming progress, cancelling a run in flight, and retrying one file are not built: an import of a few dozen files is fast enough that none of them have been missed yet.
- [ ] **P1** Offer atomic-family and best-effort-batch policies explicitly.

### Crash-safe managed operations

- [x] **P0** Write a journal entry before filesystem, registry, platform, or database mutation. Done 2026-08-18 for install, the only managed operation that exists today; update, uninstall, and repair adopt the same `begin_operation` / `commit_operation` pair as they land.
- [ ] **P0** Model prepared, staged, registered, committed, rollback-needed, failed, recovered, and abandoned states. Extended Done 2026-08-19: the journal now carries uninstall as well as install, with each step recording where the file is being set aside, so an interrupted removal is restored at the next launch instead of undone in the wrong direction. Partly done 2026-08-18: an operation is open or quarantined, which is enough to decide whether to undo it. The finer states arrive with update, uninstall, and repair, which can fail in more ways than "undo everything".
- [x] **P0** Recover interrupted install/uninstall/update/repair operations on startup. Done 2026-08-18 for install. `managed_recovery::recover_interrupted_operations` runs once the writer lock is held and the ledger is trusted, undoes every open operation, and is idempotent, so a partly recovered run is simply finished at the next launch.
- [ ] **P0** Surface rollback failures and create a repair task rather than discarding them.
- [x] **P0** Add per-artifact locks and idempotency keys so concurrent operations cannot race. Done 2026-11-30, with one queue for the whole computer instead of a lock per artifact. Fonts are not independent here: two different fonts can want one registration name, and one file imported from disk and installed from Google Fonts wants one path (both name it from the same Git blob digest), so a per-artifact lock would have missed the collisions that matter, and the work it would have let run in parallel is a file copy and a registry write. `OperationQueue` (`managed_operations.rs`) hands the turn on in the order it was asked for, and `begin_operation` takes the `OperationTurn` only the queue can make, so an operation that skipped the queue does not compile. The queue alone was not enough: an operation that failed and could not be undone stays open until the next launch, which then acts on it, and anything started on the same font in between would have had the ground moved under it. So the journal also refuses an entry naming a path, registration name or set-aside copy an open entry holds, in the same transaction; an entry recovery has given up on holds nothing, or the font would be unmanageable for good. Downloads and file reading moved in front of the turn, and what the ledger holds is asked again behind it. Idempotency is by font and copy rather than by a stored key per click: the web view never retries by itself, so a repeat is always somebody asking again, and the state answers it (already removed, already put back, already deleted). What a font ID could not tell apart is two set-aside copies of one font, so Put back and Delete name the copy too, and a Delete confirmed for one copy can never reach a newer one. Three things came with it. Settings used to drop clicks on other fonts while one was busy, so the queue would have been invisible there; rows are now busy on their own. A rescan after an operation could be handed the result of a scan that started before it, which queueing would have made ordinary, so `SingleFlight` runs can expire. And the updater, which ends the process, takes a turn before it installs. Worth knowing: the first version of the import tests aimed at the real font folder, and breaking the check on purpose to see them fail installed a font on the machine running them. They now aim at a target that is already occupied.
- [ ] **P0** Use unique same-directory staging, durable rename where supported, stale-stage cleanup, and exact permitted-root containment. Partly done 2026-11-29: an install now stages its bytes beside the font as `.<file name>.<digest of the operation ID>.tmp`, unique per operation, and startup recovery deletes that copy after a crash mid-write, working its name out from the journal once the installed path has passed `is_managed_installation_path`. A durable rename (`MoveFileExW` with write-through) is still open, and so is cleaning up copies an earlier build named after its process ID.
- [ ] **P0** Record immutable source/artifact ID, original and installed hash, destination root, registry mapping, licence receipt, app/schema version, and operation ID.
- [ ] **P1** Reconcile ledger rows against filesystem and OS state at startup and after watcher events.
- [ ] **P1** Report copy, parse, registration, broadcast/cache-refresh, ledger commit, and rollback outcomes separately.

### Safe uninstall, restore, repair, and update

- [x] **P0** Before uninstall, reparse and hash the file and verify canonical root, non-reparse status, managed filename, exact registry mapping, source identity, ownership, and protection. Done 2026-08-19: `managed_uninstall::uninstall_family` puts every artifact the ledger claims through `authorize_uninstall` before it opens an operation at all, so a font that cannot be proven is reported untouched and never reaches the filesystem. The bytes are reparsed with `validate_font` as part of that, which is where the registration name comes from.
- [x] **P0** Back up or quarantine managed files so uninstall is recoverable; permanent deletion is never the first action. Done 2026-08-19: a removal unregisters first and then moves the file into `quarantine/<operation>/` inside the application data directory. Nothing is deleted, so a removal that turns out to be wrong is a move back. The move is verified on both sides against the file identity in the proof, because renaming keeps that record: a file that arrives with a different one is not the file that was verified and goes straight back. Cross-volume moves fall back to copy, re-verify, remove. Reclaiming the space stays a decision for the user once restore is offered in the interface.
- [x] **P0** Verify a registry value still points to the exact managed file before removing it. Done 2026-08-19: `font_platform::unregister_user_font` deletes a value only when it canonicalizes to the exact proven file, and reports a conflict rather than touching a value that has come to name something else. Authorization already refused the removal in that case, so this is the second of two checks rather than the only one. Refined 2026-10-01: a value that is simply absent no longer refuses the removal. A font can lose its registration while its file stays put, and the first real one did; refusing meant `FontNest` would never take back a file it had placed, leaving no way out but deleting it by hand. There is nothing to unregister in that case, and the name, the location and the bytes still prove the file is ours. A value naming a different file is still refused, because deleting that one would take another font out of service. Also 2026-10-01: paths are compared with Windows' extended-length prefix taken off first. `canonicalize` returns that spelling and older builds recorded it, so a row holding it named a file no derivation could produce and that font could never be removed. The ledger's `is_recorded_installation` shares the comparison now, which matters more than the removal did: recovery asks it before undoing an interrupted installation, and a mismatch there would have deleted a font somebody owns.
- [ ] **P1** Preserve shared licence records until the final related artifact is removed.
- [ ] **P1** Handle in-use/locked fonts, delayed cleanup, logoff/restart requirements, and interrupted restore.
- [ ] **P1** Add managed install inventory, uninstall review, undo window, restore, re-register, repair, reinstall, and verify actions. Inventory, per-font removal and restore shipped 2026-10-01. Settings lists everything the ledger claims, from either source, and removes one font at a time rather than a family at a time. Restore needed state that did not exist: a removal deleted the installation row and closed the journal in the same transaction, so the quarantined file was left with no record of what it had been, which made setting it aside a promise nothing could keep. Ledger schema 5 adds `quarantined_fonts`, written in that same transaction, so a font stops being claimed and starts being recoverable at one moment. A restore re-reads the quarantined bytes and refuses unless they still hash to what was set aside, because the quarantine sits in a directory the person can edit, and it will not write over a font that is installed again by other means. Deleting a set-aside font for good shipped 2026-10-03, which is what makes the quarantine something other than a folder that only grows: the interface names the space each one holds and the total, and asks in place before freeing it, because it is the only thing here that cannot be undone. The path is checked rather than taken, since a record naming something outside the quarantine would turn reclaiming space into deleting any file the person can write to. Undo window, re-register, repair, reinstall and verify are not built. The removal and restore round trip is covered by tests against a controlled font directory and registry; the interface that triggers them has not been exercised by hand.
- [ ] **P1** Detect updates; compare old/new metadata, coverage, axes, licence, and hashes; support update, update-all, pin, ignore, rollback, and downgrade. Decided 2026-12-07: an update is always reviewed. No setting swaps in a newer version unasked, because a font that changes under an open document can reflow it.
- [ ] **P1** Model partial-family install state instead of one family-level installed boolean.
- [ ] **P2** Allow explicit adoption of an existing file only after reconstructing strong ownership/provenance proof; otherwise keep it read-only. Partly done 2026-12-06 (§4): a rebuild of a damaged ledger adopts a file in the per-user font folder that carries a managed name and passes `authorize_adoption`. That is the only place adoption happens. There is still no way to adopt a font FontNest did not write, or to adopt one outside a rebuild.
- [ ] **P3** If system-wide installs are ever added, isolate elevation behind a separately reviewed broker and never make it the default.

### Activation without destructive installation

- [ ] **P2** Design temporary app-private, session, persistent per-user, and project activation modes per platform.
- [ ] **P2** Add activate/deactivate controls with explicit app restart, logout, or cache-refresh implications.
- [ ] **P2** Add project activation profiles and optional launch/exit rules.
- [ ] **P3** Support exact document/project-manifest autoactivation by fingerprint and version, with ambiguity and substitution reporting instead of silent name matching.
- [ ] **P3** Add watched auto-activation folders and allowlists for supported creative applications.
- [ ] **P3** Add startup/tray behavior only if persistent activation sets require a background process.
- [ ] **P2** Settle the details activation needs before it is built: one press for a face, a family, a collection or a tag; a default mode in Settings (until deactivated, or until sign-out); a single face of a collection activated on its own; a visible difference between permanent and temporary; a plain reason when a font cannot be activated (web font, bitmap colour font, missing file, refused by the operating system); which format wins when a font exists in several; whether opening a document activates only the styles it names or the whole family; and a smart collection for each activation state.
- [ ] **P2** Keep an activation attached to its file: a font that moves inside a watched root stays active, and one that is deleted is deactivated and reported, never left as a registration pointing at nothing.
- [ ] **P2** Let a Discover family be activated for the session without being installed: verified bytes, journalled like an install, and taken out again at sign-out or when FontNest closes, whichever the person chose in Settings.

## 11. Online providers, discovery, downloads, and licensing

### Current Google Fonts foundation

- [x] Bundle a versioned Google Fonts manifest with commit-pinned artifact URLs; runtime use requires no API key.
- [x] Restrict runtime URLs to approved HTTPS hosts and pinned repository revisions.
- [x] Reject redirects, cap response sizes, verify Git object hashes, and parse fonts before preview/install.
- [x] Activate newly installed verified artifacts in the current WebView session so Library and Preview render them without an app restart.
- [x] Validate opaque provider IDs and app origin for sensitive preview/install commands.
- [x] Preserve upstream licence data with FontNest-managed installations.
- [x] Require an explicit artifact review before current-user Windows installation.
- [x] Capture Google's popularity and trending orderings in the refresh script as per-family ranks and offer Most popular / Trending sorts in Discover; unranked families fall behind the ranked ones.

### Provider hardening

- [x] **P0** Test the actual bundled release manifest rather than only a small fixture manifest. Done 2026-08-19: `shipped_manifest_tests` in `google_fonts.rs` runs the shipping code against `resources/google-fonts.json` itself, at its real 1,928 families and 3,571 artifacts, rather than against the two-family fixture. The snapshot has to pass the same validation every command starts with, and its label has to name the commit its artifacts were read from, so the two cannot describe different revisions. Every artifact has to describe itself to the ownership lookup uninstall proves a file with, and to derive a managed file name no other artifact takes, because two artifacts landing on one name would install over each other and leave a proof measured against the wrong bytes. Every category and subset in the data has to be a filter the interface can actually ask for and has to find something, which the fixture cannot check because it never grows a Kannada subset. Paging has to reach all 1,928 families exactly once in a total order, since anything the sort leaves equal can swap between offset-based requests and hide behind its neighbour. Both rank sets have to be complete and free of ties, every family has to fit inside one install request in count and in bytes (the largest is 102 MB against a 128 MB ceiling), and the technology filter has to split the whole catalogue rather than collapse to one side when a refresh renames the variable styles.
- [ ] **P0** Make refresh output deterministic and atomic; add timeout, retry, schema validation, collision detection, source-age, coverage, and skipped-family reports.
- [ ] **P0** Parse artifact styles and axes from font bytes rather than only filenames.
- [ ] **P1** Add stronger release-resource digest/signature validation while retaining Git SHA provenance.
- [ ] **P1** Add a `FontProvider` adapter contract with isolated catalogue, trust, licence, preview, download, and update rules.
- [ ] **P1** Share one hardened HTTP client with global concurrency, byte, timeout, retry/backoff, cancellation, and proxy policies.
- [ ] **P1** Single-flight identical artifact/licence downloads and prevent concurrent install races. Partly done 2026-11-30: install races are closed by the operation queue. Two requests for the same artifact can still download it side by side.
- [ ] **P1** Add download progress, cancel, retry, resumable download where supported, offline mode, metered/data-saver behavior, and cache status.
- [ ] **P1** Add disk cache quotas, expiry, manual clear, low-disk handling, corrupt-cache repair, and verified reuse.
- [ ] **P1** Show snapshot revision/age, source links, full licence text/URL, artifact size, version, styles, axes, scripts, and coverage. Partly shipped 2026-12-07: a Discover family opens in the same inspector an installed one does, and can be saved as a tab in the navigation beside library families. It shows every style, the axes, coverage, glyph outlines, metrics and names read from the verified file, with the catalogue's licence, subsets, version, date and download size. The files are read in the backend from the bytes the preview already verified, so the inspector describes exactly what is on screen, and each one is fetched only when its part of the page is shown, because a family can ship eighteen cuts and most visits look at two. The tab stays a catalogue tab after an install rather than turning into the library family: matching the two by name is the guess the same-name warning exists to avoid. Snapshot age, source links and the full licence text are still to do.
- [ ] **P1** Distinguish available, same-name local, exact installed, partially installed, older/newer version, locally modified, removed upstream, and update-available states.
- [ ] **P1** Add static-versus-variable guidance and warn when selected artifacts overlap.
- [ ] **P1** Add signed catalogue delta updates so provider metadata can refresh independently of an app release.
- [ ] **P2** Add provider favorites/wishlist, compare-to-installed, release diff, update, update-all, pin, ignore, and rollback.
- [ ] **P2** Add multi-select batch install from Discover with one combined preflight review, shared progress, and a single outcome report.
- [ ] **P2** Add a format preference for one-press and batch installs (the static styles or the variable file), so Quick install does not put both on the computer. The review still offers every file.
- [ ] **P3** Leave very large families (CJK and anything above a size threshold) out of a batch install unless the person includes them, and say so in the review.

### Additional sources

- [ ] **P2** Evaluate Fontshare only after confirming a stable official catalogue/download API and complete licence metadata.
- [ ] **P2** Evaluate Fontsource, Bunny Fonts, OFL collections, and foundry feeds as separate adapters with explicit provenance and licensing.
- [ ] **P3** Evaluate a Nerd Fonts / patched developer-font source, and detect already-patched fonts in the local catalogue through their private-use icon ranges.
- [ ] **P3** Evaluate an icon browser over open-licensed icon fonts: find an icon by name (from glyph names and ligature strings), copy the character, the name or an SVG outline, and install the font through the ordinary reviewed path. Each set needs its own entry in the licence inventory before it is listed.
- [ ] **P3** Support self-hosted/private read-only manifests with signature and schema validation.
- [ ] **P3** Support local manifest import for offline organizational libraries.
- [ ] **R&D** Consider Adobe Fonts or subscription sources only if official APIs and licences explicitly permit catalogue, preview, activation, and management; never scrape.
- [ ] **R&D** Design declarative signed provider extensions; do not load arbitrary native plugins into the trusted process.

### Licence management

- [ ] **P1** Preserve licence text, URL, provider, source revision, receipt, and artifact relationship.
- [ ] **P1** Show OS/2 embedding rights alongside human-readable licence metadata.
- [ ] **P2** Add optional user records for purchase proof, seat count, project, owner, expiry, notes, and foundry account link without storing credentials.
- [ ] **P2** Warn before export, conversion, subsetting, packaging, or team sharing when rights are missing, restricted, or unknown.
- [ ] **P2** Export licence inventories and project compliance reports with a clear “not legal advice” statement.

## 12. Favorites, collections, projects, history, and portability

- [ ] **P1** Make favorites a first-class filter and navigation destination.
- [ ] **P1** Add manual collections, nested folders, tags, ratings, notes, aliases, and restrained color labels.
- [ ] **P1** Add smart collections driven by saved search/filter rules.
- [ ] **P1** Support drag, keyboard, context-menu, and bulk assignment to collections.
- [ ] **P1** Add recently viewed, imported, installed, updated, activated, and used histories with clear retention controls.
- [ ] **P1** Add hidden/excluded fonts and intentional-conflict ignore rules.
- [ ] **P1** Add project font sets with roles, required versions/styles/axes, notes, licence records, and activation state.
- [ ] **P2** Add a quick shortlist/scratch collection for active comparison sessions.
- [ ] **P2** Add custom ordering with pointer, keyboard, and numeric position controls.
- [ ] **P2** Allow nested tags, match tag names regardless of case and accents, and let system and protected fonts be tagged, noted and collected. Those are FontNest's own records and change nothing on the computer.
- [ ] **P2** Offer to turn a folder's own structure into collections when a folder is added or imported, so an archive already sorted by client or foundry does not have to be sorted again.
- [ ] **P2** Add collection/project import, export, backup, restore, merge, and schema migration.
- [ ] **P2** Add machine-to-machine inventory comparison without copying licensed font binaries.
- [ ] **P2** Add managed-library backup/restore with hashes, metadata, licences, and revalidation of ownership proof.
- [ ] **P3** Add importers for the metadata other font managers export, where the format is documented.
- [ ] **P3** When an importer runs, bring collections, tags, favourites and notes across, put what came from each application in a collection named after it, change nothing in the other application's data, and leave fonts that belong to a subscription or to the operating system where they are.
- [ ] **P3** Add deliberate drag-out of a font file copy from the app to Explorer or a design tool; never expose raw managed paths implicitly, and warn when embedding or redistribution rights are restricted.
- [ ] **P3** Add a work-on-copy library consolidation tool that copies loose local fonts into an organized folder tree by family or foundry; never move or delete originals without explicit consent.
- [ ] **P3** Add portable mode for settings/catalogue metadata; keep OS registration semantics platform-specific.
- [ ] **R&D** Add optional encrypted sync for tags, collections, notes, settings, and project manifests; never sync font binaries by default.

## 13. Compare, pairing, reports, export, and developer workflows

### Compare and pairing

- [ ] **P1** Compare two or more installed, preview-only, or provider fonts with synchronized controls.
- [ ] **P1** Add side-by-side, stacked, overlay, A/B toggle, blink, difference, waterfall, metrics, and blind-comparison modes.
- [ ] **P1** Synchronize or unlink text, size, face, axes, features, width, direction, and color per slot.
- [ ] **P1** Compare coverage, metrics, OpenType features, file metadata, versions, palettes, and variable axes.
- [ ] **P2** Normalize comparison by point size, x-height, cap height, line height, or visual bounds and make the normalization explicit.
- [ ] **P2** Save pairs with roles such as display, body, UI, code, fallback, or multilingual companion.
- [ ] **P2** Add explainable similar-installed alternatives based on classification, metrics, coverage, and local analysis.
- [ ] **P2** Add a missing-font replacement shortlist without modifying project files automatically.
- [ ] **P2** Export comparison proof sheets and decision reports.

### Reports and export

- [ ] **P1** Export catalogue, collection, project, conflict, health, glyph-coverage, licence, and managed-operation reports as CSV/JSON/Markdown/HTML/PDF.
- [ ] **P1** Export printable specimen/contact/proof sheets with selected faces, settings, metadata, and licence footer.
- [ ] **P1** Copy family name, PostScript name, Unicode value, file hash, metadata, and reproducible preview CSS.
- [ ] **P2** Generate `@font-face`, CSS stacks, CSS variables, design tokens, Tailwind configuration, and platform font declarations.
- [ ] **P2** Generate CSS `font-palette`, `font-optical-sizing`, `font-synthesis`, `size-adjust`, `ascent-override`, `descent-override`, and `line-gap-override` declarations where supported.
- [ ] **P2** Build coverage-aware fallback stacks and optional `unicode-range` declarations.
- [ ] **P2** Create project font manifests containing IDs, hashes, versions, roles, axes, features, and licence references.
- [ ] **P2** Audit CSS, HTML, design exports, and document manifests for referenced, missing, or mismatched fonts without changing them automatically.
- [ ] **P2** Package project metadata and permitted font files only after explicit redistribution-right checks and review.
- [ ] **P2** Export the font files of a selection, a collection or a tag to a folder or a ZIP, carrying the licence files found beside them, after the embedding and redistribution warning. It copies; nothing is moved or changed.
- [ ] **R&D** Add work-on-copy WOFF2 conversion, text/script subsetting, variable static-instance export, and optimization with explicit derivative/licence warnings.
- [ ] **R&D** Add a Rust-powered CLI for scan, search, details, validate, doctor, report, project audit, and safe managed operations.
- [ ] **R&D** Document importer/exporter/provider APIs only after domain boundaries and security policies stabilize.

## 14. Desktop UX, navigation, settings, and Quiet Ledger polish

### Onboarding and navigation

- [ ] **P1** Add first-run onboarding for local scanning, provider network use, system protection, FontNest-managed ownership, and recovery.
- [ ] **P1** Add first-scan phase/count/elapsed/progress/cancel/retry with a cached-catalogue path on later launches.
- [x] **P1** Restore last view, selected family, expanded row, scroll, filters, and preview session. Done 2026-09-30: the session rides in the existing preferences record and is parsed by `src/lib/session.ts`, which checks every field on its own so one bad value drops instead of taking the session down with it. It is applied once, and only after a scan has finished: a family can be uninstalled between launches, so `reconcileSession` drops a selection the catalogue no longer has and sends a preview session that depended on it back to the library rather than reopening an empty panel. In the library the selected family is the expanded row, so both come back together, and the rendered page count is restored before the scroll position so the list is long enough to scroll into. One `$effect` writes the whole session through the existing debounce instead of a save call in every filter and toggle handler. Worth knowing for the next effect written here: the first version guarded with `if (!pendingSession || loading)` and restored nothing, because the short circuit meant `loading` was never read on the first run and no dependency was ever registered. Reactive reads come before the early return now.
- [x] **P1** Add a command palette for navigation, family lookup, filters, preview, collection, diagnostics, and settings actions. Done in part 2026-11-27: Ctrl+K runs every command, switches theme and layout, finds a family by name and runs mod palette entries. Filters, collections and diagnostics are not in it yet.
- [ ] **P1** Add native File/Edit/View/Window/Help menus, standard accelerators, About, release notes, Help, diagnostics, and report-issue entry points.
- [ ] **P1** Add family/file context menus using familiar desktop actions.
- [ ] **P1** Add view-change focus management, focus restoration after dialogs, and back/forward navigation history.
- [x] **P1** Persist window size, position, maximized state, and monitor; recover if a display disappears. Done 2026-09-30: `window_state.rs` writes the rectangle to a versioned `window-state.json` beside the ledger, through a temporary file so a crash mid-write cannot leave half a document, and a version this build does not know is ignored the way the ledger refuses a schema from the future. Restoring is not a replay of the numbers: the saved rectangle is measured against the monitors attached now, and one that no longer puts a grabbable strip on any of them keeps its size and gives up its position instead of opening somewhere unreachable. The size is clamped to the largest monitor and to the window's own minimum, which is stated in logical pixels in `tauri.conf.json` and converted against the window's scale factor before it is compared with anything physical. Maximized is stored over the last ordinary rectangle, so a maximized window still has somewhere sensible to go when it is restored down, and a minimized window's off-desktop position is never recorded. Restoring happens before the window is shown, so it is not a visible jump. Seventeen tests cover the geometry decisions and the file; the one that mattered most was running it: the first version saved `outer_size` and restored it with `set_size`, which sets the inner size, so the window shrank by the frame on every single launch until it was measured across three.
- [ ] **P1** Verify Snap Layouts, double-click maximize, Alt+Space, keyboard window controls, high-contrast captions, and multi-monitor DPI with the custom title bar.
- [x] **P2** Add configurable keyboard shortcuts with collision detection and visible menu/tooltip hints. Done 2026-11-27 with `keys.json` (see Customization below); Settings and the palette show each command's chord.
- [ ] **P3** Evaluate detachable preview/compare windows while reusing existing Tauri windows.
- [ ] **P3** Add launch-at-login, minimize-to-tray, and close behavior only where activation/background features justify them.
- [ ] **P3** Add an optional global shortcut that opens a compact FontNest quick-search window for font lookup while working in another application.

### Settings and storage controls

- [ ] **P1** Add startup scan, background watch, cached-first, manual-only, and low-power behavior.
- [ ] **P1** Manage included/excluded scan roots and explain protected platform locations.
- [ ] **P1** Add parsing/hash concurrency and resource-use presets with safe defaults.
- [ ] **P1** Add preview defaults for layout, text, language, size, face, features, axes, direction, and background.
- [ ] **P1** Add install destination, confirmation strictness, backup, update, activation, and recovery preferences.
    - Confirmation strictness, in part, 2026-12-05: Quick install in Settings lets Install on a Discover row install the whole family with no review. It is off by default, because the review is where a person sees licence, scope and size before anything changes on their computer. A family whose name is already installed from somewhere else still stops at the review, since a second copy beside it is the one case where reading first pays off. Nothing skips a check, and only the person's own press reaches it (invariant 22). Widened 2026-12-07: the Install button in a Discover family's preview follows the same setting, since someone who has read the whole family in the inspector has seen more than the review shows, and two Install buttons that behaved differently would be the surprise. Invariant 22 names both places and still nothing else. The same choice for removal and for the import review is still open.
- [ ] **P1** Add provider/network, offline, proxy, bandwidth, manifest-update, and cache settings.
- [ ] **P2** Add a user-visible network activity screen showing provider/updater endpoints, bytes, cache use, last access, and the control that enabled each request.
- [ ] **P1** Show database/cache/log usage with clear, independently safe clear/rebuild actions.
- [x] **P1** Move durable settings to a versioned Rust-owned store or database and add corruption recovery. Done 2026-09-30: `preferences.rs` writes a versioned `preferences.json` beside the ledger and the window rectangle, through a temporary file so an interrupted write cannot leave half a document. A document it cannot parse is moved to `preferences.json.unreadable` rather than deleted, defaults take over and the interface says so instead of quietly looking wrong; a document from a newer build is left exactly as found, the same way the ledger refuses a schema from the future. Every field carries a serde default, so a trimmed or older document still loads, and the store bounds what it will hand back: a specimen is capped at 2,000 characters and saved previews at 500, because the file is one a person can edit. Theme and density are real enums exported through ts-rs rather than strings checked in two places. The session object is carried through uninterpreted on purpose: it is a record of where somebody was in the interface, it changes with the interface, and a second definition in Rust would only be a second copy to keep in step. `src/lib/preferences/store.ts` adopts whatever the web view was holding on the first launch after the move and then clears it, so nobody loses their theme, and browser development keeps using `localStorage` because it has no desktop side to ask. `static/theme-init.js` no longer reads the settings it can no longer see: it resolves the system preference, which is right for the default and invisible otherwise, because the window stays hidden until the real theme is applied. Checked against the running app rather than only in tests: the migration carried real settings across, a seeded document came back unchanged after a launch, and a truncated one was set aside with a fresh document written in its place.
- [ ] **P2** Add UI scale, density, enhanced contrast, reduced-motion override, and UI-font fallback/reset controls.
- [ ] **P2** Add locale, date/number formatting, RTL, specimen language, and collation preferences.
- [ ] **P2** Add update channel, automatic check/download/install policy, and signed-update status.
- [ ] **P2** Add privacy, diagnostics/crash-report consent, data location, retention, and export controls.
- [ ] **P2** Add settings search, reset by section, reset all, and import/export.

### States and restrained polish

- [ ] **P1** Design loading, cached/stale, partial, offline, cancelled, permission, corrupt-font, migration, disk-full, network, registry, cache, update, and recovery states.
- [ ] **P1** Give every destructive or system-changing flow a plan, confirmation, progress, outcome, recovery, and audit receipt.
- [ ] **P1** Add undo where the underlying operation is genuinely recoverable.
- [ ] **P2** Add subtle reduced-motion-safe crossfades when verified preview bytes replace skeletons.
- [ ] **P2** Add clear copy, glyph, export, favorite, collection, and undo feedback.
- [ ] **P2** Add useful “new since last scan” and remembered per-family specimen state.
- [ ] **P2** Audit all new components in both themes and every state against `docs/DESIGN.md`.
- [ ] **P2** Keep Discover archival and tool-like: no marketplace cards, popularity theater, glass effects, or promotional motion.
- [ ] **P3** Limit tracked uppercase microcopy/eyebrows and let specimen content carry visual character.

### Customization

Design and reasoning in `docs/CUSTOMIZATION.md`: data documents plus panels sandboxed in Rust, with the safety surfaces kept fixed.

- [x] **P2** The customization folder, live reload and the shell built from a layout. Done 2026-11-27: `<app data>/customize/` holds themes, layouts, `keys.json`, specimen templates and mods as plain files, with a guide (`README.md`), `fontnest.d.ts` and an example of each, all rewritten by FontNest on every start. A `notify` watcher reloads everything once the folder has been quiet for 200 ms. Every read refuses links and reparse points and caps the size, and every document refuses unknown keys, because a typo that silently does nothing is the failure people never find. A document that stops parsing keeps its last good version and gets a `<file>.error` beside it, which disappears once the file is fixed. The shell now renders the window below the title bar from the active layout through `LayoutNodeView`, with the navigation, the view and mod panels passed in as snippets. That is what let this ship without first moving every piece of state out of `+page.svelte`. Checked in the browser build at 1280 and 520 px: the first version shrank the navigation rail to its content, because the rail is `align-self: start` and the layout leaf was a column; the navigation leaf is a row now.
- [x] **P2** Themes. Done 2026-11-27: any token, translucent colors, gradient or image paint for the ground, the navigation and the view, backdrop blur, shadows, radii, spacing, and interface fonts by family name or from files in the theme's folder. Rust reads the shipped tokens out of `layout.css` at runtime and writes the stylesheet itself, so nothing from a file reaches CSS as text. Images are decoded in full under limits and served by handle on `fontnest-theme`; fonts go through the preview validation and are pinned so preview eviction never takes the interface font. A theme whose text would fall below WCAG AA anywhere is refused with the pairs named. Translucent surfaces are checked against what can show through them: the ground's color, its gradient sampled along its length, or the darkest and lightest colors of its image measured at 32 px. The first version treated an unpainted view as transparent and refused readable themes; the view is now filled like the ground unless a theme paints it. The title bar stays fixed: it carries the window controls and its ink is not a token, so a painted title bar could not be checked.
- [ ] **P3** Window blur, the desktop showing through the window. Needs the main window created transparent in code and a check of what that costs on Windows and how it fits the hidden-until-themed launch.
- [x] **P2** Layouts. Done 2026-11-27: rows, columns and tabbed stacks of the navigation, the view and mod panels, with sizes, minimums, maximums and paint. A layout must keep exactly one view, keep the navigation in a row or a stack, and fit the 520 x 432 px content area of the smallest window, which set the floors at 56 px for the rail, 264 px for the view and 176 px for a panel. Standard and Focus ship, and dock enabled mods on the side their manifest asks for.
- [ ] **P3** Resize layout panels by dragging the boundary, and keep the sizes per layout.
- [x] **P2** `keys.json` and the command palette. Done 2026-11-27: one `CommandId` registry for keys, the palette and mods; chords normalize the same way in Rust and the web view; collisions and unknown commands are reported without undoing the rest of the file. Ctrl+Alt+Shift+Escape is reserved and puts the shipped theme, layout and keys back. Ctrl+K opens the palette, which also finds families by name. `/` stays the default for search, so `dom-hooks.spec.ts` now guards the default binding and the command rather than a hard-coded key check.
- [x] **P2** Specimen templates. Done 2026-11-27: lines, waterfalls, paragraphs (up to three columns), modular type scales and labels, with tracking, line height, weight, italics, alignment, case and OpenType features. Waterfall, Paragraph, Poster and Type scale ship; templates in `specimens/` appear in the preview view's Specimens section. Serde cannot refuse unknown keys across `flatten`, so block keys are checked by hand before the typed parse; a test caught the silent version.
- [x] **R&D** Sandboxed mods. Done 2026-11-27: QuickJS through `rquickjs` 0.11 (the newest that builds under the crate's Rust 1.85 minimum), one runtime per enabled mod on one thread, with a 32 MiB memory cap, a 1 MiB stack cap and an interrupt handler for 500 ms to load, 100 ms to render and 250 ms per event. The loader knows `fontnest` and the mod's own pre-read files only. Capabilities (catalogue, selection, navigation, storage, requests) are approved when the mod is enabled and stored outside the folder; one not granted is a function that throws. Intents come only from `on`, events must match what the last render declared, and requests are limited to commands that open a review at most. A render is checked against a closed list of nodes before the web view draws it with FontNest's own controls. Tests try to import outside the folder, import a bare module, loop forever, forge an event and request from `render`.
- [ ] **P3** Timers for mods, and a command that loads and renders a mod once from the command line.
- [ ] **R&D** Sharing: import a theme, layout or mod folder through the file dialog with a capability review, and signing alongside the signed provider extensions in section 11.

## 15. Accessibility, localization, input, and adaptive layout

- [ ] **P0** Meet WCAG 2.2 AA in dark and light themes for text, focus, controls, errors, selection, and disabled states.
- [ ] **P0** Add automated contrast checks for token/surface pairings plus manual verification for composited states. Partly done 2026-07-19: `src/lib/a11y/contrast.spec.ts` holds the three text tokens to 4.5:1 on the five surface tokens in both themes, and custom themes go through `customize_theme.rs`. State fills, focus rings and control borders are not in that spec, and the composited states have not been verified by hand.
- [ ] **P1** Support forced colors, Windows High Contrast, `prefers-contrast`, and reduced motion without losing essential boundaries or status.
- [ ] **P1** Test 200% zoom, Windows text scaling, common DPI scales, long localized strings, and window snapping.
- [ ] **P1** Provide visible focus for contenteditable fields, popovers, virtualized rows, glyph grids, reorder controls, dialogs, and custom title-bar controls.
- [ ] **P1** Add keyboard alternatives for drag/drop, ordering, range selection, bulk actions, glyph navigation, and compare slots.
- [ ] **P1** Restore focus after dialogs/actions and move focus predictably after navigation or destructive outcomes.
- [ ] **P1** Use native table semantics where practical or complete ARIA grid/table semantics with row groups and counts.
- [ ] **P1** Add accessible scan/download/install progress with phase, count, byte progress, cancellation, and final outcome.
- [ ] **P1** Announce blocking errors assertively; avoid noisy hover/live-region announcements.
- [ ] **P1** Use Unicode names in glyph labels and keep virtualized glyph content out of the sequential tab order.
- [ ] **P1** Replace view-specific skip links with “Skip to main content.”
- [ ] **P1** Add localization infrastructure, plural rules, RTL mirroring, locale-aware search/collation, and bidirectional specimen handling.
- [ ] **P1** Add pseudo-locale, expansion, mixed-direction, and missing-translation tests before shipping additional locales.
- [ ] **P2** Choose the first interface languages and translate into them once the infrastructure above is in place. Plan for the languages type work is done in (German, French, Spanish, Italian, Dutch, Polish, Portuguese, Turkish, Russian, Ukrainian, Japanese, Korean, Simplified and Traditional Chinese) and start with the few people ask for.
- [ ] **P1** Preserve UI legibility when a preview font is corrupt, missing, or intentionally extreme.
- [ ] **P2** Verify Narrator, NVDA, JAWS, VoiceOver, and Orca smoke paths on supported platforms.
- [ ] **P2** Verify mouse, keyboard, touch, pen, coarse pointer, IME, horizontal scroll, and screen-reader combinations.

## 16. Windows platform integration

- [x] **P0** Use Windows Known Folder APIs for managed roots instead of trusting mutable environment variables. Done 2026-11-28: the per-user font directory is built on `FOLDERID_LocalAppData` from `SHGetKnownFolderPath`, and the system font directory that imports refuse is `FOLDERID_Fonts`; neither reads `LOCALAPPDATA` or `SystemRoot` any more. A test run with both variables pointed at a missing folder still finds the real directories.
- [ ] **P0** Model HKCU/HKLM registration, DirectWrite enumeration, user/system directories, package/Store fonts, substitutions, linking, and protection.
- [ ] **P0** Verify Add/RemoveFontResourceEx flags and registry operations are symmetrical and idempotent.
- [ ] **P0** Handle long paths, UNC paths, reparse points, hardlinks, case-insensitive containment, locked files, font cache behavior, and `WM_FONTCHANGE`.
- [ ] **P1** Test install/uninstall/repair/rollback in disposable Windows VMs across supported versions.
- [ ] **P1** Build and test x64 and ARM64 packages where the Tauri/WebView2/dependency matrix supports them.
- [ ] **P1** Test multi-session/RDP, suspend/resume during mutation, antivirus/indexer interference, disk-full transitions, and reboot-pending recovery.
- [ ] **P1** Explain when applications, Explorer, the user session, or Windows must restart.
- [ ] **P1** Add trusted “Reveal in Explorer,” “Open in Windows Font Viewer,” and “Open Fonts settings” actions resolved from opaque IDs.
- [ ] **P1** Verify WebView2 runtime requirements, offline installation, custom title bar, Snap, high contrast, per-monitor DPI, and installer repair.
- [ ] **P2** Add file associations and “Inspect with FontNest” Explorer integration with explicit opt-in.
- [ ] **P2** Detect Microsoft 365 cloud fonts delivered into the user profile (the Office CloudFonts cache) alongside Store-packaged fonts, label their provenance truthfully, and treat them as externally managed.
- [ ] **P2** Detect fonts an Adobe Creative Cloud subscription has synced to the computer, list them under a source of their own labelled as managed by that subscription, and treat them as externally managed: never removed, moved, copied, exported or dragged out, because their licence stays with the subscription. Read only what listing and previewing them needs.
- [ ] **P2** Detect fonts another font manager or application has loaded for the session (in the system's font collection but in neither the registry nor a font folder), list them as externally managed, and warn when one shadows an installed font. Advise closing the other manager before FontNest activates the same fonts.
- [ ] **P2** Add deep links for trusted app navigation without accepting raw paths or commands.
- [ ] **P3** Evaluate MSIX, MSI, and NSIS tradeoffs for updates, signing reputation, repair, and uninstall cleanup.
- [ ] **P3** Support managed deployment: read organisation policy from the Windows policy registry keys, with an ADMX template, to switch off the updater, online providers, Quick install, mods and diagnostics export; show in Settings that a setting is managed; and document the silent-install switches and every network endpoint FontNest contacts so a firewall allowlist can be written.

## 17. macOS, Linux, and cross-platform expansion

### Shared platform contract

- [ ] **P1** Finalize an independently testable `FontPlatform` contract for enumerate, classify, protect, preview, install, uninstall, activate, reveal, refresh, and recover.
- [ ] **P1** Feature-gate platform dependencies and keep unsupported operations explicit.
- [ ] **P1** Verify the preview protocol on WebView2, WKWebView, and WebKitGTK. WebKitGTK checked 2026-12-08: every preview was blocked there, because the CSP listed the protocols only as `http://<name>.localhost`, the way WebView2 addresses them, and WebKitGTK and WKWebView use `<name>://localhost`. The CSP now lists both spellings for `fontnest-preview` and `fontnest-theme`. WKWebView is still unchecked.
- [ ] **P1** Add platform-specific messages for application restart, cache refresh, logout, and unsupported scopes.

### macOS

- [ ] **P2** Enumerate with CoreText/CTFontManager across user, local, system, and network domains.
- [ ] **P2** Model protected system fonts, Font Book disabled state, duplicate resolution, and coexistence with other managers.
- [ ] **P2** Implement current-user install/uninstall/activation with `~/Library/Fonts` and platform APIs.
- [ ] **P2** Verify WKWebView protocol behavior, sandbox entitlements, hardened runtime, Apple Silicon/x64, code signing, and notarization.
- [ ] **P2** Adapt title bar, menus, shortcuts, dialogs, and reveal actions to macOS conventions.

### Linux

- [ ] **P2** Enumerate through fontconfig and XDG user/system locations with package ownership/protection metadata.
- [x] **P2** Implement current-user install/uninstall/activation and controlled font-cache refresh without arbitrary shell execution. Done 2026-12-08 for install, import, removal, put back and delete (not activation): the Linux half of `font_platform.rs`. Fonts go to `FontNest/` inside `$XDG_DATA_HOME/fonts`, a folder of FontNest's own, chosen over writing beside the person's other fonts so that what FontNest installed is one folder anyone can see and nothing else's files share a name space with it. Linux has no registry, so the journal, the ownership proof and recovery run unchanged with the registry steps doing nothing, rather than a second code path. The cache refresh is one `fc-cache` run on the per-user font folder, started by name with that folder as its only argument and no shell, folded to one run per batch, in the background, and never waited for: fontconfig rereads a changed folder on its own, so a failed run costs the next program a moment and an install nothing. The startup folder check got stricter to match (a font folder that is not there yet is checked where it would be made). The managed-font tests, which had been Windows only, now run on Linux as well, on fonts read from the system's font folders. Still open: telling a running program that fonts changed. The release build and update feed followed the same day (see Packaging below).
- [ ] **P2** Handle Flatpak/Snap portals, AppImage/deb/rpm packaging, Wayland/X11, and WebKitGTK constraints. AppImage/deb/rpm done 2026-12-08: the release workflow builds all three on Ubuntu 22.04 after the Windows job (both edit the same draft release and `latest.json`, and doing that at once can lose one system's entries), signed with the Windows updater key. Each copy reads which package it came from out of its own binary (`app_update.rs`). The AppImage updates itself and restarts. A `.deb` or `.rpm` checks the feed and sends the person to the release page, because installing a package needs an administrator and the updater plugin would get one by asking for the person's password and handing it to `sudo`, which FontNest should never touch. A copy installed any other way does not check at all, since the feed knows nothing that could replace it; before this it reported every check as a connection problem. Testing the AppImage on Arch found its window blank: linuxdeploy bundles Ubuntu 22.04's libwayland, and WebKit cannot create its EGL display when the system's newer Mesa loads against it (Tauri issues 15976 and 15665, closed unfixed; 15662 asks for a way to leave a library out). Tauri has no setting for that, so `scripts/linux-release.mjs` runs the build for tauri-action, removes the four libwayland libraries from the AppDir, packs it again with the appimagetool plugin Tauri used, checks the result and signs it again. The AppImage still runs through XWayland, since Tauri's GTK hook sets `GDK_BACKEND=x11`. Flatpak, Snap, an arm64 build and an AUR package are still open.
- [ ] **P2** Adapt title bar, menus, shortcuts, dialogs, and reveal actions to desktop-environment conventions.

## 18. Performance, memory, reliability, and observability

### Measurement corpus and budgets

- [ ] **P1** Build legal 1k / 5k / 10k-face corpora containing collections, variable fonts, CJK fonts, color fonts, duplicate-heavy sets, corrupt fonts, slow/network roots, and unusual paths.
- [ ] **P2** Extend the corpus to 50k and 200k faces. Professional archives reach that size, and a 10k target says nothing about whether the catalogue, search and scrolling stay usable there.
- [ ] **P1** Measure first run, cold start, cached first paint, incremental reconciliation, watcher storms, parse/enrichment, exact hashing, search/facet/page, preview load, glyph view, conflicts, provider search, installation recovery, and shutdown.
- [ ] **P1** Measure scroll FPS, long tasks, IPC payloads, cache hit rate, memory return, file handles, download bytes, disk growth, cancellation latency, and battery/CPU impact.
- [ ] **P1** Validate or revise targets: usable shell under 1s, cached library under 250ms after frontend readiness, search/filter under 50ms, 60 FPS scrolling, and stable post-scroll memory.
- [ ] **P1** Set explicit loaded-face, preview-byte, cache, database, bundle-size, worker, and file-handle budgets.

### Optimization and resilience

- [ ] **P1** Batch database writes, use prepared statements/indexes/FTS, and tune WAL/checkpoints from measurements.
- [ ] **P1** Stream hashes rather than reading entire large files where supported.
- [ ] **P1** Compact or index the bundled provider manifest if startup or package measurements justify it.
- [ ] **P1** Virtualize long family, face, glyph, conflict, comparison, and provider-artifact views.
- [ ] **P1** Release dynamic `FontFace` resources and verify memory returns after full-corpus scrolling.
- [ ] **P1** Add recovery for corrupted preferences, catalogue DB, preview cache, provider cache, and interrupted managed operations.
- [ ] **P2** Add Criterion benchmarks, flamegraphs, WebView performance traces, and Windows ETW hooks where useful.
- [ ] **P2** Add long-running soak tests for watchers, previews, provider browsing, suspend/resume, sleep, and drive disconnect/reconnect.

### Production diagnostics

- [ ] **P1** Add structured spans for scan, parse, hash, query, preview, download, validation, install, rollback, uninstall, migration, and watcher reconciliation.
- [ ] **P1** Enable redacted rotating production logs with operation/correlation IDs and configurable levels. Partly done 2026-11-28: release builds now keep a rotating local log (three files of about 1 MB in the app log directory), registered before setup so read-only recovery is recorded. Operation IDs, redaction rules and configurable levels are still open.
- [ ] **P1** Preserve internal error chains in logs while returning safe, actionable UI errors.
- [ ] **P1** Add a FontNest Doctor check for DB, schema, manifest, caches, managed files, registry entries, watchers, platform adapter, and pending recovery.
- [ ] **P1** Add a safe mode that can disable providers/watchers, bypass derived caches, load last-known-good catalogue/provider snapshots, and open recovery/diagnostics without mutating font state.
- [ ] **P1** Persist bounded panic/crash breadcrumbs and pending-operation state early enough to guide the next safe-mode launch.
- [ ] **P1** Add user-approved redacted diagnostics export.
- [ ] **P2** Show cache hits, phase timings, parse failures, DB size, catalogue generation, watcher state, and pending operations in an expert diagnostics screen.

## 19. Security, privacy, and supply chain

- [ ] **P0** Maintain a threat model covering IPC, local preview, internal protocol, parsing, watched roots, providers, cache, install, uninstall, activation, updater, diagnostics, and plugins.
- [ ] **P0** Treat UI inputs, provider manifests, cached bytes, SQLite rows, registry entries, and filesystem metadata as untrusted at destructive boundaries.
- [ ] **P0** Validate origin, top-level frame, window label, IDs, enum values, lengths, rates, operation state, and authorization for sensitive commands. Partly done 2026-11-28: every command now checks the calling window's origin first, including the six that read the catalogue, the Google Fonts list and details, the settings and the storage status, and a test in `commands.rs` fails if a command does anything before that check. Those six also validate their arguments first (page request, family ID, session size). Window label, top-level frame, rates and operation state are still open.
- [ ] **P0** Add canonical containment checks resistant to path traversal, case differences, symlinks, junctions/reparse points, hardlinks, and TOCTOU changes.
- [ ] **P0** Never load unvalidated user/provider font bytes into the WebView or register them with the OS.
- [ ] **P0** Add malicious-font fixtures, parser fuzzing, property tests, and resource exhaustion guards.
- [ ] **P1** Add regression tests for CSP, frozen prototypes, capabilities, shell disabled, production DevTools, navigation restrictions, protocol scope, and remote IPC denial.
- [ ] **P1** Keep file selection scoped through trusted dialogs or opaque handles.
- [ ] **P1** Sign installers and updater artifacts; keep signing keys outside frontend/build variables and ordinary CI logs.
- [ ] **P1** Generate an SBOM and run `cargo audit`, `cargo deny`, npm audits, licence policy, secret scanning, and lockfile review.
- [ ] **P1** Add reproducible-build and artifact checksum verification where practical.
- [ ] **P1** Keep catalogue, queries, specimen text, paths, tags, projects, and font binaries local by default.
- [ ] **P1** Keep telemetry and crash reporting transparent, opt-in, redacted, and disabled by default.
- [ ] **P1** Redact usernames, paths, specimen text, queries, licences, and provider details from exported diagnostics by default.
- [ ] **P1** Add data/cache/log retention controls plus a complete local-data export and clear workflow.
- [ ] **P2** Add database backup/integrity and managed-root ACL checks. The integrity half shipped 2026-12-06 (§4), with a startup check of what the font folder and the quarantine are and where they lead. Backup shipped the same day with the ledger rebuild (§4): saved copies in `ledger-backups/`, which are claims and are never trusted. The ACL checks are not written.
- [ ] **R&D** Require signed, declarative, least-privilege extensions if a plugin system is introduced.

## 20. Testing, QA, CI, and release gates

### Rust and native tests

- [x] **P0** Test operation-journal transitions, failure injection at every filesystem/registry/DB boundary, rollback failure, restart recovery, and idempotent retry. Done 2026-12-06: `managed_faults.rs` runs install, import, removal, put back and delete into a fault at each boundary they cross, then checks the same five things every time. The request reports what happened and leaves either a journal entry or a computer that matches the ledger. Asking again while the entry is open is refused and changes nothing. The next launch settles the font folder, the registry and the quarantine against the ledger, both ways. The same request then goes through, and made once more does nothing. The launch after that finds nothing to do. Steps on the computer are refused or end the process before, during or after them; ledger writes are refused one kind at a time by a trigger in the SQLite file; file moves that have no seam are blocked by a file another program holds open. Recovery is broken the same way: an undo that fails is retried and given up after three launches, a launch that dies mid-undo is finished by the next, and a ledger that fails mid-recovery leaves the session read-only. It was not test-only. Installing had no seam, so `ManagedEnvironment` grew `plan_installation`, `install_font`, `roll_back_installation` and `announce_font_change`, and the file halves of `font_platform`'s install and rollback were split out so the stand-in (`FakeComputer`) runs them as shipped in a temporary folder. The registry and GDI code did not change, and no test reaches the real font folder or registry. The suite found three defects, fixed with it. A removal or a put back that fell back to copy-then-remove left a second copy when the remove was refused, and for a put back that made the undo impossible, so the entry was given up after three launches. An install or import journalled a path that already held a file, which recovery would then remove. What it cannot reach is under Known gaps in `ARCHITECTURE.md`: a process that dies between the copy and the remove of a cross-volume move. A delete has no step on the computer to die at, so its two crash states are reached through the ledger.
- [x] **P0** Prove a tampered ledger cannot unregister or delete an arbitrary file. Done 2026-08-19: `managed_uninstall` tests edit the `SQLite` file directly, the way anybody with access to it could, and run a real removal against the result. The named file survives untouched, the genuine installation stays installed and registered, nothing is unregistered, and no operation is even opened. `managed_ownership` covers the same tampering per check, including a row pointing at a font Windows ships.
- [ ] **P1** Test domain invariants, stable ID uniqueness, grouping, localized names, collection indices, fingerprinting, parsing, coverage, conflict classification, and typed errors.
- [ ] **P1** Test migrations from every released schema plus backup, restore, integrity, and corrupt-DB recovery. Partly done 2026-12-06: saved copies, the rebuild of a damaged ledger and the swap that puts it in place are tested (`ledger_backup.rs`, `ledger_rebuild.rs`, `managed_storage.rs`), on the stand-in computer the fault suite uses. Migrating a ledger from every released schema is not.
- [ ] **P1** Add malformed, truncated, oversized, overlapping-table, control-character, non-BMP, non-UTF-8-path, variable, color, symbol, CFF/CFF2, TTC/OTC, WOFF2, and huge-font fixtures.
- [ ] **P1** Add property tests for containment, managed filenames, IDs, migrations, grouping, and manifest validation.
- [ ] **P1** Add fuzz targets for SFNT/collection parsing, manifests, IPC DTOs, paths, and state-machine transitions.
- [ ] **P1** Mock provider HTTP for redirects, timeouts, size mismatch, chunk overflow, cancellation, corrupt cache, hash mismatch, retries, and concurrency.
- [ ] **P1** Test stale registry entries, externally removed/modified managed files, shared licences, watcher storms, rename, partial permissions, and drive disconnect.
- [x] **P1** Test the actual bundled Google Fonts manifest in CI. Done 2026-08-19: a `Rust checks` workflow runs `cargo fmt`, `cargo clippy -D warnings` and the whole Rust suite on `windows-latest` for every push to `main` and every pull request, which is the first time any Rust test has run outside a developer's machine. It builds the frontend first because `tauri::generate_context!` reads it at compile time, and it repeats no version: pnpm reads `packageManager`, Node reads `engines.node`, and `rustup toolchain install` reads `rust-toolchain.toml` with its components.

### Frontend, accessibility, and E2E

- [x] Pure TypeScript tests cover command adapters, preview queuing, saved-preview ordering utilities, and Tauri configuration.
- [ ] **P1** Add Svelte component tests for library, filters, preview, glyphs, conflicts, Discover, Settings, dialogs, and every state branch.
- [ ] **P1** Add keyboard tests for virtualized rows, popovers, dialogs, saved-preview reorder, glyph grids, compare slots, and command palette.
- [ ] **P1** Add Axe-based checks and manual assistive-technology matrices.
- [ ] **P1** Add visual regressions for both themes/densities, key window sizes, zoom, forced colors, loading, empty, error, offline, progress, and destructive states.
- [ ] **P1** Add packaged Tauri E2E tests with fake adapters plus real Windows scan/install/uninstall/reveal/recovery smoke tests.
- [ ] **P1** Add offline, timeout, corrupt preview, hash mismatch, partial install, cancel, retry, cache corruption, and provider-snapshot failure workflows.
- [ ] **P1** Add responsive/Snap, multi-monitor, DPI, text-scale, RTL, localization, IME, sleep/resume, and input-method QA.

### CI and release gates

- [ ] **P1** Add GitHub Actions for Windows lint, type-check, tests, rustfmt, Clippy, generated bindings, manifest validation, security checks, and package build.
- [ ] **P1** Add macOS/Linux adapter builds and tests as those platforms become supported.
- [ ] **P1** Fail CI on generated DTO drift, version drift, nondeterministic manifest output, missing licence data, broken docs links, or uncommitted generated resources.
- [ ] **P1** Add coverage reporting with meaningful thresholds for security and domain state machines.
- [ ] **P1** Make accessibility, visual, performance, memory-return, mode-parity, migration, recovery, and installer-upgrade tests release gates when their features ship.
- [ ] **P2** Add Windows VM and platform packaging matrices for install, update, repair, downgrade policy, uninstall, and cleanup.

## 21. Packaging, updates, release, docs, and brand assets

- [x] Configure app name, identifier, version, description, restrictive CSP, and application icons.
- [x] Adopt the supplied logo mark and Quiet Ledger brand direction.
- [ ] **P1** Finalize the FontNest name across GitHub, package ecosystems, domains, and social accounts.
- [x] **P1** Add the project licence before public binary distribution.
- [ ] **P1** Complete monochrome/full-color logo variants, wordmark/lockup, and PNG icon sizes.
- [ ] **P1** Bundle a signed Windows installer with clean install, repair, update, downgrade policy, uninstall, and residue tests.
- [ ] **P1** Choose and test offline, embedded, or download-bootstrap WebView2 installer behavior, including missing-runtime recovery.
- [ ] **P1** Add code signing and build reputation planning for Windows.
- [x] **P1** Add the signed Tauri updater with signature verification, tested end to end from the GitHub release feed.
- [ ] **P1** Add updater stable/beta channels, rollback policy, and recovery from interrupted updates.
- [x] **P1** Add update-check, download progress, and release notes to the update flow.
- [ ] **P1** Add updater defer/remind later, skipped versions, relaunch control, staged rollout, and last-known-good recovery.
- [ ] **P1** Disable production DevTools/remote debugging and verify packaged CSP/capabilities.
- [ ] **P1** Publish checksums, SBOM, third-party notices, release notes, and supported Windows/WebView2 requirements.
- [ ] **P1** Expand README with product story, features, safety model, screenshots, installation, development, architecture, privacy, and troubleshooting.
- [x] **P1** Add the CHANGELOG.
- [ ] **P1** Add contributor docs, security reporting, privacy statement, support policy, and user guide.
- [ ] **P1** Document backup/restore, database migration, managed uninstall, provider trust, licence warnings, and diagnostics export.
- [ ] **P2** Add screenshots for both themes, store artwork, social/OG image, and a short demo video.
- [ ] **P2** Add signed macOS `.dmg`/notarization and Linux AppImage/deb/rpm packages only after platform acceptance gates pass. The Linux packages shipped 2026-12-08 ahead of written acceptance gates, by decision, once managed fonts worked on Linux end to end; see the packaging item under Linux. macOS is still open.
- [ ] **P2** Publish through Windows package channels: a winget manifest first, then evaluate Microsoft Store, Chocolatey, and Scoop once signing and update policy are settled.
- [ ] **P2** Add release automation for tagged, signed, reproducible artifacts with staged rollout and rollback.
- [ ] **P2** Add optional VirusTotal links/checksums as supporting evidence, not as the sole security claim.
- [ ] **P3** Build a restrained landing page and portfolio case study after the download/support path is ready.

## 22. Optional power-user and research expansions

- [ ] **P3** Add document/project missing-font audits for CSS, HTML, design exports, PDFs, and supported document manifests.
- [ ] **P3** Add optional creative-app integrations for project activation after stable, documented APIs are confirmed.
- [ ] **P3** For a connected creative application, apply a font from FontNest to the text selected there, and add text set in a font by dragging it onto the canvas. Each connection is a plugin the person turns on in Settings one application at a time, built only on that application's documented plugin API and removable from the same place, with a repair action and a notice when the application has to be restarted.
- [ ] **R&D** Evaluate previewing the text selected in a connected application in every font of the library at once, keeping its layout and effects, with the document untouched until the person applies one. The plugin has to send a rendering or the text's settings back, so decide what leaves the other application first. Treat everything a plugin sends as untrusted input: validated in Rust, limited in size and rate, and never able to reach a font-changing command without its review.
- [ ] **P3** Add local font-usage history with clear privacy/retention controls and no document-content collection.
- [ ] **P3** Add local-only similarity and pairing recommendations with visible reasons and manual controls.
- [ ] **P3** Add accessibility-oriented recommendations for legibility, language coverage, confusing glyphs, and UI roles without claiming universal readability.
- [ ] **P3** Add multi-window comparison and presentation/full-screen proof modes.
- [ ] **P3** Add an optional glyph anatomy overlay that names strokes, bowls, apertures, terminals, and joins on an enlarged specimen for evaluation and teaching.
- [ ] **P3** Add LAN/private-library inventory browsing without copying binaries by default.
- [ ] **R&D** Identify a font from an image using an opt-in local model; keep uploaded imagery and font files off remote services by default.
- [ ] **R&D** Add opt-in AI pairing or specimen suggestions only when recommendations are explainable and no font bytes/private text leave the device without consent.
- [ ] **R&D** Add encrypted team metadata sync, shared collections, licence seats, approvals, and private provider feeds; keep this outside the personal v1 architecture.
- [ ] **R&D** Add a signed extension system for providers, importers, exporters, and project auditors with explicit capabilities and isolation.
- [ ] **R&D** Add a headless service/API only after authentication, local permission, rate-limit, and destructive-operation boundaries are designed.
- [ ] **R&D** Evaluate an endpoint on this computer that an AI assistant can connect to (Model Context Protocol), under a mod's rules and stricter: off until the person turns it on in Settings, loopback only, browser origins refused, a token made per install, and read-only until each further capability is approved by name. It sees opaque IDs and parser output, never font bytes or paths. A request that would install, remove, activate or delete only opens that action's review, and the reviews stay fixed surfaces. What an assistant reads goes to whichever service the person connected it to, so the setting has to say so. Design it as one thing with the headless API above.
- [ ] **R&D** Add work-on-copy validation/repair, conversion, subsetting, and variable-instance generation as companion tools; FontNest remains a manager/inspector, not a full glyph editor.
- [ ] **R&D** Evaluate Incremental Font Transfer only for future web-export/tooling workflows; it is not a desktop catalogue requirement.
- [ ] **R&D** If a mobile product is ever useful, make it a separate specimen/collection companion rather than weakening the desktop font-manager architecture.

## 23. Open product and architecture decisions

- [x] Choose the repository/application licence.
- [ ] Freeze the opaque local file/face/family ID strategy and rename reconciliation rules.
- [ ] Define exact, semantic, version, registration, and intentional-conflict semantics.
- [ ] Define managed uninstall backup duration, undo behavior, locked-font recovery, and permanent-delete policy.
- [ ] Define temporary/session/project activation semantics on Windows and their v1 status.
- [ ] Choose SQLite migration, backup, and downgrade behavior before the first public schema ships.
- [ ] Set true virtualization overscan and loaded-face LRU limits from benchmarks.
- [ ] Define supported Windows versions, WebView2 policy, and installer format.
- [ ] Define the macOS/Linux release order and platform-specific minimum acceptance gates.
- [ ] Define provider admission, signing, snapshot update, and removal policy.
- [ ] Define the telemetry/crash-reporting policy; default remains off.
- [ ] Decide whether the custom title bar and current minimum window size survive Windows accessibility/Snap testing.
- [ ] Define cloud/team boundaries and confirm no font binary sync by default. Decided in part 2026-12-07: no shared library that copies font files between people through a sync service or a network folder. Metadata-only sync stays research.
- [ ] Define export/conversion/subsetting licence checks and user acknowledgements.
- [ ] Decide whether a CLI belongs in the core workspace or a later companion package.

## 24. Delivery sequence and definitions of done

> [!note] Version mapping
> Milestones 0–5 are pre-release slices. The first Windows `v0.1` candidate is Milestone 6 after the earlier slices pass their combined safety, accessibility, recovery, and packaging gates.

### Milestone 0 — foundation and first usable slice

- [x] Tauri/Svelte shell, native discovery, generated DTOs, Quiet Ledger library/preview/conflicts/settings, Google Fonts discovery/preview, and guarded Windows per-user provider install.

### Milestone 1 — stabilize the current slice

- [ ] Complete P0 validation-boundary, install-journal, ID, exact-preview, accessibility, contrast, responsive-window, lint, and manifest-test work.
- [ ] Split oversized frontend modules and establish component/E2E/accessibility test foundations. The component foundation exists as of 2026-10-03: the vitest config had excluded `*.svelte.spec.ts` from the only project it defined, so component tests were impossible to write and nothing a component decided for itself was covered. There is now a jsdom client project, and the import review and the library view are tested through it. Behaviour tests followed on 2026-10-04, after a rename pass broke the / shortcut and two pieces of empty-state copy without a single test noticing: the whole route mounts in jsdom against the browser catalogue (it needed only a `matchMedia` stub, so Playwright was not required), and the shortcuts, the title-bar search, the library's own controls and the no-match wording are now pressed and clicked rather than inspected. Automated accessibility checks are still missing, and so is anything covering the Tauri side, which a jsdom mount never reaches.

### Milestone 2 — durable catalogue at scale

- [ ] Ship versioned SQLite catalogue, cached-first reconciliation, native provenance, Channel batches, Rust-side query/page, true virtualization, watcher updates, and measured 10k-face behavior.

### Milestone 3 — deep type inspection

- [ ] Ship exact face previews, rich metadata, real glyph coverage, multilingual specimens, variable axes, OpenType controls, color-font support, and metrics/outline diagnostics.

### Milestone 4 — safe local font management

- [ ] Ship local import/preflight, crash-safe managed install/update/uninstall/restore, exact duplicates, semantic conflicts, font-system Doctor, and reversible repair.

### Milestone 5 — organization and decision tools

- [ ] Ship favorites, collections, smart searches, projects, compare/pairing, reports, proof sheets, and licence-aware exports.

### Milestone 6 — Windows v1 release

- [ ] Pass security, accessibility, performance, recovery, installer, upgrade, signing, updater, docs, and support gates on the supported Windows matrix.

### Milestone 7 — macOS and Linux

- [ ] Implement platform adapters and pass equivalent protection, preview, install/uninstall, accessibility, packaging, and recovery gates per OS.

### Milestone 8 — optional ecosystem

- [ ] Evaluate activation integrations, additional providers, CLI, conversion/subsetting, sync, teams, and local intelligence as separate product decisions.

### Definition of done for every shipped feature

- [ ] Domain invariants and authorization live in Rust, not only the UI.
- [ ] IPC uses bounded typed DTOs; generated bindings are refreshed and verified.
- [ ] Long work has progress, cancel, timeout, partial-success, retry, and recovery behavior where applicable.
- [ ] Loading, empty, error, offline, permission, disk-full, and interrupted states are designed.
- [ ] Keyboard, screen reader, contrast, zoom/DPI, forced-colors, reduced-motion, and both-theme behavior are verified.
- [ ] Security/privacy abuse cases and destructive-operation boundaries have tests.
- [ ] Representative large-corpus performance and resource use are measured against declared budgets.
- [ ] Database/settings migrations, backup/restore, and downgrade implications are documented.
- [ ] User documentation, diagnostics, audit history, and recovery steps ship with the feature.
- [ ] Platform-specific behavior is tested on a packaged build, not only in browser fixture mode.

## 25. Research anchors

These references define capabilities and terminology; they do not override FontNest's product and safety guardrails.

- [Microsoft OpenType specification overview](https://learn.microsoft.com/en-us/typography/opentype/spec/overview)
- [OpenType variable fonts: `fvar`](https://learn.microsoft.com/en-us/typography/opentype/spec/fvar)
- [OpenType Layout feature tags](https://learn.microsoft.com/en-us/typography/opentype/spec/featuretags)
- [OpenType OS/2 metrics and embedding permissions](https://learn.microsoft.com/en-us/typography/opentype/spec/os2)
- [OpenType cmap](https://learn.microsoft.com/en-us/typography/opentype/otspec190/cmap)
- [OpenType COLR and CPAL](https://learn.microsoft.com/en-us/typography/opentype/spec/colr)
- [OpenType SVG table](https://learn.microsoft.com/en-us/typography/opentype/spec/svg)
- [W3C WOFF2 recommendation](https://www.w3.org/TR/WOFF2/)
- [W3C CSS Fonts Level 4](https://www.w3.org/TR/css-fonts-4/)
- [W3C CSS Font Loading](https://www.w3.org/TR/css-font-loading/)
- [Windows DirectWrite custom font sets](https://learn.microsoft.com/en-us/windows/win32/directwrite/custom-font-sets-win10)
- [Apple Font Book guide](https://support.apple.com/en-asia/guide/font-book/fntbk1000/mac)
