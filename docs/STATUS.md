# Status — what's done, what's next

Living handoff for anyone (human or agent) picking this up. Keep it current in the same change that moves a workstream forward. The narrative record is in [`HISTORY.md`](HISTORY.md), the decisions in [`decisions/`](decisions/README.md), the plan in [`plans/dedicated-native-apps.md`](plans/dedicated-native-apps.md) and the desktop feature migration in [`plans/desktop-feature-parity.md`](plans/desktop-feature-parity.md); the desktop user guide is [`desktop.md`](desktop.md).

Last updated: 2026-12-22 — `main` is **native-only**. The Tauri/Svelte desktop and Tauri Android shell are retired (ADR 0014); the Rust desktop and native Android app are the products. Dependency and licence policy is enforced mechanically by `cargo deny` on both workspaces, on a daily schedule, with signed SBOMs on release (ADR 0015); one advisory finding is open and tracked (#247), the transitive unmaintained set is #245. The Rust desktop now covers the retired Svelte shell's layout, editing, whiteboard, databases, graph, split view, appearance (including Monochrome), LAN sync screen, encrypted backup/restore and opt-in update check/verified download; a desktop release workflow builds signed Linux AppImage/.deb, Windows NSIS and macOS .dmg assets. The remaining desktop gate is the native editing bar (IME, screen-reader/keyboard-only acceptance, real-UI 2,000-block latency), attachment sync, native file dialogs/menus and AI.

## Where we are

| Area | State | Notes |
| --- | --- | --- |
| Rust core (`core/`) | ✅ In use | `core-db`, `core-network`, `core-api`; 79 tests; contract fixtures green; vault schema v2 rebuilds the derived FTS projection; SQLCipher 4.20.0 / SQLite 3.54.1 (rusqlite 0.43); `jiff` for UTC timestamps; `cargo clippy -D warnings` and `cargo fmt --check` enforced in CI |
| Contract (ADR 0006) | ✅ Complete | vault schema v2 (v1 FTS rebuild), block JSON v1, sync protocol v3; app boundary documented |
| Native Android (`apps/android`) | 🟡 Feature slice | builds and unit-tests clean; gate and much of the device pass verified on a Nothing A063; remaining hardware checklist in #188 |
| Rust desktop (`apps/desktop`) | 🟡 Feature migration | old warm-charcoal shell: brand/sidebar tree with folders, favorites, tags and trash; central Home dashboard with greeting, recent pages, quick actions and favorites; List/Cards/Gallery layouts with persisted sort; FTS command palette; page header with tags and page actions; idle auto-lock, Ctrl/Cmd+B/K/N/F/L/S; editable blocks with true bold and Markdown input rules, multi-line Markdown paste to blocks, tables, split/merge, undo/redo, autosave, page decor, slash/bubble/block menus, a persisted whiteboard, databases, graph, split view, Monochrome, LAN sync screen with outcome toasts, encrypted backup/restore with an in-app backup/Markdown/PNG picker, opt-in update check/download, user-saved templates, in-page find/replace, self-contained HTML export, embedded PNG images (picker/clipboard/drop), file attachments (picker/slash/drop, OS open); 103 tests (102 unit + smoke), including a 2,000-block engine/frame latency check; video/embed blocks, attachment sync, OS-native menus/dialogs and AI next |
| Tauri/Svelte app | 🗄️ Retired from `main` | code in Git history and `v1.15.0`; historical installers remain; no new builds |
| Public homepage (`site/`) | ✅ Static | no framework, no third-party requests, no analytics |
| Supply chain | ✅ Enforced | `cargo deny` on both lockfiles (advisories, licences, bans, sources), daily schedule, Actions pinned by SHA, signed SBOMs per release (ADR 0015) |

## Rust desktop — done

- Vault create, recovery phrase shown once, unlock, lock; passwords and the phrase are zeroized; a missing runtime or failed lock is surfaced instead of pretending to lock.
- Shared `com.enclave.app` data directory so existing vaults can be opened during migration; `ENCLAVE_APP_DIR` isolation.
- Notes list, note creation modal, inline title rename (saved through the core), load selected note and a formatted document view.
- Editable text blocks: paragraphs, headings, marks, lists, tasks, quotes, code, tables, rules and image placeholders.
- Headless engine: ProseMirror JSON, validation, selection, insert/delete/replace with mark preservation, block split/merge, headings, task toggles and undo/redo.
- Save path through `core-api`: the doc block is created or updated; autosave is debounced, `Ctrl/Cmd+S` works, switch/lock/close save best-effort, and a failed switch-save restores the old note.
- Mark toolbar (B/I/S/code), save state and a headless render test of the canonical fixture.
- Shell migration: warm-charcoal palette and keyhole mark, sidebar brand/nav, Pages tree with Favorites/folders/root pages, tag counts, Trash view and a pinned footer (new page, command, auto-lock, lock). Ctrl/Cmd+B collapses the sidebar to a floating opener.
- Home dashboard: greeting, Recent pages panel (old List rows or Cards/Gallery tiles), Quick actions (Today's Journal, New Page) and Favorites rail. Creating a page or journal clears folder/tag filters and opens the page.
- Page header: page icon, inline title, favorite star, outline toggle, save state, inline tag chips (add/remove) and a ⋯ menu with Tags, Duplicate page, word count/updated time and Move to trash. Trash supports restore and confirmed permanent delete.
- Links: the right rail lists the page outline (heading levels, click to focus) and backlinks found from `[[page title]]` references, with snippets and page jumps.
- Page decoration: 16 preset emoji page icons and six gradient covers, stored in the existing `icon`/`meta` blocks; changes update the sidebar icon immediately.
- Whiteboard: a per-page Paper/Whiteboard switch opens an infinite canvas with sticky notes, rectangles, ellipses, text, arrows, frames, page embeds and mind-map nodes. Drag moves elements (frames carry contained elements); a selected element shows eight resize handles (24-unit minimum, directional cursors) and arrows get start/end endpoint handles; the **Tool** picker supports drag-to-create for every element kind, click/tiny-drag default placement, single-shot return to Select and Esc cancel, with signed arrow directions preserved; Tab or right-click **Add child** adds a mind-map child; curved parent edges connect nodes, dragging a node carries its descendant subtree, deleting removes the subtree, and **Tidy** recursively aligns children with 24-unit gaps for the selected tree or all trees; page embeds use a picker and open on double-click. Drag the canvas to pan, scroll to zoom, Fit frames content, Delete removes selection, and toolbar-added elements cascade. **Present** shows frames full-window in top-to-bottom/left-to-right order with fit-and-clip rendering, title/count, buttons and arrow/Space/Esc keys; **Export PNG** renders the whole board with 48-unit padding to `<title>-whiteboard.png` in the exports folder via a screenshot crop and PNG encoder. The canvas is one `whiteboard` block (`<doc id>-whiteboard`, sort 1) in the retired app's element format, so it survives restart and stays compatible with the Tauri vaults; edits autosave and save on switch/lock/close. The whiteboard parity section is complete.
- Bookmarks: slash `/bookmark` or the block insertion menu opens an Add bookmark dialog (URL normalized to http/https, optional title); the card shows a letter avatar, title, host, **Open** and **Edit**. Bookmark nodes use the retired editor's `url`/`title` attributes, insert followed by an empty paragraph and never fetch remote metadata.
- Databases: slash `/database` replaces the current block with a `database` atom; the insertion menu adds one after the block. The native card switches between Table, List, Kanban, Gallery and Timeline views, renames columns inline, opens a type menu for all 12 DB types (coercing checkbox/string cells), cycles ascending/descending/clear sort, groups Kanban by a Select column, deletes columns while keeping one, edits cells inline, adds/deletes rows and adds columns, updates the node through `update_database` as undoable edits, preserves unknown DBData fields, and exports as a Markdown pipe table. Per-column filters (AND contains with shown-count and persisted filter row), Select/Multi-select cell option menus and an Edit-options dialog with dedupe/removal, progress sliders, read-only Created/Updated dates, date/url/email hints and a searchable relation page picker (link title opens the page, × clears), and read-only linked database mirrors (Linked view inserts a sourceId mirror; every source save refreshes mirrors atomically and linked cards disable editing controls), Kanban card drag-between-lanes and Timeline Add date column are implemented; the database block transfer is complete.
- Page embeds: slash `/embed` or the block insertion menu opens a searchable page picker; the chosen page becomes a `pageEmbed` card (`docId`, `title`) whose click opens it and whose right-click menu changes it. Old embeds with an empty `docId` render an **Embed a page…** button.
- Toggles: slash `/toggle` or the block insertion menu creates a `toggleBlock` with an editable `toggleSummary` and body; Enter in the summary enters the body (reusing an existing empty body paragraph), Backspace at the summary start unwraps the toggle, and the chevron collapses/expands with persisted `attrs.collapsed` and a hidden-block count. Markdown round-trips `<details>`/`<summary>` including the collapsed flag.
- Callouts: slash `/callout` or the block insertion menu wraps or inserts a `callout` node with an info/tip/warning/danger type, tinted frame and clickable header chip that cycles the type as one undo step; Markdown source round-trips it as `> [!TYPE]`.
- Markdown files: the Markdown source dialog adds **Save .md file**, which writes the body into the app exports folder through the worker and reports the path in a toast; dropping `.md`/`.markdown`/`.txt` files on the unlocked window imports each as a new page parsed through the same converter, with filename-derived titles and a 2 MB UTF-8 cap.
- Markdown source: the page ⋯ menu's **Markdown source…** dialog shows the page body as Markdown; **Copy Markdown** exports it to the clipboard and **Apply to page** parses headings, inline marks, links, lists, tasks, code fences, quotes, rules, pipe tables and images back into blocks as one undoable edit. Conversion is covered by a new module's round-trip and markdown-source tests.
- Split view: **Open split view** in the page ⋯ menu or palette splits the editor into two panes with a draggable centre divider and a page picker in the right header. The right pane owns a second editor, save state and autosave timer, flushes on Ctrl/Cmd+S, page switch, close, lock and quit, supports body editing (Enter/Backspace/Tab, tasks, callouts, toggles and card dialogs) and closes via its **×**; the left pane keeps the full page header, bubble, slash menu, handles and Markdown dialog.
- Graph view: the sidebar **Graph** entry (and palette **Graph view**) shows active pages as a deterministic force-directed node-link graph where `[[title]]` references become undirected edges. Hovering highlights incident links, clicking a node or its label opens the page, dragging pans, scrolling zooms around the pointer, Fit frames the layout and Refresh rebuilds it. Archived pages are excluded and the first 150 active pages sorted by title are shown.
- Slash menu: `/` at the start of a paragraph opens a filterable, keyboard-driven block menu for headings, list types, code blocks and tables, over the same headless engine used by the toolbar.
- Block operations: with a block focused, the page ⋯ menu can move it up/down, duplicate or delete it, and turn it into a paragraph, heading, bullet/numbered/task list or code block; the document always keeps at least one paragraph. Hovering a top-level block reveals a left-gutter grip that drags it to any index, shows a block preview card following the pointer plus an accent insertion line, keeps the caret in the moved block and records one undo step; clicking the grip opens an Insert block grid for Paragraph, headings, lists, code and a 2 × 2 table at that position. Ctrl/Cmd+Z, Ctrl/Cmd+Shift+Z and Ctrl/Cmd+Y drive the same history as the toolbar arrows.
- Create flow: the title composer offers the retired app's Blank, Checklist, Meeting Notes, Project Plan, Daily Journal and Book Notes templates, seeded as block-JSON v1 documents and pre-filling the title; the checklist creates real task items.
- Appearance: a Settings panel with Auto/Dark/Light/**Monochrome** theme (Monochrome is a strict neutral dark grayscale palette with no hue: accent/OLED controls disabled, emoji page/template glyphs hidden, covers and whiteboard stickies desaturated, and a monochrome gate lockup; the stored accent returns when leaving Monochrome), Inter/System/Serif/Mono typeface selection, six accent presets plus a custom colour well (`#RRGGBB`), Matte/Soft glow/Glassy background styles, an OLED true-black switch, Standard/Rounded/Rounder corners, a Reduce motion switch, Narrow/Normal/Wide density, Compact/Wide/Full page width and Small/Default/Large/Extra large editor text, persisted in the encrypted vault. The gate stays dark until unlock; the unlocked shell swaps palettes, accent, fonts and editor scale at runtime, and custom accents keep the WCAG on-accent ink choice. Monochrome visuals were verified with zero saturated pixels on the unlocked shell, home, whiteboard and post-lock gate. System and Serif discover platform faces with an Inter fallback; Mono uses bundled JetBrains Mono.
- Search is the command palette: debounced FTS over titles/content with snippets, tag matching, folder/tag scoping, recent pages on an empty query and matching actions.
- Folder and tag management is vault-local. Deleting a folder moves its pages back to the root; tags use the existing `tags` metadata block, are trimmed and case-insensitively deduplicated, and are limited to 50 per page and 64 characters each.
- Editor: bold text is drawn in the bundled Inter Bold face rather than recoloured; typing `# `, `## `, `### `, `- `, `* `, `1. `, `[] ` or `[ ] ` in an empty paragraph converts it to the matching heading, bullet, ordered or task list, and only when the whole paragraph is the marker. Focus is requested before rendering the converted block so the first fast follow-up character is not dropped.
- Safety and speed: search is debounced so typing does not queue an FTS query per keystroke; auto-lock (Off/1/5/15/30 min) is stored in the encrypted vault, locks the shell after idle time, and resets on input; Ctrl/Cmd+N/F/L/S and Esc drive the shell without the mouse. List-item mouse hit-testing remains under verification (#249).
- Navigation and visual pass: List, Cards, Gallery and Icons layouts (compact rows, two-line cards, visual tiles or a three-column icon grid) plus Updated/Title/Created sort orders, both persisted in vault settings. The sidebar and top bar use a raised surface, section headers are muted small caps, the editor toolbar is scoped to the document area, and the note list shows previews and tag chips.
- Command palette (Ctrl/Cmd+K, **Search** or **Command** in the footer): FTS pages with snippets, tag matches, recent pages, and actions for new page, new folder, search, graph, sync devices, trash, settings, light/dark theme, keyboard shortcuts and lock. The grouped **Keyboard shortcuts** dialog is reachable from the palette or Settings and lists navigation, vault and editing keys.
- LAN sync screen (sidebar **Sync** or palette **Sync devices**): enable/disable sync on this device (persisted in vault settings), shows the local listening address, automatically discovered peers with Connected/Waiting state, last-sync time and a manual host:port connect for networks where mDNS is blocked. The core owns discovery, handshake and encrypted frames; the desktop polls status while the window is open. The sync preference is device-local (not synced between devices); background sync without the window open and peer notifications remain planned.
- Vault backup and restore (Settings → **Vault**): **Back up vault** writes an encrypted SQLCipher snapshot to `exports/enclave-backup-<timestamp>.db` through `VACUUM INTO`; **Restore from backup…** takes a backup file path plus the vault password or recovery phrase, re-validates the snapshot, locks the vault, replaces the database atomically and returns to the gate. A 512 MiB cap matches Android. Native file pickers remain pending (#240).
- Opt-in updates (Settings → **About**): **Check for updates** queries the latest GitHub release, shows version, asset name/size and changelog notes, and **Download update** streams the platform asset into `updates/` only after the core verifies GitHub's SHA-256 digest and the pinned Ed25519 release signature. Launching the installer remains manual until the platform install flow lands.
- Trash undo: moving a page to trash shows a six-second **Undo** toast on the shell that restores the page through the core; the Trash view remains available for later restores.
- User templates: the page ⋯ menu's **Save as template…** stores the current body (up to 50 templates, 64-character names, 512 KB each) in the encrypted vault on this device; the New page composer lists **Saved templates**, pre-fills the title and deletes via right-click.
- Find & replace: Ctrl/Cmd+F, page ⋯ menu or palette opens an in-page dialog across every text block with case-sensitive toggle, match count/context snippet, Previous/Next, Replace and one-step Replace all; Ctrl/Cmd+F previously did nothing and now drives this dialog, while palette Search became Find in page.
- Sync event bridge: the worker subscribes to the core's broadcast sync events on its multi-thread runtime and forwards `SyncDone`/`SyncPeerFailed` to the UI; merges toast page/block counts, refresh notes/folders/tags/trash and reload the open page only when no edits are pending, while failures toast and refresh status.
- Page-link picker: slash menu and Insert block grid gained **Page link**, opening the searchable page picker and inserting `[[Title]]` into a paragraph so the backlinks rail picks it up; the block-insert grid height was raised for the fifteenth command.
- Built-in file picker: Restore from backup **Browse…** opens a directory browser filtered to `.db`/`.sqlite`/`.sqlite3`, and page ⋯ **Import Markdown file…** opens the same browser for `.md`/`.markdown`/`.txt`; Up/Home, editable folder path, folder-first sorted entries, hidden-file skipping and single-select confirm are covered by a unit test (OS-native file dialogs remain planned).
- Embedded PNG images: slash/insert **Image** opens the picker filtered to `.png` (2 MB cap, PNG signature checked) and inserts an `image` block whose `src` is a `data:image/png;base64,...` URI; the image is stored inside the encrypted document block so it syncs with the page, renders inline through egui's image loader (image/base64 added as direct desktop deps, no new lockfile crates), and survives HTML export via the data-URI allowance in `safe_html_url`.
- Markdown paste conversion: pasting multi-line Markdown into a top-level paragraph calls `markdown::from_markdown` and `Editor::replace_block_with_blocks` so headings, lists/tasks, quotes, tables, code, marks and images become one undoable block edit; split view uses the same path. Single-line markdown syntax stays text in the paragraph. Tested for block conversion plus undo/redo; 99 desktop tests.
- PNG clipboard/drop input: page ⋯ **Insert image…** and **Paste image from clipboard** plus dropped `.png` files share `insert_png_image_bytes`; clipboard RGBA from Arboard is encoded with the PNG crate (`rgb_image_to_png`/`encode_rgba_png`) and embedded under the same 2 MB cap; tests round-trip RGB→PNG→data URI and reject bad sizes. Arboard added as a direct desktop dependency (already in the lock graph); 100 desktop tests.
- HTML export: Markdown source dialog **Save .html file** writes a self-contained HTML document (escaped text, safe http/https/mailto/fragment/relative URLs, styles, headings, marks, lists/tasks, tables, code, quotes, callouts, toggles, bookmarks, page embeds, file attachments and database tables) via the exports folder; markdown module `to_html` has escaping/safe-link tests.
- File attachments: slash/insert **File attachment**, page ⋯ **Attach file…**, or dropping a non-Markdown/non-PNG file sends it through the new `Command::SaveAttachment` → core `save_attachment` (25 MB cap, per-page `attachments/<document id>/` copy) and inserts the retired editor's `file` atom (`path`, `name`) at the remembered index when the reply arrives for the still-open page; the native card shows a 📎 name/path with **Open** via a percent-encoded `file://` URL, Markdown exports `[name](<path>)` and HTML exports a sanitized `<div data-file>` link, and the in-app picker lists every regular file for attachments. Added picker/URL/node/preview/worker/Markdown-HTML tests; 103 desktop tests. Attachments stay local to the device until sync v4 and are not garbage-collected when a page is deleted (tracked in #258).

## Rust desktop — next (in order)

1. **Native editing bar:** real IME pass (CJK/dead keys/combining), screen-reader and keyboard-only acceptance, 2,000-block latency measurement.
2. **Editor completeness:** merged table cells and column widths, code-block language selector and video/embed blocks ([#237](https://github.com/Pranesh-Selvaraj/Enclave/issues/237)).
3. **Home and organisation:** custom page images/emoji search and import/export ([#236](https://github.com/Pranesh-Selvaraj/Enclave/issues/236), [#237](https://github.com/Pranesh-Selvaraj/Enclave/issues/237)).
4. **Advanced surfaces:** video/embed blocks, attachment sync and cleanup ([#238](https://github.com/Pranesh-Selvaraj/Enclave/issues/238)), native file dialogs/menus and background sync notifications.
5. **AI service:** local embeddings/RAG, opt-in remote, read-only agent with app-enforced permissions ([#239](https://github.com/Pranesh-Selvaraj/Enclave/issues/239)).
6. **Settings/platform:** tray/quick capture, update channel, native menus/dialogs/notifications and packaging signing secrets ([#240](https://github.com/Pranesh-Selvaraj/Enclave/issues/240), [#241](https://github.com/Pranesh-Selvaraj/Enclave/issues/241)).

## Native Android — done

- Vault gate: create, recovery phrase acknowledgement, unlock, lock; recovery-phrase restore and forgotten-PIN flow.
- Branded gate, no length policy (ADR 0011), four-dot placeholder, unlock throttling, `FLAG_SECURE` in release builds.
- Notes home: search, four layouts, sort, folder chips, create stack, user templates, long-press actions, emoji icons, Keep-inspired drawer.
- Editable block editor over the ProseMirror contract, task toggles, debounced saves, golden-fixture round-trip.
- Sync controller, foreground service, mDNS/manual peer, encrypted frames; widgets, Quick Settings tile, launcher shortcuts and share target over the Keystore-wrapped cache.
- Settings, theme/accent, editor size/width, auto-lock, backup/restore, update check, About; one-call `home_notes()` and core-side previews.

## Native Android — next

1. **Real-device pass:** widgets + interactive checklist, Quick Settings tile, background sync to a desktop peer, TalkBack, release-signed update install ([#188](https://github.com/Pranesh-Selvaraj/Enclave/issues/188)).
2. **Cross-editor parity** with the Rust desktop and the retired Tauri vaults.
3. **Instrumented tests** for the flows that regressed on device ([#227](https://github.com/Pranesh-Selvaraj/Enclave/issues/227)).
4. **Polish:** favourites/pins, folder rename/delete, archive/trash, shorter copy.

## Core — next

1. **Sync v4:** block-level deltas, compression, attachments, settings/templates and resumable transfers; Android first, then the Rust desktop. This benefits the primary product before desktop parity.
2. **App-side interop CI:** native Android + Rust desktop against one core SHA and the golden fixtures, including a Tauri-created vault fixture.
3. **No C ABI:** the desktop depends on `core-api` as a crate; Android keeps UniFFI. Keep it that way.
4. Nothing pending for the widget projection; `widget_notes()` and the revision counter are covered by tests.

## Release and operations

- Release pipelines are rebuilt for the native apps ([#241](https://github.com/Pranesh-Selvaraj/Enclave/issues/241)). The desktop release workflow (`.github/workflows/desktop-release.yml`) builds a Linux AppImage/.deb, Windows NSIS installer and macOS .dmg, signs every asset with the Ed25519 updater key and attaches them to a tag release; Android builds/signs its APK/AAB on tags. Version declarations are prepared for `0.2.0` (`0.2.0-native`, versionCode 3) with a matching CHANGELOG entry, so `scripts/release-check.sh v0.2.0` passes. Until the signing secrets are configured and the open acceptance passes (desktop IME/screen-reader/real-UI latency, Android device pass) are signed off, **tag releases stay paused**; the historical Tauri releases remain installable.
- `scripts/release-check.sh` validates the desktop Cargo version, Android `version.properties` and the CHANGELOG head before tagging, and enforces that all three match a tag when given one (e.g. `v0.2.0`).
- CI: `.github/workflows/desktop.yml` (core + Rust desktop), `.github/workflows/desktop-release.yml` (tagged desktop installers + signing), `.github/workflows/android-app.yml` (native Android debug + tag release job), `.github/workflows/supply-chain.yml` (`cargo deny` on both workspaces, daily), `.github/workflows/pages.yml` (homepage).
- Releases attach signed CycloneDX SBOMs for the core and the desktop (`cargo-cyclonedx`); the gate and its exemptions are recorded in `deny.toml` and ADR 0015.
- Changelog and release-note conventions live in `CONTRIBUTING.md`; the release body and `CHANGELOG.md` must carry the same detailed prose.

## Compatibility and known gaps

- **Tauri vaults:** historical vault schema v1 / protocol v3. Opening a Tauri-created vault migrates its database to schema v2 (a derived FTS rebuild); block JSON v1 and protocol v3 are unchanged, and both native apps continue to open it.
- **Desktop feature parity is explicit:** see [`plans/desktop-feature-parity.md`](plans/desktop-feature-parity.md). Advanced whiteboard elements, databases, AI, widgets, import/export, accessibility and packaging are planned, not silently dropped.
- **Android is not yet the signed release build:** the native APK/AAB is built in CI for tags but the release-signing/update path needs the device/release pass.
- **Templates do not sync between devices** (vault settings are local); sync v4 is the place to change that.
- **Deletes are permanent in practice**; the document row is tombstoned for sync but blocks/embeddings/search rows are removed. Trash is #204.
- **Multiple vaults** (ADR 0012) are planned, not implemented.
- **Tauri/Svelte code is not in `main`:** use the `v1.15.0` tag or earlier history as the feature reference. Do not merge old branches that reintroduce it.

## How to resume

```bash
# core
source ~/.enclave-dev/env.sh
cargo test --manifest-path core/Cargo.toml

# desktop
cargo test --locked --manifest-path apps/desktop/Cargo.toml
cargo run --manifest-path apps/desktop/Cargo.toml

# android
source ~/.enclave-dev/android-env.sh
./apps/android/scripts/build-core.sh
cd apps/android && ./gradlew assembleDebug testDebugUnitTest

# release pre-flight
bash scripts/release-check.sh

# dependency policy (same checks CI runs)
cargo deny --manifest-path core/Cargo.toml --locked check
cargo deny --manifest-path apps/desktop/Cargo.toml --locked check
```
