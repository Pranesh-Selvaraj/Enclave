<p align="center">
  <br>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/lockup-dark.svg">
    <img src="docs/brand/lockup.svg" width="470" alt="Enclave">
  </picture>
  <br>
</p>

<h3 align="center">A private, local-first knowledge base for desktop and Android.</h3>

<p align="center">
  Encrypted at rest. Synced directly over your own Wi-Fi. No cloud, no account, no telemetry.
</p>

<p align="center">
  <a href="https://pranesh-selvaraj.github.io/Enclave/"><strong>Website</strong></a> ·
  <a href="#features">Features</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#build-and-test">Build</a> ·
  <a href="#documentation">Docs</a> ·
  <a href="https://github.com/Pranesh-Selvaraj/Enclave/issues">Issues</a>
</p>

<p align="center">
  <a href="https://github.com/Pranesh-Selvaraj/Enclave/actions/workflows/desktop.yml"><img src="https://github.com/Pranesh-Selvaraj/Enclave/actions/workflows/desktop.yml/badge.svg?branch=main" alt="Desktop CI"></a>
  <a href="https://github.com/Pranesh-Selvaraj/Enclave/actions/workflows/android-app.yml"><img src="https://github.com/Pranesh-Selvaraj/Enclave/actions/workflows/android-app.yml/badge.svg?branch=main" alt="Android CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-2ea44f" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/rust-1.95%2B-orange" alt="Rust 1.95+">
  <img src="https://img.shields.io/badge/Android-arm64-3DDC84" alt="Android arm64">
</p>

---

## At a glance

| | |
| --- | --- |
| **2 native apps** | Rust desktop and Kotlin/Compose Android, sharing one core |
| **1 encrypted vault** | SQLCipher, AES-256-CBC + HMAC-SHA512, Argon2id key derivation |
| **0 cloud services** | No account, no telemetry, no Enclave server |
| **85 core tests · 133 desktop tests** | Contract fixtures, crypto, storage, editor, worker and latency tests |
| **v1 vault · v1 block JSON · v3 sync** | Versioned, fixture-tested, forward-migrated |
| **12-word recovery** | BIP39 mnemonic; the only copy of the key is yours |
| **LAN-only** | mDNS discovery, WebSocket transport, XChaCha20-Poly1305 frames |
| **MIT** | Fully open source, including the editor engine |

> **Project status:** the repository is native-only. The native Android app is the release-shaped side of the product, while the Rust desktop is an actively developed preview with broad feature coverage but no signed installers or update path yet. Tag releases are paused until the native release pipelines land; see [`docs/STATUS.md`](docs/STATUS.md). The website below is the best way to see the product.

<p align="center">
  <a href="https://pranesh-selvaraj.github.io/Enclave/"><strong>Take the interactive product tour →</strong></a>
</p>

## Choose your path

| I want to… | Start here |
| --- | --- |
| **Use Enclave** | [Website tour](https://pranesh-selvaraj.github.io/Enclave/) · [Features](#features) · [Security](#security) |
| **Build or embed it** | [Architecture](#architecture) · [Contract](docs/CONTRACT.md) · [Build and test](#build-and-test) |
| **Contribute** | [Open issues](https://github.com/Pranesh-Selvaraj/Enclave/issues) · [Contributing](CONTRIBUTING.md) · [Decisions](docs/decisions/README.md) |
| **Audit the model** | [Security policy](SECURITY.md) · [Contract](docs/CONTRACT.md) · [History](docs/HISTORY.md) |

<details>
<summary><strong>What is inside a vault?</strong></summary>

The vault is one SQLCipher-encrypted SQLite file containing documents, blocks, folders, settings and derived search data. The master key is derived from your password/recovery phrase and exists in memory only while unlocked.

Sync carries **documents, blocks and folders**. Full-text indexes, embeddings and device settings stay local; the encryption key never leaves the device. No AI provider is contacted unless you enable AI, configure a provider and ask a question; that explicitly configured endpoint is the only optional outbound traffic.

</details>

## Why Enclave

- **Your notes never leave your devices.** The vault is encrypted before it touches disk. Sync is peer-to-peer on your LAN, not a relay.
- **Native, not a web app in a window.** A Rust desktop and a Kotlin/Compose Android app, both on one audited Rust core. No browser engine, no JavaScript runtime, no C ABI.
- **A real workspace, not a text box.** Rich text, tables, tasks, code, databases, a whiteboard, a backlink graph and split view.
- **AI on your terms.** Opt-in, local-first retrieval, explicit remote consent, citations, and agent tools that the app executes after approval — not the model.
- **Open source end to end.** MIT core, fixtures and editor engine. The security model is documented; the vault format is versioned.

## Contents

- [Choose your path](#choose-your-path)
- [Features](#features)
- [For users](#for-users)
- [For developers](#for-developers)
- [Architecture](#architecture)
- [Tech stack](#tech-stack)
- [Platforms](#platforms)
- [Editor](#editor)
- [Whiteboard, databases and graph](#whiteboard-databases-and-graph)
- [Sync](#sync)
- [Local AI](#local-ai)
- [Security](#security)
- [Build and test](#build-and-test)
- [Repository layout](#repository-layout)
- [Documentation](#documentation)
- [Contributing](#contributing)
- [License](#license)

## Features

### Vault and account

- One encrypted vault per install, created with a password and a 12-word recovery phrase shown once.
- Unlock with the password or, if it is forgotten, reset it from the gate using the 12-word recovery phrase; a self-contained backup carries the password-wrapped key file so a fresh install restores with the backup's password, and the 12-word recovery phrase always works; legacy database-only backups still restore with the recovery phrase.
- Auto-lock and manual lock on both apps; encrypted self-contained backup (`enclave-backup-*.enclave`: SQLCipher snapshot + password-wrapped key file + encrypted attachment pack) and restore are in both apps (desktop takes a backup path or the OS-native Open dialog in Settings → Vault).
- No account, no Enclave server, no telemetry. The app works fully offline.

### Notes and knowledge

- Notes with headings, rich text, lists, tasks, quotes, callouts, toggles, code, tables, bookmarks, video links, page embeds, PNG/JPEG/GIF/WebP images and links.
- Folders, tags, favourites, search, trash and archive. (The desktop has a nested folder tree with create/rename/move/delete, tags, favourites, sidebar views, a command palette and a trash view with restore; Android has its own layouts, nested folders, templates and a Trash screen with restore and confirmed permanent delete.)
- Page links, backlinks and a table of contents. A **Page link** picker (slash menu and Insert block grid) inserts `[[Title]]` links that resolve in the backlinks rail; typing `[[` in a paragraph opens an inline page picker that completes the link. `@` mentions are planned.
- Android layouts (List, Gallery, Cards, Icons), sorting and one-handed search; user-created templates on both apps (stored device-locally in the vault).
- Desktop sidebar, split view, graph view and command palette.
- Built-in templates (Blank, Checklist, Meeting Notes, Project Plan, Daily Journal, Book Notes) plus user-saved templates from any page (desktop **Save as template…**, Android template editor).

### Editor

- Block-based ProseMirror JSON document model shared by both apps.
- Marks: bold, italic, strike, inline code and links.
- Nested lists, tasks, quotes, callouts, toggles, dividers and fenced code.
- Tables with headers, cell editing, row/column operations and configurable column widths (Wider/Narrower/Reset in the Table menu, stored as Tiptap `colwidth` on cells).
- Code blocks with a language picker; the language round-trips through Markdown fences and HTML export.
- Embedded PNG, JPEG, GIF and WebP images on desktop (up to 2 MB, chosen via slash/insert **Image**, page ⋯ **Insert image…**, page ⋯ **Paste image from clipboard**, or dropped onto the window) stored inline in the encrypted page block so they render offline and sync with the document; unsupported formats drop as attachments.
- File attachments on desktop (any file up to 25 MB, via slash/insert **File attachment**, page ⋯ **Attach file…**, or dropped onto the window) copied into the vault's per-page attachments folder and opened with the system app. Total attachment storage is capped at 512 MiB per vault, permanent page deletion removes its attachment folder (trash/archive keeps it), and exports rewrite vault paths relative to `attachments/<page id>/<name>`; backups carry attachment names and bytes in an encrypted pack, while cross-device transfer waits on sync v4.
- Rich-text clipboard paste on desktop: page ⋯ **Paste rich text from clipboard** converts clipboard HTML (headings, paragraphs, marks, links, lists, quotes, code, tables) into sanitized blocks as one undoable edit; raw tags, scripts/styles and unsafe URLs are dropped.
- Slash commands, bubble formatting menu, block drag handles and block menu (desktop).
- Markdown source toggle, Markdown and self-contained HTML export (clipboard, `.md`/`.html` or **Save .md/.html as…**), Markdown drop-import, and OS-native Open/Save dialogs on desktop (XDG desktop portal on Linux, native dialogs on Windows/macOS) for Markdown import, images, attachments, restore and Save-as, with a built-in in-app browser as fallback; encrypted whole-vault backup and restore on both apps (Android SAF picker, desktop Settings → Vault with both native and in-app pickers). OS-native menus are still planned.
- Find and replace in the open page on desktop (case-sensitive toggle, match count/snippet, previous/next, replace and one-step replace all).
- Undo/redo, autosave and a native text surface that respects the platform's IME.

### Whiteboard, databases and graph (desktop preview)

- **Whiteboard:** infinite canvas, stickies, shapes, arrows, text, frames, page embeds, mind maps, presentation mode and PNG export.
- **Databases:** typed rows, multiple column types, table/kanban/list/gallery/timeline views, grouping, sorting, filters and linked databases.
- **Graph:** backlink graph with zoom, pan and page focus.
- **Split view:** two pages side by side, both autosaving.

### Android integration

- **Android:** home-screen widgets, pinned note, quick capture, Quick Settings tile, launcher shortcuts and share target; foreground sync service; Keystore-wrapped widget cache; SAF backup; release-build screenshot protection (gate, recovery, home and notes; note screenshots are opt-in) and a recent-apps preview toggle.
- **Desktop:** keyboard shortcuts, themes (Auto/Dark/Light/Monochrome), accent colours, density, typefaces, Monochrome and OLED mode, a LAN sync screen (enable/disable, discovered peers, manual host:port connect, last sync), vault backup/restore, and opt-in update check with verified download. Native menus, file pickers, tray quick capture, wallpaper widget, notifications and global shortcuts are planned ([#240](https://github.com/Pranesh-Selvaraj/Enclave/issues/240)).
- **Updates:** opt-in only, with **Stable** and **Beta (pre-releases)** channels on desktop and Android. The core verifies downloads against SHA-256 and a pinned Ed25519 signature; desktop Settings → About and Android Settings → Updates check for and download the verified platform asset (desktop into `updates/`). Launching the installer automatically and signed/notarised installer assets await the native release cut ([#241](https://github.com/Pranesh-Selvaraj/Enclave/issues/241)).

## For users

Start with the [website](https://pranesh-selvaraj.github.io/Enclave/) for the interactive product tour, then read [SECURITY.md](SECURITY.md) for the data model.

- **Private by default.** The vault is encrypted at rest; the encryption key exists in memory only while unlocked.
- **Offline by default.** Create, edit and organise pages with no network. Sync is an enhancement, not a requirement.
- **Yours for the long term.** The vault is a SQLite file you can back up, restore and read with an open format. The recovery phrase is the root of access.
- **No lock-in.** Markdown and self-contained HTML export, plus Markdown drop-import, on desktop; encrypted whole-vault backup and restore on both apps.

## For developers

Enclave is deliberately small at the boundaries:

- **One shared core.** [`core/`](core/) owns the vault, crypto, storage, search, sync and updates. Android uses UniFFI; the desktop depends on `core-api` as a Rust crate.
- **No webview, no C ABI, no JavaScript UI runtime.** The desktop editor engine is in-house and headless; the Android editor is Kotlin/Compose over the same JSON contract.
- **The contract is executable.** Vault schema, block JSON and sync frames have golden fixtures; `cargo test --manifest-path core/Cargo.toml` is the gate.
- **Everything is documented.** ADRs explain the decisions; [`docs/CONTRACT.md`](docs/CONTRACT.md) explains the four versioned surfaces; [`docs/STATUS.md`](docs/STATUS.md) is the living handoff.
- **Build in minutes.** Commands are in [Build and test](#build-and-test); CI runs the core, desktop and native Android jobs.

## Architecture

```mermaid
graph TD
    D["Rust desktop<br/>egui + headless editor"] --> C["Shared Rust core<br/>core-api"]
    A["Native Android<br/>Kotlin + Compose"] -->|UniFFI / JNA| C
    C --> DB[("SQLCipher vault<br/>documents · blocks · FTS · vectors")]
    C --> NET["LAN sync<br/>mDNS + WebSocket"]
    NET --> P["Another Enclave device"]
```

The core is the only implementation of cryptography, storage, the block schema, search and sync. It exposes one shell-agnostic API. The desktop links it directly; Android consumes it through typed UniFFI bindings. Neither shell implements vault logic.

Every page is a block document stored as ProseMirror/TipTap JSON. The same document opens on desktop, Android and historical vaults. Sync exchanges documents, blocks and folders with document-level last-write-wins.

## Tech stack

| Layer | Technology |
| --- | --- |
| **Core** | Rust: `core-db` (SQLite + SQLCipher, FTS5, `sqlite-vec`), `core-network` (mDNS + WebSocket), `core-api` (shell-agnostic API, UniFFI) |
| **Desktop** | Rust, `eframe`/`egui`, an in-house headless block engine |
| **Android** | Kotlin, Jetpack Compose, Glance widgets, JNA + UniFFI |
| **Storage** | SQLite + SQLCipher (AES-256-CBC + HMAC-SHA512) |
| **Keys** | BIP39 12-word mnemonic; Argon2id (64 MiB, 3 passes, 4 lanes); AES-256-GCM for `vault.key` |
| **Sync** | mDNS discovery, WebSocket, HMAC-SHA256 auth, XChaCha20-Poly1305 sealed frames |
| **Search** | FTS5 + `sqlite-vec` ANN inside the encrypted database |
| **AI** | Desktop and Android preview: opt-in OpenAI-compatible chat/embeddings (local Ollama/llama.cpp/LM Studio/vLLM or explicitly consented remote), vault-wide RAG with FTS fallback and citations, model listing/pickers, read-only allowlisted vault tools and streaming Ask with sources on both apps. Bundled local embeddings still planned ([#239](https://github.com/Pranesh-Selvaraj/Enclave/issues/239)) |
| **Website** | Static HTML/CSS/JS assembled by a Node script; GitHub Pages |

## Platforms

| Platform | Target |
| --- | --- |
| **Android** (arm64) | Native Kotlin + Compose app; feature slice, real-device pass pending (#188) |
| **Linux** (x86_64) | Native Rust desktop development preview; AppImage/`.deb` packaging in the release workflow, tag cut pending (#241) |
| **Windows** (x86_64) | Native Rust desktop development preview; NSIS `.exe` packaging in the release workflow, tag cut pending (#241) |
| **macOS** (Apple Silicon) | Native Rust desktop development preview; `.dmg` packaging/notarisation in the release workflow, tag cut pending (#241) |
| **iOS** | **Roadmap** — a native iOS app is planned on the same Rust core; the versioned contract is designed to support it. See the [roadmap](https://pranesh-selvaraj.github.io/Enclave/#roadmap). |

## Editor

Every page toggles between **Paper** (documents) and **Whiteboard** (infinite canvas).

### Paper blocks

| Block | What it does |
| --- | --- |
| Text, headings 1–3 | Base document flow with a slash menu and block types |
| Bullet, numbered and task lists | Nested lists and task toggles that write through the core |
| Quote, callout, toggle, divider | Structural blocks for notes and documents |
| Code block | Monospace editing with a language label |
| Table | Header row and editable cells |
| Bookmark | A URL card |
| Video link | A video URL card that opens in the default browser |
| Page embed | An inline card for another page |
| Image | Embedded PNG, JPEG, GIF or WebP image up to 2 MB |
| File attachment | A PDF or any attached file, copied into the vault's attachments folder and opened with the system app |
| Database and linked database | Typed rows with table/kanban/list/gallery/timeline views |
| Template | Start from a checklist, meeting notes, project plan, journal, book notes or a saved user template (desktop and Android) |

Embedded PNG, JPEG, GIF and WebP images render inline on desktop; file attachments and video links show cards with **Open**, and unsupported image formats (such as SVG) attach as files. Attachments travel inside encrypted backups; cross-device attachment transfer remains part of sync v4 ([#239](https://github.com/Pranesh-Selvaraj/Enclave/issues/239), [#258](https://github.com/Pranesh-Selvaraj/Enclave/issues/258)), and inline video playback remains planned ([#237](https://github.com/Pranesh-Selvaraj/Enclave/issues/237)).

Formatting lives on the selection: bold, italic, strike, inline code and links. The block handle duplicates, removes, cuts and copies blocks. Page links and backlinks connect the vault; typing `[[` completes `[[Title]]` inline links, and the outline panel tracks the current heading. `@` mentions are planned.

### Editor chrome

- Command palette (`Ctrl/Cmd+K`), new page and sidebar toggle.
- Page emoji (searchable picker) or an uploaded custom icon image (PNG/JPEG/GIF/WebP up to 512 KB), cover, tags and favourite state.
- Created/modified time and word count.
- Delete-to-trash with restore (desktop).
- Markdown source toggle and Markdown export/import (desktop).

## Whiteboard, databases and graph

The whiteboard, databases, graph and split view are implemented in the Rust desktop preview. Android cross-editor parity is still in progress.

## Sync

Sync is **LAN-only and peer-to-peer**:

1. Both devices advertise over mDNS (`_enclave._tcp.local`) or connect to a manually entered `host:port`.
2. They open a WebSocket and perform a challenge-response handshake using a key derived from the vault seed phrase.
3. After authentication, every frame is sealed with XChaCha20-Poly1305 under a per-session key.
4. Peers exchange a digest, request what they need, send documents/blocks/folders, merge with document-level last-write-wins and acknowledge.
5. The Android foreground service keeps sync alive with a visible notification. The desktop **Sync** screen enables the same core network, shows this device's address, discovered peers (Connected/Waiting), last-sync time and a manual host:port connect for mDNS-blocked networks; the preference is stored device-locally in vault settings.

No relay, no cloud, no account. Devices on the same Wi-Fi see only ciphertext and an mDNS name. On Android the automatic-sync policy can be limited to **Always**, **Charging only**, **Wi-Fi only** (unmetered Wi-Fi) or **Manual** (a **Sync now** action); sync is still LAN-only in every mode. Sync assumes a network you control; do not sync across an untrusted network.

## Local AI

**Desktop and Android preview, opt-in and off by default** ([#239](https://github.com/Pranesh-Selvaraj/Enclave/issues/239)). On desktop, enable it from **Settings → AI settings** or the **AI** sidebar entry, point it at an OpenAI-compatible endpoint (Ollama `http://127.0.0.1:11434/v1`, llama.cpp/llama-server, LM Studio, vLLM, or an explicitly consented remote provider) and optionally add an API key (stored in the encrypted vault settings). **Load models** fetches the provider's `/models` list into chat and embedding pickers. Android has a matching **AI** screen in the home drawer with the same endpoint/model/key/consent settings and model fetching, **Build index**, **Ask** with streaming answers and clickable source pages, and the same bounded read-only `search`/`list_pages` tool loop. Nothing leaves the device until you enable AI and ask a question.

- **Retrieval:** **Build index** embeds active page text into the encrypted vault (`embeddings` + `sqlite-vec`); each question combines embedding KNN with full-text search as the fallback, restricted to active pages.
- **Answers:** the **Ask AI** panel streams the reply, can stop it, and lists source pages with snippets that open the page.
- **Agent behavior:** the model can request only the read-only tools `search("query")` and `list_pages()`; the app executes those itself in a bounded loop. There are no shell, filesystem, network or write tools, and the model never touches the vault directly.
- **Privacy:** a non-loopback provider URL requires explicit remote consent in AI settings; without it the app refuses the request. Questions, retrieved excerpts and page titles go only to the configured endpoint; prompts, answers and keys are never logged and no telemetry is sent.
- **Not yet:** inference still needs an OpenAI-compatible endpoint (no bundled local model runtime).

See [SECURITY.md](SECURITY.md) for the data boundary.

## Security

- **At rest:** SQLCipher with AES-256-CBC and HMAC-SHA512. The master key comes from a BIP39 mnemonic through Argon2id and exists in memory only while unlocked.
- **Key file:** `vault.key` stores the mnemonic re-encrypted with Argon2id (fresh salt) and AES-256-GCM under the password. It is useless without that password.
- **In transit:** mutually authenticated, encrypted LAN frames. Only devices with the same vault key can join; a wrong-key peer is rejected before any data.
- **Shell isolation:** desktop and Android own windows and input. Crypto, storage and sync stay in the core; no plaintext key material crosses the UI boundary.
- **Updates:** opt-in only. The core verifies downloads against SHA-256 (including GitHub's asset digest) and a pinned Ed25519 signature; desktop and Android surface the check.
- **No cloud:** the only optional outbound traffic is the AI provider you configure.

## Build and test

### Prerequisites

- **Rust** 1.95+ ([rustup.rs](https://rustup.rs)); the core builds on older stable, the desktop uses eframe/egui 0.37.
- **Linux desktop:** `libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev libssl-dev`.
- **Android:** JDK 21, Android SDK platform 36, build-tools 36.0.0, NDK 29.0.13846066, `cargo-ndk`, and the Android Rust targets.
- **Node.js** 24+ only for the static homepage.

### Core

```bash
source ~/.enclave-dev/env.sh
cargo test --manifest-path core/Cargo.toml
```

### Rust desktop

```bash
cargo test --locked --manifest-path apps/desktop/Cargo.toml
cargo clippy --locked --manifest-path apps/desktop/Cargo.toml --all-targets -- -D warnings
cargo fmt --manifest-path apps/desktop/Cargo.toml --check
cargo build --locked --manifest-path apps/desktop/Cargo.toml
cargo run --manifest-path apps/desktop/Cargo.toml
```

The desktop uses the same app-data directory as earlier Enclave builds (`com.enclave.app`) so it can open an existing vault. Set `ENCLAVE_APP_DIR` to isolate development. On WSL2/WSLg use `WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1`; see [`apps/desktop/README.md`](apps/desktop/README.md).

### Android

```bash
source ~/.enclave-dev/android-env.sh
./apps/android/scripts/build-core.sh
cd apps/android && ./gradlew assembleDebug testDebugUnitTest
```

Release signing uses `scripts/android-sign.sh`; the keystore environment is documented in the workflow. See [`apps/android/README.md`](apps/android/README.md).

### Website

```bash
node scripts/build-site.mjs
python3 -m http.server 8080 -d site-dist
```

### Release pre-flight

```bash
bash scripts/release-check.sh
```

It checks the desktop Cargo version, the Android `version.properties`, the CHANGELOG and Android `versionCode` ordering before a tag is cut.

## Repository layout

```
enclave/
├── core/                           # Shared Rust core, its own Cargo workspace
│   ├── core-db/                    # SQLCipher storage, FTS5, sqlite-vec, sync merge
│   ├── core-network/               # mDNS + WebSocket transport, handshake, sealed frames
│   └── core-api/                   # Shell-agnostic API; UniFFI for Android; Rust for desktop
├── apps/
│   ├── desktop/                    # Rust desktop: egui shell + headless block engine
│   └── android/                    # Native Android: Kotlin + Jetpack Compose
├── docs/                           # Contract, decisions, plans, status, history, brand
├── site/                           # Static homepage
├── scripts/                        # Site build, Android signing, release checks
└── .github/workflows/              # Desktop, Android and homepage CI
```

## Documentation

- [Website](https://pranesh-selvaraj.github.io/Enclave/) — interactive tour, roadmap and downloads.
- [CONTRIBUTING.md](CONTRIBUTING.md) — development, validation and release rules.
- [SECURITY.md](SECURITY.md) — the security model and vulnerability reporting.
- [docs/CONTRACT.md](docs/CONTRACT.md) — vault schema, block JSON, sync protocol and app boundary.
- [docs/STATUS.md](docs/STATUS.md) — current state and next work.
- [docs/desktop.md](docs/desktop.md) — desktop gate, editing, shortcuts and known gaps.
- [docs/HISTORY.md](docs/HISTORY.md) — project timeline and stack changes.
- [docs/decisions/](docs/decisions/README.md) — architecture decision records.
- [docs/plans/](docs/plans/) — native app plan and desktop feature work.
- [docs/brand/](docs/brand/README.md) — logo, mark, wordmark, fonts and usage.
- [site/](site/README.md) — the public homepage.

## Contributing

Contributions are welcome. Start with an issue, branch from `main`, keep the change focused, and run the validation commands above. The contract fixtures, vault lifecycle and editor engine are test-gated; a change to `core/` must not break either native app.

- [Open issues](https://github.com/Pranesh-Selvaraj/Enclave/issues)
- [Contributing guide](CONTRIBUTING.md)
- [Security policy](SECURITY.md)

## License

MIT. See [LICENSE](LICENSE).
