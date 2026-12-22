# 0017. Self-contained vault backups

- **Status:** Accepted
- **Date:** 2026-12-22
- **Deciders:** Pranesh Selvaraj
- **Supersedes:** —
- **Amends:** [0007](0007-vault-restore-semantics.md) (backup file format and fresh-install restore)
- **Amended:** 2026-12-22 — `ENCLAVEBK3` adds an encrypted attachment pack (v2 remains readable)

## Context

ADR 0007 shipped DB-only backups: `backup_vault()` writes a SQLCipher `VACUUM INTO` snapshot and `restore_vault(secret, bytes)` validates and swaps it. Restore re-authenticates with the password or the 12-word recovery phrase, and only accepts a backup of the same vault.

That has one practical gap (#185): on a **fresh install** there is no `vault.key` yet, so `restore_vault(password, backup)` cannot derive the database key from the password — only the 12-word phrase works. The password path only works on an install that already holds the matching password-wrapped key file. Users expect their backup file plus password to be enough.

ADR 0007 explicitly deferred "include `vault.key` in the snapshot and swap both" because it changes the format and widens what a backup carries. That trade-off is now accepted, with the boundary kept tight: include the **password-wrapped** key file only (never the plaintext mnemonic or derived key), keep the legacy recovery-phrase path readable, and leave all of ADR 0007's re-authentication, validation, atomic-swap and ends-locked rules intact.

## Decision

- **Versioned self-contained container.** `backup_vault()` writes `enclave-backup-<UTC stamp>.enclave` in the exports folder with the v3 layout:
  `magic "ENCLAVEBK3\n"` + `u32-le key_len` + `vault.key` bytes (password-wrapped mnemonic, AES-256-GCM under Argon2id) + `u64-le db_len` + raw SQLCipher database bytes + `u64-le pack_len` + encrypted attachment pack.
  No new plaintext secret is introduced; the key file is byte-for-byte what `vault.key` already stores.
- **Attachments travel encrypted (v3 amendment).** The attachment pack plaintext holds a `u32-le` file count and, per file, lengths plus the document id, file name and bytes; the whole pack is encrypted with XChaCha20-Poly1305 under a random 24-byte nonce using a key derived via HKDF-SHA256 from the vault's sync key (`salt "enclave-backup-attachments-v1"`, `info "backup-attachments-key-v1"`). Document ids and file names are therefore not readable in the backup file either. The pack is bounded to the vault's 512 MiB attachment cap, at most 10,000 files and safe storage ids/names; restore decrypts and validates it before touching the live vault, stages the files, and replaces `attachments/` atomically after the database swap (a v3 backup with no attachments clears stale files). Backups written by the previous `ENCLAVEBK2` format and legacy DB-only files restore as before and leave existing attachments untouched.
- **Restore detects the format.** Files starting with `ENCLAVEBK3\n` or `ENCLAVEBK2\n` are parsed as containers (length bounds checked, non-empty database required; v3 also requires the encrypted pack); any other non-empty file is treated as a legacy DB-only backup. Existing DB-only backups keep working.
- **Password or phrase re-authenticate.** For a container, a recovery phrase derives the database key directly; a password decrypts the bundled `vault.key` with Argon2id + AES-256-GCM, validates the mnemonic and derives the same key. For a legacy DB-only backup the ADR 0007 key derivation is unchanged (password uses the local `vault.key`; recovery phrase always works).
- **Validation before any swap.** The database bytes are staged, opened with the derived key and checked against `SCHEMA_VERSION` (newer backups refused) before the live vault is locked and `enclave.db` is renamed into place and stale `-wal`/`-shm` removed.
- **The key file is replaced only after a successful swap**, and only for a container that carries one. This is what lets a fresh install log in with the backup's password immediately. Legacy DB-only restores leave any existing `vault.key` untouched.
- **Bounds.** The 512 MiB shell cap stays; the container's key section is bounded at 1 MiB, the attachment pack is bounded, and malformed/truncated/tampered containers fail closed before touching the live vault.

## Consequences

- A fresh install can restore a new-format backup with its password and log in immediately; the backup is still encrypted and the key file is still password-wrapped.
- Legacy DB-only backups still restore with the recovery phrase; password restore of a legacy backup still needs an install that already has the matching key file.
- Restoring a container from another vault now works by design (the file carries the key pair), which effectively adopts that vault into the install; ADR 0007's "same-vault only" rule now applies to the legacy DB-only path. This is the deliberate cost of portable backups.
- The container format is versioned by its magic; future format changes must use a new magic and keep reading `ENCLAVEBK3`, `ENCLAVEBK2` and legacy raw DB files. Attachments are only as portable as a v3 backup: syncing attachment bytes between devices remains sync v4 work (`#239`, `#258`).

## Alternatives considered

| Alternative | Why it lost |
| --- | --- |
| Keep DB-only backups and require the recovery phrase on fresh installs | Simple, but the 12-word phrase is the root secret and users reasonably expect password + file to suffice (#185). |
| ZIP container | Adds a compression/archive dependency and zip parsing to the restore path with no real benefit for an already-compressed encrypted database. |
| Re-wrap the key during restore (store a fresh `vault.key`) | Needs a password intended for future logins, which a recovery-phrase restore does not have; carrying the existing wrapped key is simpler and keeps one password. |
| Include `vault.key` inside SQLCipher / new schema | Mixes key material into the encrypted file it protects and changes the vault schema unnecessarily. |
