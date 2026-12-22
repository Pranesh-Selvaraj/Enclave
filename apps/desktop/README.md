# Enclave desktop — fully Rust

This is the native desktop app. It is a Rust binary that depends on the shared
`core-api` **as a Rust crate** — there is no C ABI, no C++ and no webview. Android
stays Kotlin + Jetpack Compose; the Rust core is the only shared implementation
of vault, crypto, storage, search and sync.

**Status:** native desktop development preview. The app opens with the official
Enclave lockup, a centred welcome/login/register gate, the Inter typeface and
the vault gate, then provides a warm-charcoal sidebar, Home dashboard, rich
block editor, whiteboard, databases, graph view, split view, Markdown
round-trip, appearance settings, LAN sync window, encrypted backup/restore and
opt-in update check. The hit-test acceptance gates (real IME,
screen-reader/keyboard-only pass, real-UI 2,000-block latency) and the tag
release cut remain open. The retired Tauri app is the feature baseline;
[`docs/plans/desktop-feature-parity.md`](../../docs/plans/desktop-feature-parity.md)
tracks the transfer. It is not the shipping desktop anymore (ADR 0014).

Tracking issue: [#233](https://github.com/Pranesh-Selvaraj/Enclave/issues/233).
Architecture: [ADR 0013](../../docs/decisions/0013-fully-rust-desktop.md).
User guide: [`docs/desktop.md`](../../docs/desktop.md).

## Run

```bash
# The core needs its usual SQLCipher/OpenSSL build prerequisites.
cargo run --manifest-path apps/desktop/Cargo.toml
```

The app uses the same app-data directory as the retired Tauri build
(`com.enclave.app`), so it can open an existing vault during the transition.
Do not run both apps against the same vault at the same time. Override the
directory for development or tests:

```bash
ENCLAVE_APP_DIR=/tmp/enclave-desktop-dev cargo run --manifest-path apps/desktop/Cargo.toml
```

On WSL2/WSLg, the default wgpu adapter may fail to initialise. Force the
OpenGL/software path (or Vulkan if your driver supports it):

```bash
WGPU_BACKEND=gl LIBGL_ALWAYS_SOFTWARE=1 cargo run --manifest-path apps/desktop/Cargo.toml
# or
WGPU_BACKEND=vulkan cargo run --manifest-path apps/desktop/Cargo.toml
```

Under a bare X server, run it inside `xvfb-run` and unset `WAYLAND_DISPLAY`; the
app has no display-independent GUI test yet, so the window smoke is manual.

## Release packaging

Tag builds are produced by `.github/workflows/desktop-release.yml`:

- Linux: `scripts/package-desktop-linux.sh` builds the AppImage used by the
  updater (`Enclave-<version>-linux-x86_64.AppImage`) and a `.deb`.
- Windows: `apps/desktop/installer/enclave.nsi` builds the per-user NSIS
  installer (`Enclave-<version>-windows-x86_64-setup.exe`).
- macOS: `scripts/package-desktop-macos.sh` builds `Enclave.app` and a `.dmg`,
  optionally signed and notarised when the Apple secrets are configured.
- Every asset is signed with the updater Ed25519 key by
  `scripts/sign-release.mjs` (also writing `SHA256SUMS`), then attached to the
  GitHub release with the changelog notes.

Tag releases stay paused until the signing secrets are present, the desktop and
Android versions match the tag and `CHANGELOG.md` has an entry (enforced by
`scripts/release-check.sh vX.Y.Z`).

## Test

```bash
cargo test --manifest-path apps/desktop/Cargo.toml
cargo clippy --manifest-path apps/desktop/Cargo.toml --all-targets -- -D warnings
```

There are 100 tests (99 unit + 1 smoke): the direct core path (create vault →
create document → list), the worker lifecycle
(create/unlock/list/lock/save/load/rename), appearance/sync/template
persistence, encrypted backup/restore, LAN network start/stop, the headless
editor engine (including find/replace), a 2,000-block engine/frame latency
budget and a headless render of the canonical fixture. The engine tests cover
the canonical ProseMirror fixture
(`core/core-db/tests/fixtures/block-schema-v1.json`), text insertion/deletion,
paragraph merges, block splitting (including new list/task items), list wrapping/type-switching, empty-list-item Backspace, list nesting/outdenting, headings, marks, task toggles, table-cell edits/navigation, table insertion, row/column changes, AccessKit labels, undo/redo, unknown nodes/attributes and JSON round-trips.

## What is here

- `src/main.rs` — eframe entry point (initial shell candidate; replaceable).
- `src/brand.rs` — shared palette, Inter/JetBrains Mono loading, vector lockup
  and the branded field/button primitives.
- `src/app.rs` — the native shell: gate, sidebar, Home dashboard, editor,
  whiteboard, databases, graph, split view, command palette, settings and
  appearance.
- `src/database.rs` — database block views, cell editing and linked mirrors.
- `src/markdown.rs` — Markdown import/export and round-trip conversion.
- `src/brand.rs` — shared palettes (including Monochrome), Inter/JetBrains Mono
  loading, vector lockups and the branded field/button primitives.
- `src/core_worker.rs` — one `EnclaveCore` on a worker thread; typed events to
  the UI (load/save notes included). Vault work stays off the UI thread.
- `src/editor/model.rs` — ProseMirror contract, validation, JSON, paths.
- `src/editor/selection.rs` — single-block caret/range selection.
- `src/editor/engine.rs` — headless editing commands, history and tests.

## Next

1. Real IME and screen-reader passes; CJK/combining input and a keyboard-only
   acceptance run.
2. Table polish (merged cells, column widths) and the 2,000-block latency pass.
3. Sync screen, backup/restore, attachments, native menus/dialogs and clipboard.
4. Signed installers and verified auto-update.
5. AI service and sync v4 (core work first, benefiting Android too).

## Brand assets

- `assets/brand/lockup-dark.svg` — the combined-path lockup used by the gate;
  [`docs/brand/lockup-dark.svg`](../../docs/brand/lockup-dark.svg) remains the
  geometry source of truth.
- `assets/fonts/` — Inter and JetBrains Mono, with their OFL licences. These
  match the fonts bundled by Android.

The editor engine is designed to become a separate MIT/Apache-2.0 project once
the desktop slice proves it; Enclave remains the first consumer.
