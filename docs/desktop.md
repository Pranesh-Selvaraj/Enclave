# Enclave desktop guide

The desktop app is a **development preview**, not a release build yet. This
guide describes the behaviour that exists in `apps/desktop` on `main`; the
remaining parity work is tracked in
[`plans/desktop-feature-parity.md`](plans/desktop-feature-parity.md).

## Launching

```bash
cargo run --manifest-path apps/desktop/Cargo.toml
```

The app uses the same app-data directory as the retired Tauri build
(`com.enclave.app`), so it can open an existing vault. Do not run both apps
against one vault at the same time. For development, point it elsewhere:

```bash
ENCLAVE_APP_DIR=/tmp/enclave-desktop-dev cargo run --manifest-path apps/desktop/Cargo.toml
```

On WSL2/WSLg the default GPU adapter may fail; force the OpenGL/software path
with `WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1`, or try `WGPU_BACKEND=vulkan`.
See [`apps/desktop/README.md`](../apps/desktop/README.md) for build details.

## Vault gate

The gate opens with the Enclave lockup, then reveals the form.

- **First run:** choose a password, confirm it and select **Create vault**. The
  core creates the encrypted vault and shows the 12-word recovery phrase once.
  Write it down before continuing.
- **Returning:** enter the password and select **Unlock**, or press Enter.
- **Forgot password:** select **Forgot password? Use recovery phrase**, enter
  the 12-word recovery phrase and the new password twice, then **Reset password
  & unlock**. The phrase is validated by the core, unlocks the vault, replaces
  the password-wrapped key file and opens the vault; a wrong phrase or empty
  new password leaves the vault locked. **Back to unlock** returns to the
  password form.
- The password has no length policy in the core. A longer password is harder to
  guess; the app does not impose a PIN-style rule.
- The desktop gate is password-only and always dark. Appearance settings live
  inside the encrypted vault, so they are applied only after unlock. Android's
  PIN mode is not wired into the desktop UI.
- **Lock** in the sidebar footer saves the open note and returns to the gate.
  The adjacent **Auto-lock** menu can lock after 1, 5, 15 or 30 idle minutes, or
  be turned off; the preference is stored in the encrypted vault and resets on
  keyboard or pointer activity.

The vault is local and encrypted at rest. There is no account, cloud service or
telemetry.

## Shell and sidebar

The native shell follows the retired Svelte desktop's warm-charcoal layout:
a matte sidebar on the left and the current view on the right.

- **Brand header** with the keyhole mark and a **‹** collapse control. **Ctrl/Cmd+B**
  collapses the sidebar and a floating **☰** button restores it.
- **Home** opens the dashboard. **Search** opens the command palette.
- **Pages** holds **Favorites**, nested folders, root pages and the pages of
  the selected folder. The **+** button creates a top-level folder. Right-click
  a folder for **New subfolder…**, **Move to** (top level or another folder,
  with descendants excluded), **Rename…** and **Delete**; a nested tree is
  indented under its parent. Deleting a folder returns its pages to the root
  and promotes child folders one level up, so nothing is lost.
- **Tags** lists `#label` with live page counts; click a tag to filter Home and
  the palette, or click it again to clear the filter.
- **Trash** opens archived pages with **Restore** and **Delete permanently**
  (the latter asks for confirmation). Archiving a page shows a six-second
  **Undo** toast that restores it.
- Right-click a page for favorite, duplicate, tags, move-to-folder and archive
  actions. Each row has a star toggle on the right.
- The footer holds **+ New page**, **Command**, **Auto-lock** and **Lock**.

## Home dashboard

The greeting (morning/afternoon/evening) sits above a two-column workspace:
**Recent pages** on the left and **Quick actions** plus **Favorites** on the
right. Narrow windows stack the rail above the pages.

- **Today's Journal** opens or creates the page titled with today's local date
  (`YYYY-MM-DD`).
- **New Page** opens the title composer. The composer offers the retired app's
  six built-in templates — **Blank**, **Checklist**, **Meeting Notes**, **Project
  Plan**, **Daily Journal** and **Book Notes** — and any **Saved templates**
  (up to 50, stored in the encrypted vault on this device), and pre-fills the
  title from the chosen template when the title is still empty. Templates are
  plain ProseMirror v1 documents, so they open on Android and older vaults too.
- To save a page as a template, open its **⋯** menu and choose **Save as
  template…**, then give it a name (up to 64 characters). Saved templates
  appear in the New page composer; right-click one there to delete it.
- The **List / Cards / Gallery / Icons** menu chooses how pages render: the old
  bordered list with icon, title, relative time and chevron; preview/tag cards;
  visual tiles with an emoji/initial badge; or a three-column icon grid.
  **Updated / Title / Created** controls the order. Both settings are saved in
  the encrypted vault.
- With no pages, the empty state shows the brand mark and the main shortcuts.

## Appearance and settings

Open **Settings** in the sidebar. Appearance is stored in the encrypted vault and
restored after unlock:

- **Theme:** Auto (follows the OS), Dark, Light, or **Monochrome**. Monochrome
  uses a strictly neutral dark grayscale palette with no hue: accent colours are
  ignored (the Accent row explains this), semantic/status colours are neutral,
  page-icon and template emoji are hidden in favour of initials or plain glyphs,
  covers and whiteboard stickies render in grayscale, and the gate uses a
  monochrome lockup. The **True black (OLED)** switch is disabled in Monochrome
  because the palette is fixed. Switching back to Dark, Light or Auto restores
  the stored accent, emoji and colours.
- **Typeface:** Inter (bundled default), System, Serif or Mono. Inter and
  JetBrains Mono ship with the app; System and Serif load a common platform
  face (DejaVu, Liberation, Noto, Arial, Georgia or Times depending on the OS)
  and fall back to bundled Inter when none is installed. The choice applies to
  the whole shell, editor and headings.
- **Accent:** Violet, Blue, Green, Teal, Orange or Red, plus a custom colour well
  that stores `#RRGGBB`. Primary buttons choose white or dark ink by WCAG
  contrast, including for custom colours. Monochrome overrides the accent with
  neutral grayscale without discarding the stored choice.
- **Density:** Narrow, Normal or Wide — sidebar width and control spacing.
- **Page width:** Compact, Wide or Full — the centred editor column.
- **Background:** Matte (solid), Soft glow (subtle accent ambient gradient in
  the editor/home area) or Glassy (stronger ambient gradient with translucent
  panel surfaces; this is a native approximation without backdrop blur).
- **True black (OLED):** pure-black dark surfaces for OLED displays, applied
  only when the active theme is dark; disabled in Monochrome, which uses its own
  fixed grayscale palette.
- **Corners:** Standard, Rounded or Rounder — scales window, menu, button and
  custom-painted card corner radii across the shell.
- **Reduce motion:** disables egui interface animations (hover/menu easing).
- **Editor font:** Small, Default, Large or Extra large — scales body, heading,
  code and table text without resizing the surrounding chrome.
- **Vault:** **Back up vault** writes an encrypted SQLCipher snapshot to
  `exports/enclave-backup-<timestamp>.enclave`, a self-contained v3 container:
  the SQLCipher `VACUUM INTO` snapshot, the password-wrapped `vault.key`, and an
  encrypted attachment pack (document ids, file names and bytes under a key
  derived from the vault sync key), so nothing inside the backup is readable
  without the password or recovery phrase. **Restore from backup…** takes a
  backup file path (or **Browse…** opens the in-app `.enclave`/`.db`/`.sqlite`
  file browser), your password or 12-word recovery phrase and a confirmation
  box; it validates the snapshot (and decrypts/validates the attachment pack)
  on a staging copy, locks the app, swaps the database atomically, replaces
  the local attachments folder from the pack, writes the container's key file
  after a successful swap (so a fresh install can log in with the backup's
  password) and returns to the unlock gate. Legacy database-only and v2
  backups still restore with the recovery phrase and leave existing
  attachments untouched. Backups are capped at 512 MiB; attachments are bounded
  by the 512 MiB / 10,000-file pack limits. **Browse…** opens the OS-native
  file dialog and **In-app…** the built-in browser. See
  [ADR 0017](decisions/0017-self-contained-vault-backups.md).
- **About:** product line, version, **Update channel** (**Stable** or **Beta
  (pre-releases)**), and **Check for updates**. The check is opt-in and
  contacts GitHub's releases API for the selected channel (stable uses the
  latest release; beta ranks pre-releases with semver ordering); it shows the
  latest version, asset name/size and changelog notes. **Download update** streams the
  platform asset into `updates/` only after the core verifies GitHub's SHA-256
  digest and the pinned Ed25519 release signature. Launching the installer is
  manual for now.

The locked gate stays dark because the theme lives inside the vault; a light
theme is applied as soon as the vault unlocks.

## Sync

Select **Sync** in the sidebar (or **Sync devices** in the palette) to open the
LAN sync window. Sync is peer-to-peer and local-network-only: there is no
account, cloud relay or external server.

- **Enable sync on this device** starts the same core network used by Android.
  The preference is stored in the encrypted vault but treated as device-local
  (it does not travel to other devices). It auto-resumes after unlock.
- **This device** shows the listening address (`host:port`).
- **Peers** lists discovered or manually added devices with Connected/Waiting
  state. **Last synced** comes from the core's last successful snapshot merge
  or ack.
- **Add a peer by address** connects to a `host` and `port` manually for
  networks where mDNS discovery is blocked. The device being dialled needs the
  same vault and sync enabled.
- **Refresh** re-reads status. The window polls every two seconds while open;
  closing it leaves sync running. Core sync outcomes arrive even when the
  window is closed: a merge shows a toast with page/block counts, refreshes
  the sidebar lists and reloads the open page when there are no unsaved edits;
  a peer failure shows an error toast and refreshes status.

Both apps must hold the same vault key: a peer with a different vault is
rejected during the challenge-response handshake before any frame is sent.
Background sync without the window open and peer notifications are still
pending.

## AI

The desktop ships an **opt-in, off-by-default** AI panel
([#239](https://github.com/Pranesh-Selvaraj/Enclave/issues/239)). Nothing
leaves the device until you enable it and ask a question; no model runtime is
bundled, so it needs an OpenAI-compatible endpoint such as Ollama
(`http://127.0.0.1:11434/v1`), llama.cpp/llama-server, LM Studio or vLLM, or a
remote provider you explicitly consent to.

- **Configure:** open **AI settings…** from Settings, the **AI** sidebar entry
  or the Ask AI panel. Set the provider URL, chat model, embedding model and
  optional API key, then tick **Enable AI**. **Load models** queries the
  provider's OpenAI-compatible `/models` endpoint (same enabled/consent rules)
  and fills chat and embedding dropdowns under the text fields; the list
  clears when the URL changes. The key is stored in the encrypted vault
  settings and sent only as a Bearer token to that endpoint. A non-loopback URL
  shows the remote-consent checkbox, and the worker refuses requests until
  consent is recorded.
- **Index:** **Build index** embeds active page text (up to 6,000 characters
  per page) into the vault's encrypted embeddings table; progress is shown and
  Stop cancels. Empty pages are skipped.
- **Ask:** type a question in **Ask AI** (Enter asks, Shift+Enter adds a
  newline). The app retrieves excerpts with full-text search and embedding KNN
  (FTS is the fallback), builds a numbered context within 6,000 characters,
  streams the reply, supports **Stop**, and lists **Sources** that open the
  page on click. The model may reply with a whole-reply
  `TOOL: search("query")` or `TOOL: list_pages()` directive; the app executes
  only those read-only vault lookups (at most two tool rounds) and nothing
  else. There are no write, shell, filesystem or network tools.
- **Privacy:** questions, retrieved excerpts and page titles go only to the
  configured endpoint. Prompts, answers and keys are never logged. Locking
  clears the key and the panel state; the settings live in vault settings
  (device-local today). The Android app has a matching opt-in **AI** screen
  (settings, model fetching, encrypted-vault indexing, streaming Ask with
  clickable sources and the same bounded read-only tool loop).

## Whiteboard

Above the document body, each page has a **Paper / Whiteboard** switch. The
whiteboard is an infinite canvas stored as one `whiteboard` block in the page,
so it travels with the encrypted vault and stays readable on Android and in
older vaults. The block id (`<doc id>-whiteboard`) and element shape are the
same as the retired app's.

- **Add:** **+ Sticky**, **+ Rect**, **+ Ellipse** and **+ Text** place an
  element in the middle of the view. Sticky notes and text open the editor
  immediately; double-click any element to edit its text.
- **Move and select:** click an element to select it (accent stroke), drag it to
  move. Dragging a frame also moves every element whose centre lies inside it.
  Drag the empty canvas to pan. Scroll over the canvas to zoom around the
  pointer; **Fit** frames all elements.
- **Resize:** a selected element shows eight resize handles (corners and edge
  midpoints) with directional cursors. Drag any handle to resize; the opposite
  edge stays anchored, elements keep a 24-unit minimum size, and arrows show two
  endpoint handles instead so they can be lengthened, shortened or re-angled.
  Handles are not shown while presenting or exporting.
- **Draw tools:** the **Tool** picker on the second toolbar row chooses
  **Select**, **Sticky**, **Rectangle**, **Ellipse**, **Arrow**, **Text**,
  **Frame**, **Page embed** or **Mind map**. With a drawing tool active, drag on
  the canvas to size the element from the press point; a click without dragging
  places the default-size element at that point (and opens the text editor for
  Sticky/Text/Mind map, or the page picker for Page embed). Small drags fall
  back to default sizes. Creating one element returns the tool to **Select**,
  and **Esc** cancels an armed tool. Dragging an Arrow in any direction keeps
  its start and end points, including up-left arrows.
- **Additional elements:** **+ Arrow** draws an arrow between its two corners;
  **+ Frame** creates a titled frame for grouping/presentation order;
  **+ Page** creates an embed card and opens a page picker (double-click the
  card to open that page, or right-click to choose another); **+ Mindmap** adds a
  node. With a mind-map node selected, **Tab** (or right-click **Add child**)
  adds a connected child to the right and below its siblings, with curved
  parent edges. Dragging a node carries its whole descendant subtree, deleting
  a node removes its descendants, and **Tidy** arranges the selected tree's
  children recursively with 24-unit gaps; with no mind-map selected, **Tidy**
  aligns every mind-map tree. Text edits auto-size node width.
- **Present:** **Present** opens a full-window presentation of the frames in
  top-to-bottom, left-to-right order. Each frame is fitted and clipped to its
  bounds with the frame title, slide count and previous/next controls; use
  **←**, **→**, **Space**, **↑**/**↓** or the on-screen buttons to navigate, and
  **Esc** or **Exit (Esc)** to return to the editor.
- **Export PNG:** **Export PNG** renders the whole whiteboard (background, grid
  and elements, with 48 world units of padding) to
  `<page title>-whiteboard.png` in the app's `exports/` folder and reports the
  path in a toast. The image is captured at the current window resolution (not
  the retired canvas's fixed 2× supersampling); native Save dialogs remain
  pending.
- **Delete:** select an element and press **Delete**/**Backspace**, use the
  **Delete** toolbar button, or right-click it and choose **Delete element**.
  Deleting a mind-map node also removes its descendant subtree.
- **Edit:** double-click an element, press the **Edit** toolbar button, or
  right-click it and choose **Edit text**. Sticky note height grows to fit its
  text. The toolbar shows the current zoom and the page header reflects
  whiteboard saving state. The board fits its content the first time it opens
  after a page load.
- **Saved:** edits autosave after a short pause and on page switch, lock and
  close. The canvas starts on **Paper** for each page; the whiteboard content is
  retained.


## Split view

Choose **Open split view** from the page ⋯ menu or run **Split view** in the
command palette to edit two pages side by side. The right pane automatically
loads another page; use its page menu to choose a different one. Drag the
centre divider to change the pane widths, and close the right pane with its
**×** or the same menu/palette action.

Both panes save independently: edits in the right pane show their own
Saved/Unsaved state, autosave after a short pause, flush on **Ctrl/Cmd+S**,
pane switch, closing split view, lock and quit, and never overwrite the left
page. The right pane supports normal text editing, Enter/Backspace, Tab list
and table actions, task toggles, callout type changes, toggle blocks and
bookmark/page-embed edit dialogs; the page header, formatting bubble, slash
menu, block drag handles and per-page Markdown source stay in the left pane.
The divider position and split state are session-only.

## Markdown source and export

The page ⋯ menu's **Markdown source…** action opens the page body as editable
Markdown. **Copy Markdown** exports that text to the clipboard, and **Save .md
file** writes it into the app's exports folder and reports the saved path in a
toast; **Save .html file** writes a complete self-contained HTML page (`<title>`
from the page title, embedded styles, escaped text and sanitised
http/https/mailto/fragment/relative URLs) into the same folder; **Apply to
page** parses the text back into blocks as one undoable edit,
so Ctrl/Cmd+Z restores the previous document. Escape or **Cancel** dismisses
the dialog.

Dropping `.md`, `.markdown` or `.txt` files onto the unlocked window imports
each file as a new page; the same import is available from the page ⋯ menu's
**Import Markdown file…** action, which opens a built-in file browser
(Up/Home, editable folder path, `.md`/`.markdown`/`.txt` files only): the
filename stem becomes the title (trimmed to 120 characters, falling back to
`Imported note`) and the text is parsed with the same Markdown converter.
Imports are limited to 2 MB and UTF-8; other file types are reported in the
toast. Export files are plaintext Markdown under the
app's `exports/` directory (as are exported whiteboard PNGs), so treat that folder as unencrypted. **Save .md as…** and **Save .html as…** use
the OS-native Save dialog; **Import Markdown file…** uses the OS-native Open
dialog, with **Import Markdown (in-app picker)…** as the built-in fallback.

The conversion covers headings 1–6, paragraphs, bold, italic, bold+italic,
strikethrough, inline code, links, bullet/ordered/task lists, code fences,
blockquotes, callouts (`> [!TYPE]`), collapsible toggles (`<details>` +
`<summary>`), horizontal rules, pipe tables and images (`![alt](src)`). The
page title is not included in the Markdown body. Nested bullet, ordered and
task lists round-trip with their indentation. Bookmarks and video links
export as ordinary Markdown links (video cards get a ▶ prefix), and page embeds export as `[[title]]`
wikilinks, so re-applying that Markdown produces a linked paragraph or
wikilink text rather than a bookmark or embed card. Paste from the system clipboard
into the source field with Ctrl/Cmd+V.

## Graph

Select **Graph** in the sidebar (or run **Graph view** from the command
palette) to see the vault's pages as a node-link graph. Nodes are active pages;
an edge joins two pages when either contains a `[[Page title]]` reference to the
other. Hovering a node or its label highlights its links, and clicking opens the
page. Dragging the background pans, scrolling zooms around the pointer, and
**Fit** frames the layout; **Refresh** rebuilds the graph from the current
vault.

The layout is a deterministic force-directed placement (the same links produce
the same shape) computed from the first 150 active pages sorted by title, with
archived pages excluded. Graph view is read-only: rename, link or delete pages
in the editor and refresh. The graph opens from the sidebar and the command
palette; it is not itself persisted as a setting.

## Command palette

Press **Ctrl/Cmd+K** or select **Search** (or **Command** in the footer). The
palette debounces full-text search as you type, matching page titles, body text
(with a snippet) and tags. With an empty query it lists recent pages. It also
lists matching actions: new page, new folder, find in page, graph view, sync
devices, trash, settings, light/dark theme, keyboard shortcuts and lock. Use
**Up/Down**, **Enter** and **Esc**.

## Document editing

Text blocks are native `TextEdit` widgets backed by the headless ProseMirror
engine. The canonical document shape is
[`core/core-db/tests/fixtures/block-schema-v1.json`](../core/core-db/tests/fixtures/block-schema-v1.json).

- **Page header:** page icon, inline title, star toggle and the **⋯** action
  menu (Tags…, Duplicate page, Save as template…, Markdown source…, Find &
  replace…, Import Markdown file…, Insert image…, Paste image from clipboard,
  Paste rich text from clipboard, Open split view, page info, Move to trash). With a block focused,
  the menu adds a **Block** group: move block up/down, duplicate block, delete
  block and **Turn into** (paragraph, headings 1–3, bullet/numbered/task list,
  code block).
- **Page icon & cover:** click the page icon to choose from a searchable
  emoji picker (~120 emojis with keywords; the sixteen presets come first),
  **Upload image…** for a custom PNG, JPEG, GIF or WebP icon up to 512 KB, or
  six gradient covers; **Remove icon/cover** clears them. Custom icons are
  stored as data URIs in the existing `icon` block, render in the header,
  sidebar, home cards/tiles and page pickers, and fall back to a glyph in
  Monochrome. Both icon types use the existing `icon`/`meta` blocks, so the
  sidebar icon updates immediately.
- **Tags:** the strip under the header shows `#tag ×` chips; click a chip to
  remove it, or type in **Add tag** and press Enter. Tags are trimmed,
  deduplicated case-insensitively, and limited to 50 per page and 64 characters
  each.
- **On this page / Backlinks:** the **≡** button toggles a right rail. **On this
  page** lists headings (indented by level) and focuses the block on click.
  **Backlinks** lists pages containing `[[this page title]]`, with a snippet;
  click one to open it. The rail is on by default and closes with the same
  button.
- **Paragraphs, headings, quotes, code blocks, callouts and rules** render and edit.
- **Callouts:** insert a Callout from the slash menu (`/callout`) or a block grip's **Insert block** menu. The header chip shows the type icon and name; clicking it cycles Info → Tip → Warning → Danger, changing the tinted frame and accent. Callout JSON uses the retired editor's `callout` node with a `type` attribute; existing callouts stay compatible.
- **Databases:** insert a Database from the slash menu (`/database`) or block insertion menu. It renders the retired editor's `database` atom and `attrs.data` JSON with one default `Name` text column and one row. **Table**, **List**, **Kanban**, **Gallery** and **Timeline** views are available from the header: Kanban groups cards by a Select column (choose the group in the header; rows without an option show under No status), Gallery shows two-column field cards, and Timeline groups by the first Date column falling back to each row's updated/created timestamp. Rename columns inline, open a column's menu to switch between Text, Number, Checkbox, Date, Select, Multi-select, URL, Email, Progress, Created, Updated and Relation (checkbox conversion coerces cells to booleans and other conversions stringify them), sort ascending/descending or clear sort, delete non-last columns, edit cells inline, add/delete rows and add columns. Select and Multi-select cells open an option menu (chips pick/toggle and × removes an option); add, rename, dedupe and remove options in the **Edit options…** dialog from the column menu, saved as one undo step. **Filter** opens per-column filter inputs (case-insensitive contains over cell text/checkbox values, AND across columns) with an "N shown" count; filters persist in the block. Progress columns render a 0–100 slider with percentage; Created/Updated columns show read-only dates; Date/URL/Email fields show input hints. Relation cells open a searchable **Link a page** picker over active pages, display the linked page title (click opens it), and provide × to clear. Existing old-database unknown fields are preserved on save, and Markdown export writes the table as pipe rows. **Linked view** in a source database's header inserts a read-only mirror after it (`sourceId` set to the source's data id). The mirror renders every view without edit controls, hides add/delete/filter/column menus and shows a LINKED badge; saving any change to the source refreshes every linked mirror in the document atomically. Drag a Kanban card by its header grip (⠿) onto another lane to update the grouping Select cell using egui drag-and-drop; the target lane highlights. Timeline offers **Add date column** when no Date column exists, creating one and placing un-dated rows under No date. Deleting a source leaves the last mirror data in place.
- **Toggles:** insert a Toggle from the slash menu (`/toggle`) or a block grip's **Insert block** menu. The summary row is editable; Enter moves into the body, and the chevron collapses or expands the body (collapsed state is stored in `attrs.collapsed`). Backspace at the start of the summary unwraps the toggle and keeps its body. Toggle nodes use the retired editor's `toggleBlock` + `toggleSummary` schema.
- **Page embeds:** choose **Page embed** from the slash/insert block menu to pick another page (searchable list). The card shows the page icon and title; clicking opens the embedded page and right-clicking offers **Change embedded page…**. Embed nodes use the retired editor's `pageEmbed` node with `docId` and `title` attributes; an old embed with an empty `docId` shows an **Embed a page…** button to choose one. The card title comes from the stored title until the embed is changed.
- **Bookmarks:** choose **Bookmark** in the slash/insert block menu, enter a URL (or bare host such as `example.com`, which becomes `https://example.com`) and an optional title. The card shows a letter avatar, title, host, **Open** (default browser) and **Edit** buttons. Only `http://` and `https://` links open; no network metadata is fetched. Bookmarks use the retired editor's `bookmark` node with `url` and `title` attributes and insert followed by a fresh paragraph.
- **Video links:** choose **Video** in the slash/insert block menu or **Insert video…** in the page ⋯ menu, enter a video URL (YouTube, Vimeo or any HTTP(S) link; a bare host becomes `https://`) and an optional title. The card shows a ▶ badge, title, host and **Open** (default browser); no metadata is fetched and there is no embedded player. Video links use the retired editor's `video` atom with `url` and `title` attributes, insert followed by a fresh paragraph, undo as one edit, and export to Markdown as `[▶ title](url)` and to safe `<figure class="video">` HTML.
- **Marks:** select text, then use **B**, *I*, **S** or `</>` in the bottom
  toolbar, or the floating bubble that appears above the selection.
- **Task lists:** click the checkbox to toggle a task through the core.
- **Lists:** put the caret in a block and use **• List**, **1. List** or
  **☑ Task** in the toolbar to create a list or change its type. In an empty
  paragraph, typing `- ` or `* ` starts a bullet list, `1. ` an ordered list,
  `[] ` or `[ ] ` a task list, and `# ` through `### ` a heading.
- **Block handles:** hover a top-level block to reveal a grip in the left
  margin. Click it to open **Insert block** at that position — Paragraph,
  Heading 1–3, Bullet/Numbered/Task list, Code block or Table — or drag it up
  or down; a preview card follows the pointer, an accent line shows where the
  block will land, and dropping keeps the caret in the moved block. Only top-level blocks move as a unit; nested
  items stay with their list or quote.
- **Slash menu:** type `/` at the start of a paragraph to open the block menu.
  Keep typing to filter (for example `/hea`), use **Up/Down** to choose and
  **Enter** to insert; **Esc** closes it. Commands cover headings 1–3, bullet,
  numbered and task lists, code blocks, callouts, tables, bookmarks, video
  links, toggles, page embeds, page links, images, file attachments, databases
  and a 2 × 2 table. **Page link** opens a searchable page picker and inserts a plain
  `[[Title]]` wikilink into the block, which the backlinks rail resolves;
  **Image** opens the OS-native image picker (**Insert image (in-app picker)…)**
  uses the built-in browser) and **File attachment** opens the OS-native file
  dialog (with **Attach file (in-app picker)…** as fallback).
- **Code blocks:** the block header shows its language (or **Plain text**);
  open the menu to pick one of 18 common languages. The choice is one undoable
  edit and round-trips through Markdown fences and HTML export.
- **Tables:** click a cell and edit it. **Tab** moves to the next cell and
  **Shift+Tab** to the previous cell, wrapping at the table edges. Cell
  navigation does not mark the note dirty or create undo history. The
  **Table** toolbar menu inserts a 2 × 2 table, adds rows/columns below or to
  the right, deletes the current row/column while keeping at least one of
  each, and changes the current column's width (**Wider column** / **Narrower
  column**, clamped 60–600 px, or **Reset column widths**); each action is one
  undoable edit. Widths are stored as the retired editor's `colwidth` attrs on
  cells. Merged cells are not implemented.
- **Images** embed locally: choose **Image** from the slash menu or Insert block
  grid, **Insert image…** or **Paste image from clipboard** from the page ⋯
  menu, or drop a PNG, JPEG, GIF or WebP onto the unlocked window with a page
  open. Files up to 2 MB are sniffed by magic bytes and stored as a
  `data:image/<type>;base64,...` source inside the encrypted `image` block,
  so they render inline, travel with the document in backups and LAN sync,
  and survive HTML export. Clipboard images (RGB/RGBA) are encoded to PNG
  first. Unsupported formats (for example SVG) are not embedded and drop as
  attachments; remote/path sources render as a placeholder with their alt
  text. External attachment storage is not implemented.
- **File attachments:** choose **File attachment** from the slash menu or
  Insert block grid, **Attach file…** from the page ⋯ menu, or drop a file
  that is not Markdown or a supported image onto the unlocked window with a page open. Any
  regular file up to 25 MB is copied by the core into
  `attachments/<page id>/` under the app data directory and the page gets a
  `file` block (`path`, `name`) compatible with the retired editor's file
  node. The card shows a 📎, the file name and path, and **Open** launches the
  system handler through a percent-encoded `file://` URL. Markdown export
  writes `[name](<attachments/<page id>/<name>>)` and HTML export writes a
  sanitized `<div data-file>` link using the same vault-relative path (other
  absolute paths degrade to their basename) so host directories are not
  leaked. Total attachment storage is capped at 512 MiB per vault, and
  permanently deleting a page from Trash removes its attachment folder
  (archiving keeps it so restore works). Backups carry the attachments in an
  encrypted pack; attachment bytes stay on this device until sync v4.
- **Page links:** typing `[[` inside a paragraph opens a floating page picker
  filtered by page title. **Up/Down** choose, **Enter** or a click inserts
  `[[Title]] ` as one undoable edit with the caret after the link, and **Esc**
  closes the picker; typing `]`, a nested `[` or a newline cancels the trigger.
  Existing `[[Title]]` text resolves in the backlinks rail. `@` mentions are
  not implemented yet.
- **Markdown paste:** pasting multi-line Markdown (headings, lists, tasks,
  tables, quotes, code fences, marks, images) into a top-level paragraph
  converts it into blocks as one undoable edit; the split view uses the same
  path. A single line pasted inline (for example `**bold**`) stays literal
  text; use the Markdown source dialog for single-line syntax.
- **Rich-text paste:** page ⋯ **Paste rich text from clipboard** reads HTML from
  the clipboard (up to 2 MB), converts headings, paragraphs, bold/italic/
  strike/code, safe links, nested lists, blockquotes, fenced code and simple
  tables into Markdown, then inserts the resulting blocks after the current
  block as one undoable edit. Scripts, styles, raw tags, attributes and unsafe
  URLs (`javascript:`, `data:`, etc.) are dropped; the clipboard is never
  rendered as HTML.
- **Find & replace:** press **Ctrl/Cmd+F** or choose **Find & replace…** from
  the page ⋯ menu. Matching is non-overlapping across every text block
  (headings, paragraphs, code, callouts, lists, quotes and table cells), with a
  **Case sensitive** option, a match count and context snippet, **Previous** /
  **Next** navigation, **Replace** for the current match and **Replace all** as
  a single undo step. **Esc** or **Close** dismisses the dialog.
- **Saving:** edits autosave after roughly 700 ms of inactivity. **Ctrl/Cmd+S**
  saves immediately, and locking or switching notes flushes pending edits.
- **Undo/redo** are the arrow buttons in the toolbar, **Ctrl/Cmd+Z** and
  **Ctrl/Cmd+Shift+Z** (or **Ctrl/Cmd+Y**). A block drag is one undo step.

## Keyboard shortcuts

| Key | Behaviour |
| --- | --- |
| Enter | Split the current block; in a list or task item, create a new sibling item |
| Backspace at the start | Merge a non-list block with the previous one; on an empty list item, remove the item |
| Tab | Move to the next table cell; otherwise nest a list item |
| Shift+Tab | Move to the previous table cell; otherwise outdent a list item |
| Ctrl/Cmd+N | Create a note |
| Ctrl/Cmd+F | Find and replace in the open page |
| Ctrl/Cmd+L | Save and lock the vault |
| Ctrl/Cmd+B | Collapse or expand the sidebar |
| Ctrl/Cmd+K | Open the command palette |
| Ctrl/Cmd+S | Save the open note immediately |
| Ctrl/Cmd+Z | Undo the last document edit, including a block move |
| Ctrl/Cmd+Shift+Z / Ctrl/Cmd+Y | Redo |
| Esc | Clear search or close the active note/folder/tag dialog |
| Enter on the gate | Submit the password form when it is ready |

Tab is deliberately kept inside the document editor. In a code block it inserts
a literal tab; outside a list or table it does nothing rather than moving focus.

The same list is available in the app: run **Keyboard shortcuts** from the
command palette or use **Keyboard shortcuts…** at the bottom of Settings to open
the grouped reference (Navigation, Vault, Editing) and close it with Escape.

## Accessibility

The desktop uses egui's AccessKit integration:

- Password fields are associated with their visible labels and report a
  password-input role.
- The painted lockup is exposed as an image named “Enclave lockup”.
- Icon-only toolbar controls (undo, redo, marks, lists and table actions) have
  spoken names instead of glyph-only labels.
- Task checkboxes report a checkbox role and their checked state.
- The note title field is named “Note title”.

This is groundwork, not a completed accessibility acceptance pass. A real
screen-reader run (NVDA on Windows, Orca on Linux, VoiceOver on macOS), a
keyboard-only pass and an IME pass with CJK/dead-key/combining input are still
required before desktop can leave the preview state.

## Known gaps

The desktop is still missing the native editing-bar gate (real IME coverage,
screen-reader and keyboard-only acceptance, and a real-UI 2,000-block latency
pass — automated engine and headless-frame budgets exist), attachment sync,
OS-native menus, background sync notifications, bundled local AI inference and
table merged cells.
List-item mouse hit-testing needs a manual pass
(#249). The release workflow builds and signs installers, but the tag cut is
paused until versions, signing secrets and the Apple notarisation setup are in
place.

Do not treat this preview as a replacement for the historical Tauri desktop for
daily data. The vault and block formats are shared, but the surrounding
workflows are still being transferred.

## Related documents

- [Desktop feature parity](plans/desktop-feature-parity.md)
- [Architecture decision 0013](decisions/0013-fully-rust-desktop.md)
- [Native-only repository decision 0014](decisions/0014-native-only-repository.md)
- [Brand assets](brand/README.md)
- [Desktop build and test notes](../apps/desktop/README.md)
