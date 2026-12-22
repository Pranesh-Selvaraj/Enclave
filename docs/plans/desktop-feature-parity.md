# Desktop feature parity — retiring the Tauri/Svelte app

The retired Tauri desktop (the `v1.15.0` tag and earlier) is the **feature baseline**. The Rust desktop is the only desktop product on `main`. This document is the migration contract: no feature is considered dropped, and nothing is marked done without a test or a recorded manual pass.

- Tracking: [#235](https://github.com/Pranesh-Selvaraj/Enclave/issues/235); desktop track [#233](https://github.com/Pranesh-Selvaraj/Enclave/issues/233)
- Decision: [ADR 0014](../decisions/0014-native-only-repository.md)
- Retired code: Git history and the `v1.15.0` tag; it is not in `main` by design.

## Status legend

| Mark | Meaning |
| --- | --- |
| ✅ | Implemented and tested in the Rust desktop |
| 🟡 | Implemented in part, or waiting on IME/accessibility/manual verification |
| ⬜ | Planned; issue linked |
| 🗄️ | Retired with the Tauri/Svelte app; not a target (no browser engine) |

## Transfer rules

1. Every retired feature is either delivered, planned with an issue, or explicitly retired by an ADR. No silent drops.
2. The vault schema, ProseMirror block JSON and sync protocol stay unchanged. A Tauri-created vault must open in both native apps; the golden fixtures remain the gate.
3. The new desktop owns its UI. No Svelte/Tiptap component is embedded or ported as a webview.
4. “Done” means an automated test or a documented manual pass (including accessibility where relevant), not a screenshot.
5. New features added to the Rust desktop after the retirement are not required to exist in the baseline; the direction is one-way.

## 1. Shell, vault and home

| Feature | Status | Where it lands / issue |
| --- | --- | --- |
| Create vault, recovery phrase shown once, acknowledgement | ✅ | Branded vault gate + numbered recovery grid + worker |
| Unlock with password, lock now | ✅ | Branded desktop gate; lock now from the shell |
| Restore from a backup; restore with recovery phrase; forgotten-password flow | ✅ | Settings → **Restore from backup…** takes a backup path (typed, chosen with the OS-native dialog, or in the in-app `.enclave`/`.db` browser) + password or recovery phrase, re-validates and swaps the vault atomically (512 MiB cap). The gate's **Forgot password? Use recovery phrase** form takes the 12-word phrase plus a new password and confirmation, validates and unlocks with the phrase, replaces the password-wrapped key file and opens the vault; worker test covers wrong phrase, empty password, uppercase phrase, old-password rejection and new-password unlock |
| Auto-lock (Off/1/5/15/30 min) | 🟡 | Persisted in vault settings, idle timer locks the shell; manual idle verification [#240](https://github.com/Pranesh-Selvaraj/Enclave/issues/240) |
| Multiple vaults with no discovery surface (ADR 0012) | ⬜ | #222, [#240](https://github.com/Pranesh-Selvaraj/Enclave/issues/240) |
| Home: recents, favorites, pinned notes | 🟡 | Dashboard with greeting, recent-pages panel, quick actions, favorites rail and sidebar Favorites; pins/recents filtering [#236](https://github.com/Pranesh-Selvaraj/Enclave/issues/236) |
| Folder tree: create, rename, delete, move pages | ✅ | Nested sidebar folder tree with indentation and counts; create top-level/subfolders, move folders (top level or any non-descendant folder), rename and delete (pages return to root while child folders are promoted); per-folder page list and per-note "Move to" with slash paths. Schema v3 adds `folders.parent_id` with migration and core cycle/traversal guards; Android mirrors tree order, subfolder creation and folder moves |
| Tags and tag filtering | ✅ | Inline tag strip on the page header with add/remove, context-menu editor, sidebar tag list with live counts and Home/palette filtering; existing `tags` block format |
| Search: FTS, command palette entry, scoped search | ✅ | Command palette debounces FTS over titles/content with snippets and tag matching; active folder/tag scope the results |
| Four note layouts (List/Gallery/Cards/Icons), sort orders | ✅ | Dashboard List panel, Cards, Gallery tiles and a 3-column Icons grid, with persisted Updated/Title/Created sort |
| Trash/archive screens, undo delete | ✅ | Sidebar Trash view with restore and confirmed permanent delete; archiving shows a six-second **Undo** toast that restores the page |
| Page templates and user templates (ADR 0010) | ✅ | Built-in Blank/Checklist/Meeting Notes/Project Plan/Daily Journal/Book Notes in the create composer; desktop **Save as template…** on the page ⋯ menu stores up to 50 user templates (512 KB each, 64-char names) in encrypted vault settings; composer lists them with right-click delete; Android template editor/store |
| Create stack: text, checklist, folder, templates | ✅ | New page, Today's Journal, folder creation and the five built-in templates from the composer |
| Command palette and keyboard shortcuts | ✅ | Ctrl/Cmd+K palette with FTS pages, snippets, tag matches and actions (new page, new folder, find in page, graph, Ask AI, sync devices, trash, import Markdown, export Markdown/HTML, back up/restore vault, check for updates, settings, light/dark theme, keyboard shortcuts, split, lock); grouped shortcuts dialog from palette/Settings; Ctrl/Cmd+N/F/B/L/S/Z/Shift+Z/Esc |
| Split view with autosaving panes | ✅ | Split view from the page ⋯ menu or palette with an independent right-pane editor, per-pane autosave/Ctrl+S/close/lock flush, page picker, draggable divider and close button (right pane keeps body editing and card dialogs; slash/bubble/handles/title editing stay in the left pane) |
| Desktop wallpaper widget / tray quick capture | ⬜ | [#240](https://github.com/Pranesh-Selvaraj/Enclave/issues/240) |
| OS-native file dialogs | ✅ | `rfd` Open dialogs for Markdown import, PNG/JPEG/GIF/WebP image, file attachment and backup restore, and Save dialogs for `.md`/`.html` (XDG desktop portal on Linux, native dialogs on Windows/macOS) with the in-app browser kept as fallback; writes go through `Command::WriteFile` → core `write_file` |
| Native menus, drag-and-drop, notifications, global shortcuts | ⬜ | [#240](https://github.com/Pranesh-Selvaraj/Enclave/issues/240) |
| Printing / PDF export | ⬜ | [#240](https://github.com/Pranesh-Selvaraj/Enclave/issues/240) |

## 2. Editor

| Feature | Status | Where it lands / issue |
| --- | --- | --- |
| Paragraphs, headings 1–3, bold/italic/strike/code/link | ✅ | Headless engine + native view; bold uses the shipped Inter Bold face |
| Page title rename | ✅ | Inline title field, saved through the core |
| Bullet, ordered and task lists; task toggles | ✅ | Rendering, toolbar creation, task toggle, Enter-to-new-item, empty-item Backspace and Tab/Shift+Tab nesting [#237](https://github.com/Pranesh-Selvaraj/Enclave/issues/237) |
| Block split/merge, Backspace merge, Enter split | 🟡 | Implemented; list/table edge cases [#237](https://github.com/Pranesh-Selvaraj/Enclave/issues/237) |
| Undo/redo across edits | 🟡 | Engine history + toolbar; text-editor shortcut polish [#237](https://github.com/Pranesh-Selvaraj/Enclave/issues/237) |
| Quote/blockquote, code blocks, horizontal rules | ✅ | Render/edit; code blocks carry a header language picker (Plain text + 18 languages, one undoable edit) that round-trips through Markdown fences and a sanitized HTML `language-*` class |
| Tables: render and edit cells | 🟡 | Render/edit, Tab/Shift+Tab navigation, insert 2 × 2 table, add/delete rows and columns, and configurable column widths (Wider/Narrower/Reset in the Table menu; Tiptap `colwidth` on every cell, 60–600 px, one undo step); merged cells remain [#237](https://github.com/Pranesh-Selvaraj/Enclave/issues/237) |
| Images and PDF/file attachment blocks | 🟡 | Slash/insert **Image** opens the picker (PNG, JPEG, GIF and WebP up to 2 MB, sniffed by magic bytes) and embeds the image as a matching base64 data URI inside the encrypted image block, rendered inline and synced with the document; HTML export allows only these four inline image types. Slash/insert **File attachment**, page ⋯ **Attach file…**, or dropping a non-Markdown/non-image file copies any file up to 25 MB via core `save_attachment` into the per-page attachments folder, inserts the retired editor's `file` atom (`path`, `name`), renders a 📎 card with **Open**, and exports as a Markdown link / safe `<div data-file>` HTML. Permanent page deletion removes the page's attachment folder (archive/restore keeps it), vault attachment storage is capped at 512 MiB, unsafe document ids are rejected, and Markdown/HTML exports use vault-relative `attachments/<doc>/<name>` paths (other absolute paths degrade to basename). Attachment names and bytes travel encrypted in v3 backups and restore atomically; cross-device attachment sync and external attachment storage remain [#258](https://github.com/Pranesh-Selvaraj/Enclave/issues/258) |
| Page icon, cover and emoji | 🟡 | Searchable page-icon picker (~120-emoji keyword catalog, sixteen presets first, case-insensitive, capped at 80 results), six gradient covers and **Upload image…** for custom PNG/JPEG/GIF/WebP icons up to 512 KB, stored in the `icon`/`meta` blocks and reflected in the sidebar, header, home cards/tiles and pickers (fallback glyph in Monochrome); emoji import/export remains [#237](https://github.com/Pranesh-Selvaraj/Enclave/issues/237) |
| Callouts (info/tip/warning/danger) | ✅ | `callout` node compatible with the retired editor; slash/insertion creation, tinted frame, click header to cycle types, one undo step; Markdown round-trips as `> [!TYPE]` |
| Bookmark link cards | ✅ | Retired editor's `bookmark` node with `url`/`title`; slash/insert creation dialog, URL normalization, http/https-only Open action, inline Edit, letter avatar card, followed by a fresh paragraph; Markdown exports a plain link |
| Collapsible toggles | ✅ | Retired editor's `toggleBlock` + `toggleSummary` schema; slash/insert creation, editable summary (Enter enters body, Backspace unwraps), chevron collapse with persisted `collapsed`, hidden-block count, markdown `<details>`/`<summary>` round-trip |
| Page embeds | ✅ | Retired editor's `pageEmbed` atom (`docId`, `title`); slash/insert searchable page picker, click-to-open, right-click change, placeholder button for old empty embeds, engine insert/update/undo; Markdown exports `[[title]]` |
| Video/embed blocks | 🟡 | Slash/insert **Video** and page ⋯ **Insert video…** open a URL/title dialog (bare hosts normalized to `https://`, http/https only) and insert the retired editor's `video` atom (`url`, `title`) followed by a fresh paragraph as one undoable edit. The card shows a ▶ badge, title, host and **Open** (default browser); no metadata is fetched. Markdown exports `[▶ title](url)` and HTML a safe `<figure class="video">`. Inline playback/embedding remains [#237](https://github.com/Pranesh-Selvaraj/Enclave/issues/237) |
| Database blocks: typed tables, kanban/list/gallery/timeline, linked databases, filters/grouping/sort | ✅ | Native `database` atom with the retired editor's `data` JSON: all five views, Kanban drag-between-lanes by card grip, grouped Select lanes, Timeline date-column creation and Date/updated grouping, Gallery cards, List cards; inline cell/column editing, all 12 column types with coercion, sort/filter/grouping, Select/Multi-select option menus + modal editor, progress sliders, timestamps, relation page picker, read-only linked mirrors refreshed on source saves, unknown-field preservation, Markdown pipe export, drag preview. linked mirrors are same-document, matching the retired editor |
| Slash commands, bubble menu, block drag handles and menu | ✅ | `/` block menu, selection bubble, a page-menu Block group (move/duplicate/delete/turn into) and a left-gutter grip that drags any top-level block to a new index with an insertion line and undo |
| Inline block insertion menu | ✅ | Clicking a block's gutter grip opens a compact grid that inserts Paragraph, Heading 1–3, bullet/numbered/task list, code block or a 2 × 2 table immediately after that block |
| Drag ghost / insertion-gap preview | ✅ | A floating type-and-text card follows the pointer, alongside the accent insertion line and the source block staying in place until drop |
| Page links `[[`, mentions `@`, backlinks | 🟡 | Backlinks rail resolves `[[title]]`, with page jump; slash menu and Insert block grid include **Page link**, which opens a searchable page picker and inserts `[[Title]]`; typing `[[` in a paragraph opens an inline picker filtered by page title (↑/↓, Enter/click inserts `[[Title]] ` as one undoable edit, Esc or a typed `]`/newline cancels). `@` mentions remain [#236](https://github.com/Pranesh-Selvaraj/Enclave/issues/236) |
| Table of contents/outline | ✅ | Right rail lists headings with indentation and jumps to the block |
| Markdown source toggle | ✅ | Page ⋯ **Markdown source…** edits the body as Markdown, Apply replaces the document as one undoable edit, Copy exports to the clipboard; headings, marks, lists, tasks, code, quotes, rules, tables, images round-trip |
| Markdown paste/input rules | ✅ | Input rules for headings, bullet/ordered/task lists on typing, clipboard paste into the source field, and multi-line Markdown pasted into a top-level paragraph converts to blocks (headings, lists, tables, marks, code, quotes, images...) as one undoable edit; single-line markdown syntax pasted inline stays text [#237](https://github.com/Pranesh-Selvaraj/Enclave/issues/237) |
| Markdown/HTML export, per-page file import/export | ✅ | Markdown body copies to clipboard, saves as `.md`, dropped `.md`/`.markdown`/`.txt` files or page ⋯ **Import Markdown file…** (system Open dialog, or in-app browser) import as new pages (2 MB UTF-8 cap); **Save .html file** writes a self-contained HTML page with escaped text and safe-URL filtering (`markdown::to_html`), and **Save .md/.html as…** use a system Save dialog through `Command::WriteFile`. Nested bullet/ordered/task lists round-trip with indentation. |
| Copy/paste rich text, images, files; clipboard HTML sanitization | 🟡 | Desktop clipboard images paste as embedded PNGs through page ⋯ **Paste image from clipboard** (Arboard RGBA → PNG, 2 MB cap), dropped PNG/JPEG/GIF/WebP files embed on the current page and dropped non-Markdown/non-image files become attachments. **Paste rich text from clipboard** converts clipboard HTML to sanitized Markdown/blocks (headings, paragraphs, marks, safe links, nested lists, quotes, fenced code, simple tables) as one undoable edit; scripts/styles/raw tags and unsafe URLs are dropped. File-list clipboard paste remains [#237](https://github.com/Pranesh-Selvaraj/Enclave/issues/237) |
| Find/replace | ✅ | **Find & replace** from Ctrl/Cmd+F, the page ⋯ menu or palette: searchable across all text blocks (including nested lists/tables), case-sensitive toggle, Previous/Next through matches with a context snippet, **Replace** for the current match and **Replace all** as one undo step; engine `find_matches`/`replace_all` covered by tests |
| IME (CJK, dead keys, combining sequences) | 🟡 | TextEdit/IME guard exists; real IME pass pending [#240](https://github.com/Pranesh-Selvaraj/Enclave/issues/240) |
| Accessibility (AccessKit tree, screen reader, keyboard-only) | 🟡 | Gate fields, icon controls, task checkboxes and the painted lockup have AccessKit roles/labels; real screen-reader and keyboard-only pass pending [#240](https://github.com/Pranesh-Selvaraj/Enclave/issues/240) |
| 2,000-block typing latency / large-vault virtualization | 🟡 | Automated budget test covers a 2,000-block engine edit (~1 ms in debug) and a warm headless frame (~50 ms debug); full-window virtualization and a real-device typing pass remain [#233](https://github.com/Pranesh-Selvaraj/Enclave/issues/233) |

## 3. Whiteboard, graph and workspaces

| Feature | Status | Where it lands / issue |
| --- | --- | --- |
| Infinite whiteboard: pan/zoom/select | ✅ | Paper/Whiteboard toggle on each page; drag the canvas to pan, scroll to zoom, **Fit** frames the content, click to select, drag to move, Delete/Backspace removes |
| Sticky notes, rectangles, ellipses, text | ✅ | Toolbar adds the four basic elements; sticky text auto-sizes, double-click any element to edit it, and the selection gets an accent stroke |
| Arrows, frames, page embeds | ✅ | Toolbar placement with fixed defaults; arrowheads, titled frame with child containment on drag, embed page picker + double-click open; compatible `arrow`/`frame`/`embed` elements |
| Resize handles | ✅ | Selected elements show eight handles (edges/corners) with directional cursors and a 24-unit minimum; arrows expose start/end handles; press-origin hit testing keeps handle drags stable; handles are hidden in presentation/export |
| Drag-to-create elements | ✅ | Second-row **Tool** picker (Select, Sticky, Rectangle, Ellipse, Arrow, Text, Frame, Page embed, Mind map); drag sizes from the press point, click/tiny drags place defaults, text/mm-node open the editor and embed opens the picker; single-shot return to Select and Esc cancel; arrows preserve signed start/end points |
| Mind maps (Tab child), drag/align | ✅ | `mm-node` elements with curved parent edges and auto-width text; Tab or right-click **Add child** creates right/below children; dragging a node carries its descendant subtree; deleting removes the subtree; **Tidy** recursively aligns children with 24-unit gaps for the selected tree or all trees |
| Presentation mode, PNG export | ✅ | **Present** shows frames full-window in y/x order with fit-and-clip camera, title, count, arrow buttons and ←/→/Space/↑/↓/Esc keys; **Export PNG** renders bounds + 48 padding to the exports folder via a viewport screenshot + PNG encoder (current window resolution; native Save dialog pending) |
| Whiteboard layout persisted per page | ✅ | One `whiteboard` block per document (`{docId}-whiteboard`, sort 1), block-JSON v1 compatible with the retired app; view mode resets to Paper on open |
| Backlink graph, zoom/pan/focus | ✅ | Sidebar **Graph** and palette **Graph view**: active pages as nodes, `[[title]]` references as undirected edges, deterministic force layout, hover link highlight, click-to-open, drag pan, pointer-anchored zoom, Fit and Refresh; first 150 pages by title, archived excluded |
| Split view, draggable divider, autosave both panes | ✅ | Two-pane editor with page picker, draggable divider (32–68% bounds), independent save state and crash-safe flush; see section 1 row for details |

## 4. AI and knowledge

| Feature | Status | Where it lands / issue |
| --- | --- | --- |
| Local embeddings for RAG, no endpoint required | ⬜ | [#239](https://github.com/Pranesh-Selvaraj/Enclave/issues/239); embeddings are computed by the configured OpenAI-compatible endpoint and stored in the encrypted vault; the retired `fastembed/ONNX` runtime is not ported yet |
| OpenAI-compatible chat/embeddings (Ollama, llama.cpp, LM Studio, vLLM) | ✅ | Desktop **AI settings**: base URL (default `http://127.0.0.1:11434/v1`), chat model, embedding model and optional Bearer API key; `/chat/completions` (streaming SSE or JSON fallback) and `/embeddings` requests via `ureq`; mock-provider tests cover both |
| Remote frontier API opt-in, key storage, no telemetry | ✅ | Non-loopback URLs require the recorded remote-consent checkbox in AI settings and are refused by the worker otherwise; API key stored in encrypted vault settings and sent only as a Bearer token; no telemetry or prompt/answer logging |
| Vault-wide RAG, FTS fallback, sources/citations | ✅ | **Build index** embeds active pages into the vault (`embeddings` + `sqlite-vec`); questions combine embedding KNN with FTS (`search_all`) fallback; up to six numbered excerpts within a 6,000-char budget, with clickable source pages and snippets |
| Ask-AI panel, streaming, stop, settings/model manager | ✅ | **AI** sidebar/palette opens the Ask AI panel with streaming, Stop, Build index progress, status and source links; AI settings cover provider/models/key/consent, and **Load models** fetches the OpenAI-compatible `/models` list into chat/embedding dropdowns (enabled/consent gated, Bearer auth, URL change clears the list). Bundled local runtime remains tracked separately below |
| Local model/agent support | 🟡 | No bundled model runtime yet; any OpenAI-compatible local server works via the provider URL. The app runs a bounded read-only tool loop |
| Agent tools with approval and allowlists; no network/shell tools | ✅ | The only accepted directive is a whole-reply `TOOL: search("query")` or `TOOL: list_pages()`; the app executes read-only vault lookups itself, with no shell, filesystem, network or write tools exposed to the model; tool text is not executed if embedded in prose |

## 5. Sync and data

| Feature | Status | Where it lands / issue |
| --- | --- | --- |
| mDNS discovery, manual peer, encrypted WebSocket sync | ✅ | Core; desktop **Sync** screen + Android sync service |
| Sync screen: address, peers, add peer, status/last sync | ✅ | Desktop sidebar **Sync** / palette **Sync devices**: enable toggle, local address, discovered peers with Connected/Waiting, last sync time, manual host:port connect, Refresh |
| Background sync, notification/status | 🟡 | Android foreground service; desktop sync runs while the app is open, forwards core `SyncEvent`s into completion/failure toasts with page/block counts and refreshes note/folder/tag lists (reloading the open page when clean); OS notifications and background sync when closed pending [#239](https://github.com/Pranesh-Selvaraj/Enclave/issues/239) |
| Conflict handling and document-level LWW | ✅ | Core; UI surfacing pending |
| Sync v4: block deltas, compression, attachments, settings/templates, resumable transfers | ⬜ | Core work first (benefits Android); [#239](https://github.com/Pranesh-Selvaraj/Enclave/issues/239) |
| Backup/export, restore, same-vault rule (ADR 0007, amended by 0017) | ✅ | Core `VACUUM INTO` snapshot in a self-contained `.enclave` v3 container with the password-wrapped `vault.key` and an encrypted attachment pack (fresh-install password restore; v2 and legacy DB-only backups still restore) + staged validation/atomic swap; desktop Settings → Vault backup/restore (path or in-app picker, 512 MiB cap), Android SAF backup/restore; OS-native file picker pending [#240](https://github.com/Pranesh-Selvaraj/Enclave/issues/240) |
| Open Tauri v1.x vaults and fixtures | ✅ | Core contract/fixtures; no Tauri build needed |
| Multiple vaults (ADR 0012) | ⬜ | #222, [#240](https://github.com/Pranesh-Selvaraj/Enclave/issues/240) |

## 6. Appearance, settings and platform

| Feature | Status | Where it lands / issue |
| --- | --- | --- |
| Auto/light/dark, accent presets and custom accent | ✅ | Auto/Dark/Light, six accessible presets and a colour well storing `#RRGGBB`; the on-accent ink follows custom colours |
| Monochrome theme | ✅ | `desktop_theme=monochrome` selects a strict neutral dark grayscale palette with no hue; accent controls note grayscale-only, OLED is disabled, page/template emoji are hidden, covers/stickies are desaturated, and the gate uses the bundled monochrome lockup |
| Background styles (Matte/Soft glow/Glassy) | ✅ | Matte solid; Soft glow accent ambient gradient behind central content; Glassy stronger gradient with translucent panel/window surfaces (native approximation, no backdrop blur) |
| OLED true black | ✅ | `desktop_oled` switch makes dark surfaces pure black in dark mode; persisted in the encrypted vault |
| Corner presets and reduced motion | ✅ | Standard/Rounded/Rounder scales egui windows/menus/widgets and custom-painted card radii via a theme-derived delta; Reduce motion sets `Style::animation_time` to zero |
| Typeface selection and density | ✅ | Inter (bundled default), System, Serif and Mono (`desktop_typeface`); System/Serif load common platform faces with bundled Inter fallback, and Mono uses JetBrains Mono across UI and editor. Narrow/Normal/Wide density controls sidebar width and spacing |
| Editor font size/page width | ✅ | Compact/Wide/Full page width plus Small/Default/Large/Extra large editor text scaling |
| Backup/restore settings, update channel, About | ✅ | Settings has **Vault** backup/restore, **About** version and opt-in update check/verified download, and a **Stable / Beta (pre-releases)** update-channel selector calling the core channel check (`desktop_update_channel`) |
| Native menus, drag-and-drop, notifications, global shortcuts | ⬜ | [#240](https://github.com/Pranesh-Selvaraj/Enclave/issues/240) (OS-native file dialogs are ✅ above) |
| Tray/wallpaper widget, quick capture | ⬜ | [#240](https://github.com/Pranesh-Selvaraj/Enclave/issues/240) |
| Signed installers (.deb/.AppImage, .msi/NSIS, .dmg) and notarisation | 🟡 | Desktop release workflow builds AppImage/.deb, NSIS `.exe` and `.dmg` and signs assets with the updater key; Apple signing/notarisation are conditional on secrets, tag cut still paused [#241](https://github.com/Pranesh-Selvaraj/Enclave/issues/241) |
| Verified auto-update (SHA-256 + Ed25519) | 🟡 | Core verifier + desktop Settings **Check for updates** / **Download update** (verified into `updates/`); installer launch/install remains manual and tag assets await the release cut [#241](https://github.com/Pranesh-Selvaraj/Enclave/issues/241) |
| Android share target/widgets/Quick Settings tile | ✅ (Android) | Native Android, not desktop |
| iOS | ⬜ | Roadmap: a native iOS app on the same core/contract; not part of desktop parity |

## 7. Security and compatibility invariants

| Invariant | Status |
| --- | --- |
| SQLCipher at rest, Argon2id, BIP39 recovery | ✅ Core |
| No cloud, no accounts, no telemetry | ✅ |
| No webview/browser engine in `main` | ✅ after retirement |
| No C ABI on desktop; direct `core-api` dependency | ✅ |
| Tauri-created vaults open and sync | ✅ Core fixtures; manual pass per release |
| Golden block fixture round-trips | ✅ `block-schema-v1.json` tests |
| Sync protocol v3 compatibility; v4 planned | ✅ Core / ⬜ v4 |
| Desktop release signatures/updates | 🟡 | Desktop release workflow signs assets with the pinned key and the app verifies downloads; tag cut awaits version bump/secrets [#241](https://github.com/Pranesh-Selvaraj/Enclave/issues/241) |

## Retired with the Tauri app

These are **not** to be ported:

- The SvelteKit/Tiptap UI, `backend.ts` IPC bridge, Tauri command surface, tray/quick-capture shell and `src-tauri/gen/android`.
- The Svelte packages (`@enclave/editor`, `@enclave/ui`, `@enclave/crypto`, `@enclave/sync-engine`) as shared UI code. Their capabilities move into the Rust engine/core or are retired.
- The Tauri release workflow and Tauri-specific signing scripts. The native release pipeline is [#241](https://github.com/Pranesh-Selvaraj/Enclave/issues/241).
- The UI-audit harness and desktop screenshots of the Tauri app.

The historical code and binaries remain available at `v1.15.0` and earlier tags for reference and existing users.

## Definition of parity

Parity is green when every ✅/🟡 becomes ✅, every ⬜ has either shipped or a new ADR explicitly retiring it, and the acceptance gates in [ADR 0013](../decisions/0013-fully-rust-desktop.md) and [#233](https://github.com/Pranesh-Selvaraj/Enclave/issues/233) pass: canonical fixture round-trip, IME, AccessKit/screen reader, tables/tasks, 2,000-block latency, signed installers and verified updates. The retired Tauri app is the baseline, not a dependency.
