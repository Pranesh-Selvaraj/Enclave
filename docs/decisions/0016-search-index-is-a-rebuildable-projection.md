# 0016. Search index is a rebuildable projection of encrypted blocks

- **Status:** Accepted
- **Date:** 2026-12-14
- **Deciders:** Enclave maintainers
- **Supersedes:** —
- **Superseded by:** —

## Context

The FTS5 index is a derived view of the authoritative `blocks` rows inside the SQLCipher-encrypted vault. Its v1 extractor concatenated text from adjacent ProseMirror block nodes without a word boundary. That made sidebar snippets read like `...EnclaveFast, secure...` and caused FTS tokenization to treat a heading's last word and the next paragraph's first word as one token. Fixing the extractor alone would only update the index when a page was next saved; every unchanged page in an existing vault would keep stale search text.

The compatibility boundary is strict: the stored ProseMirror JSON is v1 and is shared with Android and historical Tauri vaults; the sync protocol is v3. Neither the editor document nor the sync payload should change merely to improve search. A vault upgrade must be atomic, repeatable after failure, and must not rewrite user-authored blocks.

## Decision

Treat FTS as a disposable projection, not source data. The extractor inserts a word boundary before a nested content node when needed, but leaves adjacent inline text runs and their existing spaces unchanged. Hard breaks become a text boundary. The canonical `blocks.content` JSON remains byte-for-byte as stored.

Bump the encrypted database `user_version` to schema v2. On the first open of a v1 or unversioned vault, rebuild the FTS5 rows transactionally from non-deleted document titles and `doc` blocks, then record v2 only after the rebuild commits. The table and column layout, block JSON v1, and sync protocol v3 do not change. If rebuilding fails, SQLite rolls the FTS transaction back and the version remains old, so the next open retries instead of accepting a partial index.

## Consequences

- Existing vaults receive correct token boundaries and snippets on their first v2 open even if their notes are never edited again.
- The migration reads every searchable block once and rebuilds the derived index, so the first unlock after upgrading costs work proportional to the vault's searchable content. Later opens do not repeat it.
- No user-authored block is rewritten, no export/restore or Android document format changes, and no search content is stored outside the encrypted SQLCipher database.
- Older builds that only understand schema v1 refuse a v2 vault through the existing newer-schema guard. As with other forward-only schema bumps, users need to keep native clients upgraded before opening a vault on all devices.
- The extractor and migration have separate tests: one checks block boundaries without inserting spaces between inline text runs; the other simulates a v1 concatenated index and proves v2 restores independent FTS matches.

## Alternatives considered

| Alternative | Why it lost |
| --- | --- |
| Rebuild the FTS index on every unlock | Correct but repeats a full-vault scan on every launch, making an index fix a permanent startup cost. |
| Re-index only the page the next time it is saved | Leaves all untouched pages with stale snippets and merged tokens indefinitely. |
| Add spaces only when rendering search snippets | Fixes presentation but not FTS tokenization; a query for a word joined to its neighbor can still fail. |
| Rewrite stored ProseMirror JSON to add separators | Mutates user content, violates the shared block-schema boundary, and risks changing editor semantics. |
| Add a new FTS metadata table or trigger | More schema machinery than needed; the existing `user_version` migration already provides an ordered, transactional rebuild point. |

## Prior art / what this replaces

Schema v1 treated plain-text extraction as a simple recursive string walk. That preserved inline text but erased block boundaries, because the extractor did not distinguish a nested block container from an inline text run. Schema v2 keeps the stored document untouched and fixes the derived index at its source, then rebuilds all existing index rows once so the correction is immediate rather than dependent on future edits.
