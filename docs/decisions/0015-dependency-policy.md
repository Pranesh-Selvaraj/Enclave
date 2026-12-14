# 0015. Dependency policy: own the product, audit the edges

- **Status:** Accepted
- **Date:** 2026-11-29
- **Deciders:** Pranesh Selvaraj
- **Supersedes:** —
- **Superseded by:** —

## Context

Enclave ships a vault, a sync protocol and two native apps. Almost none of the code that touches the user's encrypted data is ours alone: storage is SQLCipher through `rusqlite`, the vault key and every sync frame go through RustCrypto primitives, the update check uses `rustls`, and the desktop draws through `eframe`/`egui`/`winit`/`wgpu` while Android draws through Compose. Every one of those is a third-party crate or artifact whose internals no one on this project has read line by line.

The question that produced this record was whether to remove that exposure by writing our own dependencies and packages. Measuring the graph first made the trade-off concrete:

| Target | Crates in the lockfile | Reachable in a normal build | Direct dependencies |
| --- | --- | --- | --- |
| `core/` | 224 | — | ~30 across three crates |
| `apps/desktop` | 544 | 380 | 7 |
| Android (Compose BOM) | — | hundreds of AndroidX artifacts | 12 |

Of the 380 crates a desktop build actually reaches, **278 (73 %) arrive through `eframe` alone** — the GPU, windowing, font and accessibility stack. The core contributes 127. Hand-writing `uuid`, `base64`, `if-addrs` and `chrono` would remove under 3 % of the graph while adding a few thousand lines of unreviewed code that no one else fuzzes, files advisories against or patches.

Writing those dependencies ourselves would also move the risk in the wrong direction. The crates that matter most — `argon2`, `aes-gcm`, `chacha20poly1305`, `ed25519-dalek`, `hkdf`, `hmac`, `sha2`, `rusqlite`/SQLCipher, `rustls` — are the most attacked code in the ecosystem, and their value is precisely that they are reviewed by people who are not us. A homegrown AEAD does not reduce the attack surface; it removes the audit. Meanwhile the xz-utils backdoor (CVE-2024-3094) was inserted by a *legitimate maintainer* of a trusted dependency, which is a threat authorship cannot answer — but pinned sources, a reviewed lockfile and a build-time advisory gate can.

What was actually missing was not ownership but **verification**. Before this record, nothing in CI consulted the RustSec advisory database, checked licences, rejected withdrawn releases, or constrained where a crate came from; `SECURITY.md` carried a hand-written paragraph about one historical advisory. The first `cargo audit` run over the two lockfiles found **three vulnerabilities in `core/Cargo.lock` and two in `apps/desktop/Cargo.lock`** plus six unmaintained crates. That is the gap this decision closes.

## Decision

We own the product and audit the edges. Concretely:

### 1. Ownership boundary

- **Ours, implemented and maintained here:** the vault lifecycle, the crypto *policy* (which primitives, how keys are derived and stored), the storage schema and migrations, the block/document model, the sync protocol and its frames, the editor engine, the UI, the release and update *verification* logic.
- **Accepted third-party, never reimplemented:** cryptographic primitives, SQLite/SQLCipher, TLS and certificate validation, the GUI/GPU/windowing stack, and the Android platform libraries. Reimplementing any of these is out of bounds; an ADR is required to even propose it.
- **Case by case:** small utilities. Replacing one is allowed when it removes a real risk and the replacement is short enough to review in full, not as a hobby.

### 2. Mechanical enforcement

A policy that is not enforced by a machine is a preference, so both workspaces are checked on every push, every pull request, daily on a schedule, and on demand:

- **`deny.toml`** at the repository root applies one policy to both workspaces:
  - *Advisories:* vulnerabilities, withdrawn (yanked) releases and unmaintained crates are errors. An exemption must name the advisory ID and carry a reason plus a linked issue, and it must be deleted in the change that fixes it.
  - *Licences:* a permissive allowlist (MIT, Apache-2.0, BSD-2/3-Clause, ISC, Zlib, 0BSD, BSL-1.0, Unicode-3.0, CC0-1.0, Unlicense, CDLA-Permissive-2.0, Apache-2.0 WITH LLVM-exception). Copyleft and anything else needs a recorded per-crate exception.
  - *Bans:* `*` version requirements are rejected, and the retired Tauri/GTK/webview stack is denied by name so it cannot quietly re-enter the graph after ADR 0014.
  - *Sources:* crates.io only. Git dependencies and additional registries are rejected — they bypass review, provenance and advisory coverage.
- **Lockfiles are committed and builds are `--locked`.** A manifest/lockfile drift is a failure, not a silent re-resolution; the lockfile is the reviewed artifact.
- **GitHub Actions are pinned to commit SHAs**, with the human-readable version in a trailing comment. A mutable tag is a supply-chain hole in the pipeline that audits the supply chain.
- **SBOMs per release.** A CycloneDX 1.5 bill of materials is generated for the core and for the desktop, signed with the same Ed25519 release key as the installers, and attached to the release so a user can see exactly what a build contains.
- **`unsafe` is enumerated.** Crates whose code has no `unsafe` declare `#![forbid(unsafe_code)]`; `core-db` uses `#![deny(unsafe_code)]` so its one audited site — the sqlite-vec ABI registration — carries an explicit `#[allow(unsafe_code)]`. `core-api` forbids it for the Rust-only build and documents that the UniFFI scaffolding, which is generated, necessarily does not.

### 3. Review obligations

- A new direct dependency is a decision, stated in the pull request: what it does, why the existing ones cannot, and what its maintenance and advisory record looks like.
- An advisory exemption is a tracked debt with an issue number and a removal condition, not a silence.
- The dependency question is answered by the graph, not by intuition: `cargo tree -i <crate>` says why something is present before anyone argues about replacing it.

### 4. Current `unsafe` inventory

| Crate | Attribute | Sites |
| --- | --- | --- |
| `core-api` | `#![cfg_attr(not(feature = "uniffi"), forbid(unsafe_code))]` | none of ours; the UniFFI scaffolding is generated |
| `core-db` | `#![deny(unsafe_code)]` | one: `ensure_vec_extension`, `transmute` of the sqlite-vec entry point, `#[allow]` with a comment |
| `core-network` | `#![forbid(unsafe_code)]` | none |
| `enclave-desktop` | `#![forbid(unsafe_code)]` | none |

## Consequences

- **Easier:** a known-vulnerable, withdrawn, wrongly licensed, retired or off-registry dependency fails the build instead of shipping; the review of a dependency upgrade now has an artifact (the lockfile diff) and a verdict; a release carries a signed inventory of its own contents.
- **Harder:** every dependency change now has a second review surface, and `cargo update` cannot be run casually — a yanked or unmaintained crate blocks the lockfile until it is dealt with. That friction is the point.
- **Knowingly accepted:** transitive unmaintained crates whose upstream has not moved (fonts and D-Bus bindings under `egui`/`accesskit`) stay exempt until upstream changes, tracked in one issue. Copyleft licences are refused even when they would be legally usable, because the desktop and core are intended to be publishable.
- **Not adopted:** vendoring every crate. Vendoring buys immunity to upstream withdrawal, not knowledge of what the code does, and it transfers the patch burden to us; the lockfile plus advisories plus pinned sources covers the same threat with less maintenance.
- **Follow-up required:** the Dependabot configuration still points at npm manifests removed by ADR 0014, and it lives in repository settings rather than in the repository. With Actions pinned by SHA it also needs a `github-actions` ecosystem entry to keep those pins current.

## Alternatives considered

| Alternative | Why it lost |
| --- | --- |
| Write every dependency ourselves | Removes under 3 % of the desktop graph in its cheap part, requires reimplementing crypto, SQLite, TLS and a GPU stack in its expensive part, and replaces audited, fuzzed, CVE-tracked code with unreviewed code that has no advisory feed. Strictly worse for security and impossible to sustain. |
| Vendor all crates and patch locally | Answers upstream withdrawal, not "what does this code do". Every security fix becomes our patch to forward-port, and the review burden grows. |
| `cargo-audit` only | Covers vulnerabilities but not licences, withdrawn releases, banned crates or dependency sources — and it has no way to record a reasoned exemption. Superseded by `cargo-deny` with the advisory database as one of four checks. |
| Do nothing and rely on manual review | It had already failed: five live vulnerabilities and six unmaintained crates were on `main` and nothing surfaced them. |
| Replace `eframe` to shrink the graph | The 278-crate GUI subtree is the cost of a native window on three platforms; every alternative toolkit has its own tree. Removing generic utilities is cheaper and this decision does not require it. |

## Prior art / what this replaces

`SECURITY.md` previously carried a "Known Dependency Advisories" section that recorded, by hand, one historical `glib` advisory inherited from the retired Tauri Linux build. That section is now a pointer to the enforced policy: the advisory is gone from the graph, and future ones fail the build rather than waiting for someone to remember to write them down.
