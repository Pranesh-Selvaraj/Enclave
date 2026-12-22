# Decision records

This directory is the project's long-form memory: **what we chose, why, what we tried before, what broke, and why we changed.**

`CHANGELOG.md` records what shipped to users. An Architecture Decision Record (ADR) records *why the product is built this way* and whether that reasoning still holds. `docs/HISTORY.md` is the timeline that ties the two together.

## Rules

- One decision per file, named `NNNN-short-title.md`. Numbers are assigned once and are never reused or renumbered.
- Status is one of `Proposed`, `Accepted`, `Rejected`, `Deprecated`, `Superseded by NNNN`.
- To change a decision, **add a new ADR** that supersedes it. Set the old record's status to `Superseded by NNNN`; never delete or rewrite it.
- Write for a reader who joins in two years: context, the decision, consequences (including the bad ones), the alternatives and why they lost.
- When a decision is revisited, say explicitly what was wrong with the previous choice.
- Security-relevant decisions (crypto, storage, sync transport, update verification) also update `SECURITY.md` where behaviour changes.

## Index

| ADR | Title | Status | Area |
| --- | --- | --- | --- |
| [0001](0001-stack-v1-rust-core-tauri-sveltekit.md) | Stack v1: Rust core + Tauri v2 + SvelteKit | Accepted (to be superseded by 0002) | Stack |
| [0002](0002-dedicated-native-apps.md) | Dedicated native apps with a shared Rust core | Accepted (execution gated by Phase 0 spike) | Architecture |
| [0003](0003-monorepo-core-boundary.md) | Monorepo with the core as the only shared code | Accepted | Repository |
| [0004](0004-desktop-ui-stack.md) | Desktop UI stack: Qt 6 | Superseded by 0013 | Stack |
| [0005](0005-android-ui-stack.md) | Android UI stack: Kotlin + Jetpack Compose | Accepted | Stack |
| [0006](0006-shared-contract-versioning.md) | Shared contract: vault, block schema, sync protocol, FFI | Accepted | Compatibility |
| [0007](0007-vault-restore-semantics.md) | Vault restore semantics | Accepted | Security |
| [0009](0009-public-homepage-github-pages.md) | Public homepage as a static GitHub Pages site | Accepted | Distribution |
| [0010](0010-user-templates.md) | User-created note templates in the vault's settings table | Accepted | Data / Android |
| [0011](0011-unlock-secret-has-no-length-policy.md) | The unlock secret has no length policy | Accepted | Security / Android |
| [0012](0012-multiple-vaults.md) | Multiple vaults with independent unlock secrets | Proposed | Security / Architecture |
| [0013](0013-fully-rust-desktop.md) | Desktop app: fully Rust, with an in-house headless editor engine | Accepted | Stack / Architecture |
| [0014](0014-native-only-repository.md) | Native-only repository: retire the Tauri/Svelte app | Accepted | Repository / Distribution |
| [0015](0015-dependency-policy.md) | Dependency policy: own the product, audit the edges | Accepted | Security / Supply chain |
| [0016](0016-search-index-is-a-rebuildable-projection.md) | Search index is a rebuildable projection of encrypted blocks | Accepted | Storage / Search |
| [0017](0017-self-contained-vault-backups.md) | Self-contained vault backups (database + password-wrapped key file + encrypted attachments) | Accepted | Security / Storage |

## Decision map

```mermaid
graph TD
    A["0001 · Stack v1<br/>Rust + Tauri v2 + SvelteKit"] -->|webview limits on mobile,<br/>security surface, native integration| B["0002 · Dedicated native apps<br/>shared Rust core, no shared UI"]
    B --> C["0003 · Monorepo<br/>core is the only shared code"]
    B --> D["0004 · Desktop UI stack<br/>Qt 6 (superseded)"]
    B --> E["0005 · Android UI stack<br/>Kotlin + Jetpack Compose"]
    B --> K["0013 · Fully Rust desktop<br/>Rust UI + headless editor"]
    C --> F["0006 · Shared contract<br/>vault · blocks · sync · FFI"]
    D -.->|superseded by| K
    K --> F
    K --> L["0014 · Native-only repo<br/>retire Tauri/Svelte"]
    E --> F
    L --> F
    F --> G["0007 · Vault restore<br/>re-auth, same-vault only"]
    G --> H["0010 · User templates<br/>vault settings, 50 max"]
    H --> I["0011 · No unlock-secret policy<br/>any non-empty string"]
    I --> J["0012 · Multiple vaults<br/>proposed: no discovery surface"]
    L --> M["0015 · Dependency policy<br/>cargo-deny gate · SBOM · pinned CI"]
    M --> G
    F --> N["0016 · Search index projection<br/>schema v2 rebuild, block JSON unchanged"]
    N --> O["0017 · Self-contained backups<br/>v3 carries vault.key + attachments"]
```

## Adding a record

1. Pick the next number and copy `template.md`.
2. Fill in context, decision, consequences, alternatives, and prior art.
3. Add a row to the index above and update the map if the decision changes relationships.
4. Add a row to `docs/HISTORY.md`.
5. If it supersedes an ADR, update that ADR's status and the `Superseded by` field.
