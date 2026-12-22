//! Enclave core API — the shell-agnostic surface over `core-db` and
//! `core-network`.
//!
//! Everything the app can do to the vault lives here: vault lifecycle,
//! document/folder/block CRUD, search, backlinks, settings, files and the P2P
//! sync protocol. Shells (the Rust desktop and the native Android app
//! next) are thin adapters: they own windows, events and lifetime, never data
//! logic. That keeps desktop and mobile on one implementation and one wire
//! protocol — full interoperability by construction.
//!
//! Errors map 1:1 to the strings the existing UI already surfaces, so wiring a
//! new shell in does not change user-visible behavior.

// The crate's own code contains no `unsafe`. The UniFFI scaffolding the Android
// build compiles in (`uniffi::setup_scaffolding!`) necessarily does, so the
// guarantee is stated for the Rust-only build rather than promised away.
// Dependency policy: docs/decisions/0015-dependency-policy.md.
#![cfg_attr(not(feature = "uniffi"), forbid(unsafe_code))]

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use rusqlite::Connection;

pub mod crypto;
pub mod frames;
pub mod pairing;
pub mod preview;
pub mod updater;

// Re-exported so shells never need to depend on core-db directly.
pub use core_db::{
    now_rfc3339, Backlink, Block, DocIndexEntry, Document, Embedding, Folder, PageInfo,
    SearchResult, SyncStats, TagInfo,
};
pub use core_network::{NetworkState, NetworkStatus, Peer, PeerMessage};

use frames::SyncFrame;

// UniFFI surface for native shells (Android Kotlin). See `ffi.rs`.
#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!();

#[cfg(feature = "uniffi")]
pub mod ffi;

const DB_FILENAME: &str = "enclave.db";
const KEY_FILENAME: &str = "vault.key";

/// Self-contained backup containers: v2 (issue #185) carries magic, u32-le
/// key-file length, the password-wrapped `vault.key` bytes, then the raw
/// SQLCipher database. v3 (ADR 0017 amendment) adds an encrypted attachment
/// pack so file attachments travel with the backup without exposing their
/// names or bytes. Legacy DB-only backups (no magic) and v2 containers remain
/// readable with the password or recovery phrase.
const BACKUP_MAGIC: &[u8] = b"ENCLAVEBK2\n";
const BACKUP_MAGIC_V3: &[u8] = b"ENCLAVEBK3\n";
const BACKUP_PREFIX_LEN: usize = BACKUP_MAGIC.len() + 4;
const MAX_BACKUP_KEY_BYTES: usize = 1024 * 1024;
const MAX_BACKUP_ATTACHMENT_FILES: usize = 10_000;
const BACKUP_ATTACHMENT_NONCE_LEN: usize = 24;
const BACKUP_ATTACHMENT_TAG_LEN: usize = 16;
const BACKUP_ATTACHMENTS_SALT: &[u8] = b"enclave-backup-attachments-v1";
const BACKUP_ATTACHMENTS_INFO: &[u8] = b"backup-attachments-key-v1";
/// Total bytes allowed across all local attachment files for one vault.
const MAX_ATTACHMENTS_TOTAL_BYTES: u64 = 512 * 1024 * 1024;

/// Process-wide core. One process = one vault, one network stack, one sync
/// loop. Native shells live in the same process,
/// so they must share this instead of opening two connections.
static GLOBAL_CORE: OnceLock<Arc<EnclaveCore>> = OnceLock::new();

// ── Errors ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum CoreError {
    /// No unlocked database in this process.
    VaultLocked,
    /// `init_vault` on an existing database.
    VaultAlreadyExists,
    /// Storage-layer failure (rusqlite / core-db message).
    Database(String),
    /// Filesystem failure.
    Io(String),
    /// P2P network failure.
    Network(String),
    /// Caller passed something invalid (or the state forbids the call).
    InvalidInput(String),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // These strings are the existing user-facing contract.
            CoreError::VaultLocked => write!(f, "Vault is locked"),
            CoreError::VaultAlreadyExists => write!(f, "Vault already exists"),
            CoreError::Database(msg)
            | CoreError::Io(msg)
            | CoreError::Network(msg)
            | CoreError::InvalidInput(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for CoreError {}

pub type CoreResult<T> = Result<T, CoreError>;

fn db_err(e: impl fmt::Display) -> CoreError {
    CoreError::Database(e.to_string())
}

fn io_err(e: impl fmt::Display) -> CoreError {
    CoreError::Io(e.to_string())
}

fn poisoned() -> CoreError {
    CoreError::Database("state lock poisoned".to_string())
}

// ── Sync events ─────────────────────────────────────────────────────────────

/// Shell-visible sync notifications. The shells forward these to the UI
/// UI as `sync-done` / `peer-connect-failed`; the Android shell will surface
/// them in the sync screen and notification.
#[derive(Debug, Clone, serde::Serialize)]
pub enum SyncEvent {
    Done {
        peer: String,
        docs_changed: u64,
        blocks_changed: u64,
    },
    PeerFailed {
        host: String,
        error: String,
    },
}

// ── Home-screen widget projection ───────────────────────────────────────────
// The Android widgets render from this projection instead of walking
// ProseMirror JSON in Kotlin (issue #122): one Rust implementation, unit
// tested here, so a document-schema change cannot silently break a widget.

/// One checklist row a widget shows.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChecklistRow {
    pub text: String,
    pub checked: bool,
}

/// A note shared to widgets, projected to exactly what they render.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WidgetNote {
    pub id: String,
    pub title: String,
    pub labels: Vec<String>,
    pub updated_at: String,
    pub is_favorite: bool,
    /// Body text as the pinned widget renders it (paragraphs joined with
    /// blank lines, hard breaks as newlines).
    pub text: String,
    pub checklist: Vec<ChecklistRow>,
}

fn json_opt(raw: &Option<String>) -> Option<serde_json::Value> {
    raw.as_deref().and_then(|s| serde_json::from_str(s).ok())
}

/// Recursively append `text` leaves; hard breaks become newlines and task
/// items are separated by a space (mirrors the editor's own text walk).
fn collect_text(node: &serde_json::Value, out: &mut String) {
    match node.get("type").and_then(|t| t.as_str()) {
        Some("text") => out.push_str(node.get("text").and_then(|t| t.as_str()).unwrap_or("")),
        Some("hardBreak") => out.push('\n'),
        Some("taskItem") => out.push(' '),
        _ => {}
    }
    if let Some(children) = node.get("content").and_then(|c| c.as_array()) {
        for child in children {
            if let Some(s) = child.as_str() {
                out.push_str(s);
            } else {
                collect_text(child, out);
            }
        }
    }
}

/// Body text: top-level nodes except task lists, blank-line separated.
fn doc_body_text(doc: &serde_json::Value) -> String {
    let Some(nodes) = doc.get("content").and_then(|c| c.as_array()) else {
        return String::new();
    };
    let mut paragraphs = Vec::new();
    for node in nodes {
        if node.get("type").and_then(|t| t.as_str()) == Some("taskList") {
            continue;
        }
        let mut text = String::new();
        collect_text(node, &mut text);
        let text = text.trim();
        if !text.is_empty() {
            paragraphs.push(text.to_string());
        }
    }
    paragraphs.join("\n\n")
}

/// Checklist rows from the first top-level task list, if any.
fn doc_checklist(doc: &serde_json::Value) -> Vec<ChecklistRow> {
    let items = doc
        .get("content")
        .and_then(|c| c.as_array())
        .and_then(|nodes| {
            nodes
                .iter()
                .find(|n| n.get("type").and_then(|t| t.as_str()) == Some("taskList"))
        })
        .and_then(|list| list.get("content").and_then(|c| c.as_array()));
    let Some(items) = items else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            if item.get("type").and_then(|t| t.as_str()) != Some("taskItem") {
                return None;
            }
            let mut text = String::new();
            collect_text(item, &mut text);
            Some(ChecklistRow {
                text: text.trim().to_string(),
                checked: item
                    .get("attrs")
                    .and_then(|a| a.get("checked"))
                    .and_then(|c| c.as_bool())
                    .unwrap_or(false),
            })
        })
        .collect()
}

/// Labels from a tags block JSON (`{"tags":[...]}`).
fn tags_of(tags: Option<&serde_json::Value>) -> Vec<String> {
    tags.and_then(|t| t.get("tags"))
        .and_then(|t| t.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Project raw widget sources: only documents whose `widget` block is
/// enabled, with malformed/missing content degrading to empty fields.
/// Pure so the projection is unit-tested without a vault.
pub fn project_widget_notes(sources: Vec<core_db::WidgetSource>) -> Vec<WidgetNote> {
    sources
        .into_iter()
        .filter_map(|source| {
            let widget = json_opt(&source.widget_json)?;
            if !widget
                .get("enabled")
                .and_then(|e| e.as_bool())
                .unwrap_or(false)
            {
                return None;
            }
            let doc = json_opt(&source.doc_json).unwrap_or_else(|| serde_json::json!({}));
            Some(WidgetNote {
                id: source.document.id,
                title: source.document.title,
                labels: tags_of(json_opt(&source.tags_json).as_ref()),
                updated_at: source.document.updated_at,
                is_favorite: source.document.is_favorite,
                text: doc_body_text(&doc),
                checklist: doc_checklist(&doc),
            })
        })
        .collect()
}

/// Flip `attrs.checked` on the task item at `index` (first task list).
/// Returns false when the document has no such item.
fn toggle_task_at(content: &mut serde_json::Value, index: usize) -> bool {
    let Some(item) = content
        .get_mut("content")
        .and_then(|c| c.as_array_mut())
        .and_then(|nodes| {
            nodes
                .iter_mut()
                .find(|n| n.get("type").and_then(|t| t.as_str()) == Some("taskList"))
        })
        .and_then(|list| list.get_mut("content"))
        .and_then(|c| c.as_array_mut())
        .and_then(|items| items.get_mut(index))
    else {
        return false;
    };
    if item.get("type").and_then(|t| t.as_str()) != Some("taskItem") {
        return false;
    }
    let Some(obj) = item.as_object_mut() else {
        return false;
    };
    let attrs = obj.entry("attrs").or_insert_with(|| serde_json::json!({}));
    let Some(attrs) = attrs.as_object_mut() else {
        return false;
    };
    let checked = attrs
        .get("checked")
        .and_then(|c| c.as_bool())
        .unwrap_or(false);
    attrs.insert("checked".to_string(), serde_json::Value::Bool(!checked));
    true
}

// ── Core context ────────────────────────────────────────────────────────────

/// Owns the vault connection, the vault-derived sync key and the P2P network.
/// One instance per process; the shell decides where `app_dir` points.
pub struct EnclaveCore {
    app_dir: PathBuf,
    /// None when locked; Some when unlocked.
    db: Mutex<Option<Connection>>,
    /// Vault-derived sync PSK, present only while unlocked.
    sync_key: Mutex<Option<[u8; 32]>>,
    network: Arc<NetworkState>,
    /// Fan-out for sync events: shells subscribe and surface them (toasts,
    /// notifications) while the loop itself lives here.
    sync_events: tokio::sync::broadcast::Sender<SyncEvent>,
    /// Cancels the active one-time pairing listener, if any.
    pairing_cancel: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    /// The asset selected by the last update check; a download never takes a
    /// URL from a caller.
    updater_pending: std::sync::Mutex<Option<updater::UpdateAsset>>,
    /// Monotonic counter bumped by data-changing operations, including sync
    /// merges. Shells poll it to refresh derived state (home-screen widgets)
    /// without an event bridge or a JNI hook (ADR 0006).
    mutation_revision: std::sync::atomic::AtomicU64,
}

impl EnclaveCore {
    pub fn new(app_dir: impl Into<PathBuf>) -> Self {
        let (sync_events, _) = tokio::sync::broadcast::channel(128);
        Self {
            app_dir: app_dir.into(),
            db: Mutex::new(None),
            sync_key: Mutex::new(None),
            network: Arc::new(NetworkState::new()),
            sync_events,
            pairing_cancel: Mutex::new(None),
            updater_pending: std::sync::Mutex::new(None),
            mutation_revision: std::sync::atomic::AtomicU64::new(0),
        }
    }

    /// Look up the latest GitHub release for `current_version` and remember
    /// its asset for a verified download. Returns what the shell should show.
    pub async fn check_update(&self, current_version: &str) -> CoreResult<updater::UpdateInfo> {
        let current = current_version.to_string();
        let (info, asset) =
            tokio::task::spawn_blocking(move || updater::check_for_update(&current))
                .await
                .map_err(|e| CoreError::Network(e.to_string()))??;
        *self.updater_pending.lock().map_err(|_| poisoned())? = asset;
        Ok(info)
    }

    /// Like [`check_update`](Self::check_update) but lets the shell choose the
    /// `stable` channel (GitHub's latest release) or `beta` (also considering
    /// pre-releases, ranked with proper semantic-version pre-release ordering).
    pub async fn check_update_channel(
        &self,
        current_version: &str,
        channel: &str,
    ) -> CoreResult<updater::UpdateInfo> {
        let channel = updater::UpdateChannel::parse(channel).map_err(CoreError::InvalidInput)?;
        let current = current_version.to_string();
        let (info, asset) = tokio::task::spawn_blocking(move || {
            updater::check_for_update_channel(&current, channel)
        })
        .await
        .map_err(|e| CoreError::Network(e.to_string()))??;
        *self.updater_pending.lock().map_err(|_| poisoned())? = asset;
        Ok(info)
    }

    /// Download the asset from the last check into `dest_dir`, verifying its
    /// SHA-256 digest, size and Ed25519 signature; returns the local path.
    pub async fn download_update(&self, dest_dir: &str) -> CoreResult<String> {
        let asset = self
            .updater_pending
            .lock()
            .map_err(|_| poisoned())?
            .clone()
            .ok_or_else(|| CoreError::InvalidInput("Run an update check first".into()))?;
        let dir = PathBuf::from(dest_dir);
        tokio::task::spawn_blocking(move || updater::download_update(&asset, &dir))
            .await
            .map_err(|e| CoreError::Network(e.to_string()))?
    }

    /// Monotonic count of data-changing operations. A shell polls it and
    /// refreshes derived state when it moves — the sync loop's merges happen
    /// inside the core, so the shell cannot observe them any other way.
    pub fn revision(&self) -> u64 {
        self.mutation_revision
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Record a data change. Called from the mutation paths (and from sync
    /// merges) so `revision` moves exactly when stored data did.
    pub fn bump_revision(&self) {
        self.mutation_revision
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// Subscribe to sync events (sync-done / peer-connect-failed).
    pub fn subscribe_sync_events(&self) -> tokio::sync::broadcast::Receiver<SyncEvent> {
        self.sync_events.subscribe()
    }

    // ── Account pairing (one-time code, desktop → phone) ─────────────────────

    /// Open a one-time pairing listener that hands `seed` to a phone which
    /// proves the code. The seed comes from the shell (the frontend already
    /// holds it from unlock) so the core never has to keep it at rest.
    pub async fn pairing_start(&self, seed: String) -> CoreResult<pairing::PairingStart> {
        if !self.is_unlocked() {
            return Err(CoreError::VaultLocked);
        }
        self.pairing_cancel();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let start = pairing::serve(seed, rx).await?;
        if let Ok(mut slot) = self.pairing_cancel.lock() {
            *slot = Some(tx);
        }
        Ok(start)
    }

    /// Close the active pairing listener (user dismissed it, or it was used).
    pub fn pairing_cancel(&self) {
        if let Ok(mut slot) = self.pairing_cancel.lock() {
            if let Some(tx) = slot.take() {
                let _ = tx.send(());
            }
        }
    }

    /// Phone side: prove the code and decrypt the seed phrase.
    pub async fn pairing_redeem(&self, code: String, address: String) -> CoreResult<String> {
        pairing::redeem(&code, &address).await
    }

    /// The process-wide core, created on first use. The first caller's
    /// `app_dir` wins — shells must resolve the same directory.
    pub fn global(app_dir: impl Into<PathBuf>) -> Arc<Self> {
        GLOBAL_CORE
            .get_or_init(|| Arc::new(Self::new(app_dir)))
            .clone()
    }

    /// The process-wide core if anything created it yet.
    pub fn global_if_init() -> Option<Arc<Self>> {
        GLOBAL_CORE.get().cloned()
    }

    /// True while the vault connection is open (password/seed entered).
    pub fn is_unlocked(&self) -> bool {
        self.db.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn app_dir(&self) -> &Path {
        &self.app_dir
    }

    pub fn network(&self) -> Arc<NetworkState> {
        self.network.clone()
    }

    /// Run `f` against the unlocked connection, or fail with `VaultLocked`.
    fn with_db<T>(&self, f: impl FnOnce(&Connection) -> CoreResult<T>) -> CoreResult<T> {
        let guard = self.db.lock().map_err(|_| poisoned())?;
        match guard.as_ref() {
            Some(conn) => f(conn),
            None => Err(CoreError::VaultLocked),
        }
    }

    // ── Vault lifecycle ─────────────────────────────────────────────────────

    pub fn is_vault_initialized(&self) -> bool {
        core_db::vault_exists(&self.app_dir.join(DB_FILENAME))
    }

    pub fn init_vault(&self, key: &[u8]) -> CoreResult<()> {
        let path = self.app_dir.join(DB_FILENAME);
        if core_db::vault_exists(&path) {
            return Err(CoreError::VaultAlreadyExists);
        }
        let conn = core_db::init_vault(&path, key).map_err(CoreError::Database)?;
        *self.db.lock().map_err(|_| poisoned())? = Some(conn);
        *self.sync_key.lock().map_err(|_| poisoned())? =
            Some(core_network::crypto::derive_sync_key(key));
        Ok(())
    }

    pub fn unlock_vault(&self, key: &[u8]) -> CoreResult<()> {
        let path = self.app_dir.join(DB_FILENAME);
        let conn = core_db::open_vault(&path, key).map_err(CoreError::Database)?;
        *self.db.lock().map_err(|_| poisoned())? = Some(conn);
        *self.sync_key.lock().map_err(|_| poisoned())? =
            Some(core_network::crypto::derive_sync_key(key));
        Ok(())
    }

    /// Lock = stop sync (it holds the PSK), drop the key, drop the connection.
    pub async fn lock_vault(&self) -> CoreResult<()> {
        let _ = self.network.stop().await;
        *self.sync_key.lock().map_err(|_| poisoned())? = None;
        *self.db.lock().map_err(|_| poisoned())? = None;
        Ok(())
    }

    /// Delete vault + key file. Only safe when no user data exists (used when
    /// vault creation fails partway and would otherwise lock the user out).
    pub fn reset_vault(&self) -> CoreResult<()> {
        *self.db.lock().map_err(|_| poisoned())? = None;
        for f in [DB_FILENAME, KEY_FILENAME] {
            let _ = std::fs::remove_file(self.app_dir.join(f));
        }
        Ok(())
    }

    // ── Password / mnemonic flows (native shell parity with VaultGuard) ──────

    /// Create a vault protected by `password`; returns the recovery mnemonic
    /// (shown once). Mirrors the web flow: init the encrypted DB, then store
    /// the password-encrypted phrase in vault.key. A partial failure resets
    /// the half-created vault so the user cannot be locked out.
    pub fn create_vault(&self, password: &str) -> CoreResult<String> {
        let mnemonic = crypto::generate_mnemonic()?;
        let key = crypto::derive_master_key(&mnemonic)?;
        if let Err(e) = self.init_vault(&key) {
            let _ = self.reset_vault();
            return Err(e);
        }
        let blob = crypto::encrypt_with_password(&mnemonic, password)?;
        if let Err(e) = self.store_vault_key(&blob) {
            let _ = self.reset_vault();
            return Err(e);
        }
        Ok(mnemonic)
    }

    /// Unlock using the password stored in vault.key.
    pub fn unlock_with_password(&self, password: &str) -> CoreResult<()> {
        let blob = self.load_vault_key()?;
        let mnemonic = crypto::decrypt_with_password(&blob, password)?;
        if !crypto::validate_mnemonic(&mnemonic) {
            return Err(CoreError::InvalidInput(
                "Invalid vault key — recovery phrase may be needed".into(),
            ));
        }
        self.unlock_with_mnemonic(&mnemonic)
    }

    /// Unlock with the 12-word recovery phrase.
    pub fn unlock_with_mnemonic(&self, mnemonic: &str) -> CoreResult<()> {
        let normalized = mnemonic.trim().to_lowercase();
        if !crypto::validate_mnemonic(&normalized) {
            return Err(CoreError::InvalidInput(
                "Invalid seed phrase. Check each word and try again.".into(),
            ));
        }
        let key = crypto::derive_master_key(&normalized)?;
        self.unlock_vault(&key)
    }

    /// Store (or replace) the password that protects the recovery phrase.
    pub fn set_vault_password(&self, mnemonic: &str, password: &str) -> CoreResult<()> {
        let blob = crypto::encrypt_with_password(mnemonic, password)?;
        self.store_vault_key(&blob)
    }

    // ── Documents ───────────────────────────────────────────────────────────

    /// Every live note with its `icon`/`doc` decorations, in two queries.
    pub fn home_notes(&self) -> CoreResult<Vec<core_db::HomeNoteRow>> {
        self.with_db(|db| core_db::home_notes(db).map_err(db_err))
    }

    pub fn list_documents(&self) -> CoreResult<Vec<Document>> {
        self.with_db(|db| core_db::query_documents(db).map_err(db_err))
    }

    pub fn get_document(&self, id: &str) -> CoreResult<Document> {
        self.with_db(|db| core_db::query_document(db, id).map_err(db_err))
    }

    pub fn create_document(&self, title: &str) -> CoreResult<Document> {
        self.with_db(|db| {
            let now = core_db::now_rfc3339();
            let doc = Document {
                id: uuid::Uuid::new_v4().to_string(),
                title: title.to_string(),
                created_at: now.clone(),
                updated_at: now.clone(),
                is_favorite: false,
                is_archived: false,
                rev: 0,
                deleted_at: None,
                folder_id: None,
            };
            core_db::insert_document(db, &doc).map_err(db_err)?;

            let block = Block {
                id: uuid::Uuid::new_v4().to_string(),
                document_id: doc.id.clone(),
                block_type: "paragraph".into(),
                content: serde_json::json!({}),
                sort_order: 1.0,
                created_at: now.clone(),
                updated_at: now,
            };
            core_db::insert_block(db, &block).map_err(db_err)?;
            self.bump_revision();
            Ok(doc)
        })
    }

    pub fn delete_document(&self, id: &str) -> CoreResult<()> {
        self.with_db(|db| {
            let now = core_db::now_rfc3339();
            core_db::delete_document(db, id, &now).map_err(db_err)?;
            self.bump_revision();
            Ok(())
        })?;
        // Permanent delete removes the document's attachment folder too;
        // archiving (trash) keeps it so restore still finds the files.
        if is_safe_storage_id(id) {
            let _ = std::fs::remove_dir_all(self.app_dir.join("attachments").join(id));
        }
        Ok(())
    }

    pub fn archive_document(&self, id: &str) -> CoreResult<Document> {
        self.with_db(|db| {
            let now = core_db::now_rfc3339();
            core_db::archive_document(db, id, &now).map_err(db_err)?;
            self.bump_revision();
            core_db::query_document(db, id).map_err(db_err)
        })
    }

    pub fn restore_document(&self, id: &str) -> CoreResult<Document> {
        self.with_db(|db| {
            let now = core_db::now_rfc3339();
            core_db::restore_document(db, id, &now).map_err(db_err)?;
            self.bump_revision();
            core_db::query_document(db, id).map_err(db_err)
        })
    }

    pub fn list_archived_documents(&self) -> CoreResult<Vec<Document>> {
        self.with_db(|db| core_db::query_archived_documents(db).map_err(db_err))
    }

    pub fn update_document_title(&self, id: &str, title: &str) -> CoreResult<Document> {
        self.with_db(|db| {
            let now = core_db::now_rfc3339();
            core_db::update_document_title(db, id, title, &now).map_err(db_err)?;
            self.bump_revision();
            core_db::query_document(db, id).map_err(db_err)
        })
    }

    pub fn find_or_create_document(&self, title: &str) -> CoreResult<Document> {
        self.with_db(|db| {
            let now = core_db::now_rfc3339();
            core_db::find_or_create_document(db, title, &now).map_err(db_err)
        })
    }

    pub fn toggle_favorite(&self, id: &str) -> CoreResult<Document> {
        self.with_db(|db| {
            let now = core_db::now_rfc3339();
            core_db::toggle_document_favorite(db, id, &now).map_err(db_err)?;
            core_db::query_document(db, id).map_err(db_err)
        })
    }

    pub fn duplicate_document(&self, id: &str) -> CoreResult<Document> {
        self.with_db(|db| {
            let now = core_db::now_rfc3339();
            core_db::duplicate_document(db, id, &now).map_err(db_err)
        })
    }

    /// Move a page into a folder (`folder_id` None = root).
    pub fn move_document(&self, id: &str, folder_id: Option<&str>) -> CoreResult<Document> {
        self.with_db(|db| {
            let now = core_db::now_rfc3339();
            core_db::move_document(db, id, folder_id, &now).map_err(db_err)?;
            core_db::query_document(db, id).map_err(db_err)
        })
    }

    // ── Folders ─────────────────────────────────────────────────────────────

    pub fn list_folders(&self) -> CoreResult<Vec<Folder>> {
        self.with_db(|db| core_db::query_folders(db).map_err(db_err))
    }

    pub fn create_folder(&self, name: &str) -> CoreResult<Folder> {
        self.create_folder_in(name, None)
    }

    /// Create a folder, optionally nested under an existing parent folder.
    pub fn create_folder_in(&self, name: &str, parent_id: Option<&str>) -> CoreResult<Folder> {
        self.with_db(|db| {
            if let Some(parent_id) = parent_id {
                let exists = core_db::query_folders(db)
                    .map_err(db_err)?
                    .iter()
                    .any(|folder| folder.id == parent_id);
                if !exists {
                    return Err(CoreError::InvalidInput("Parent folder not found".into()));
                }
            }
            let folder = Folder {
                id: uuid::Uuid::new_v4().to_string(),
                name: name.to_string(),
                created_at: core_db::now_rfc3339(),
                parent_id: parent_id.map(str::to_owned),
            };
            core_db::insert_folder(db, &folder).map_err(db_err)?;
            Ok(folder)
        })
    }

    /// Move a folder under another folder (`parent_id` None = top level).
    /// Refuses missing folders, self-parenting and cycles.
    pub fn move_folder(&self, id: &str, parent_id: Option<&str>) -> CoreResult<()> {
        self.with_db(|db| {
            let folders = core_db::query_folders(db).map_err(db_err)?;
            if !folders.iter().any(|folder| folder.id == id) {
                return Err(CoreError::InvalidInput("Folder not found".into()));
            }
            if let Some(parent_id) = parent_id {
                if parent_id == id {
                    return Err(CoreError::InvalidInput(
                        "A folder cannot be moved into itself".into(),
                    ));
                }
                if !folders.iter().any(|folder| folder.id == parent_id) {
                    return Err(CoreError::InvalidInput("Parent folder not found".into()));
                }
                let mut cursor = Some(parent_id);
                while let Some(current) = cursor {
                    if current == id {
                        return Err(CoreError::InvalidInput(
                            "A folder cannot be moved into its own subfolder".into(),
                        ));
                    }
                    cursor = folders
                        .iter()
                        .find(|folder| folder.id == current)
                        .and_then(|folder| folder.parent_id.as_deref());
                }
            }
            core_db::move_folder(db, id, parent_id).map_err(db_err)?;
            Ok(())
        })
    }

    pub fn rename_folder(&self, id: &str, name: &str) -> CoreResult<()> {
        self.with_db(|db| core_db::rename_folder(db, id, name).map_err(db_err))
    }

    /// Deleting a folder never deletes its pages — they fall back to the root.
    pub fn delete_folder(&self, id: &str) -> CoreResult<()> {
        self.with_db(|db| core_db::delete_folder(db, id).map_err(db_err))
    }

    // ── Blocks ──────────────────────────────────────────────────────────────

    pub fn get_blocks(&self, document_id: &str) -> CoreResult<Vec<Block>> {
        self.with_db(|db| core_db::query_blocks(db, document_id).map_err(db_err))
    }

    pub fn upsert_block(
        &self,
        id: &str,
        document_id: &str,
        block_type: &str,
        content: serde_json::Value,
        sort_order: f64,
    ) -> CoreResult<Block> {
        self.with_db(|db| {
            let now = core_db::now_rfc3339();
            let block = Block {
                id: id.to_string(),
                document_id: document_id.to_string(),
                block_type: block_type.to_string(),
                content,
                sort_order,
                created_at: now.clone(),
                updated_at: now,
            };
            let saved = core_db::upsert_block(db, &block).map_err(db_err)?;
            self.bump_revision();
            Ok(saved)
        })
    }

    pub fn delete_block(&self, id: &str) -> CoreResult<()> {
        self.with_db(|db| {
            core_db::delete_block(db, id).map_err(db_err)?;
            self.bump_revision();
            Ok(())
        })
    }

    // ── Home-screen widgets ─────────────────────────────────────────────────

    /// Notes the user shared to widgets, projected in one query (issue #122).
    /// The Android cache wraps this in its Keystore envelope; widgets render
    /// the same rows on every platform.
    pub fn widget_notes(&self) -> CoreResult<Vec<WidgetNote>> {
        self.with_db(|db| {
            let sources = core_db::query_widget_sources(db).map_err(db_err)?;
            Ok(project_widget_notes(sources))
        })
    }

    /// Tick/untick one checklist row from a widget. Writes the document's own
    /// `doc` block through the same upsert path the editor uses, so rev, FTS
    /// and sync react exactly as a normal save.
    pub fn toggle_checklist_item(&self, doc_id: &str, index: usize) -> CoreResult<()> {
        self.with_db(|db| {
            let blocks = core_db::query_blocks(db, doc_id).map_err(db_err)?;
            let doc_block = blocks
                .iter()
                .find(|b| b.block_type == "doc")
                .ok_or_else(|| CoreError::InvalidInput("This page has no checklist".into()))?;
            let mut content = doc_block.content.clone();
            if !toggle_task_at(&mut content, index) {
                return Err(CoreError::InvalidInput("Checklist item not found".into()));
            }
            let now = core_db::now_rfc3339();
            let block = Block {
                id: doc_block.id.clone(),
                document_id: doc_id.to_string(),
                block_type: "doc".to_string(),
                content,
                sort_order: doc_block.sort_order,
                created_at: now.clone(),
                updated_at: now,
            };
            core_db::upsert_block(db, &block).map_err(db_err)?;
            Ok(())
        })
    }

    // ── Search, tags, pages, backlinks ──────────────────────────────────────

    pub fn search_all(&self, query: &str) -> CoreResult<Vec<SearchResult>> {
        self.with_db(|db| core_db::search_all(db, query).map_err(db_err))
    }

    pub fn get_all_tags(&self) -> CoreResult<Vec<TagInfo>> {
        self.with_db(|db| core_db::query_all_tags(db).map_err(db_err))
    }

    pub fn get_page_list(&self) -> CoreResult<Vec<PageInfo>> {
        self.with_db(|db| core_db::query_all_page_titles(db).map_err(db_err))
    }

    pub fn get_backlinks(&self, title: &str) -> CoreResult<Vec<Backlink>> {
        self.with_db(|db| core_db::query_backlinks(db, title).map_err(db_err))
    }

    pub fn find_relation_backlinks(&self, doc_id: &str) -> CoreResult<Vec<Backlink>> {
        self.with_db(|db| core_db::find_relation_backlinks(db, doc_id).map_err(db_err))
    }

    // ── Vault-scoped settings (encrypted at rest) ───────────────────────────

    pub fn get_setting(&self, key: &str) -> CoreResult<Option<String>> {
        self.with_db(|db| core_db::get_setting(db, key).map_err(db_err))
    }

    pub fn set_setting(&self, key: &str, value: &str) -> CoreResult<()> {
        self.with_db(|db| core_db::set_setting(db, key, value).map_err(db_err))
    }

    // ── Embeddings (RAG storage; inference stays in the shell) ─────────────

    pub fn upsert_embedding(
        &self,
        block_id: &str,
        document_id: &str,
        text: &str,
        vector: &[f64],
    ) -> CoreResult<()> {
        self.with_db(|db| {
            let now = core_db::now_rfc3339();
            core_db::upsert_embedding(db, block_id, document_id, text, vector, &now).map_err(db_err)
        })
    }

    /// Ranked retrieval: ANN top-k via the in-DB vec0 index (exact-cosine
    /// re-ranked), with an exact-scan fallback for unknown dimensions.
    pub fn search_embeddings(&self, query: &[f64], limit: usize) -> CoreResult<Vec<Embedding>> {
        self.with_db(|db| core_db::query_embeddings_topk(db, query, limit).map_err(db_err))
    }

    // ── Files, attachments, backup ──────────────────────────────────────────

    /// Write arbitrary bytes (markdown text or PNG) into the exports dir.
    pub fn export_file(&self, filename: &str, data: &[u8]) -> CoreResult<String> {
        let exports_dir = self.app_dir.join("exports");
        std::fs::create_dir_all(&exports_dir).map_err(io_err)?;
        let path = exports_dir.join(sanitize_filename(filename));
        std::fs::write(&path, data).map_err(io_err)?;
        Ok(path.to_string_lossy().to_string())
    }

    pub fn read_file(&self, path: &str) -> CoreResult<String> {
        std::fs::read_to_string(path).map_err(|e| io_err(format!("Failed to read file: {e}")))
    }

    /// Write bytes to a user-chosen path (markdown vault export, PNG saves).
    pub fn write_file(&self, path: &str, data: &[u8]) -> CoreResult<()> {
        std::fs::write(path, data).map_err(|e| io_err(format!("Failed to write file: {e}")))
    }

    /// Writes an attachment under <app_data>/attachments/<document_id>/ and
    /// returns the absolute path (the web UI serves it via the asset protocol).
    /// Storage is capped per vault so attachments cannot grow without bound.
    pub fn save_attachment(
        &self,
        document_id: &str,
        filename: &str,
        data: &[u8],
    ) -> CoreResult<String> {
        self.save_attachment_limited(document_id, filename, data, MAX_ATTACHMENTS_TOTAL_BYTES)
    }

    fn save_attachment_limited(
        &self,
        document_id: &str,
        filename: &str,
        data: &[u8],
        max_total: u64,
    ) -> CoreResult<String> {
        if !is_safe_storage_id(document_id) {
            return Err(CoreError::InvalidInput("Invalid document id".into()));
        }
        let root = self.app_dir.join("attachments");
        let existing = directory_size(&root);
        if existing.saturating_add(data.len() as u64) > max_total {
            let limit = if max_total >= 1024 * 1024 {
                format!("{} MiB", max_total / (1024 * 1024))
            } else {
                format!("{max_total} bytes")
            };
            return Err(CoreError::InvalidInput(format!(
                "Attachment storage limit of {limit} would be exceeded; delete some attachments or pages first."
            )));
        }
        let dir = root.join(document_id);
        std::fs::create_dir_all(&dir).map_err(io_err)?;
        let base = sanitize_filename(filename);
        let mut path = dir.join(&base);
        let mut i = 1;
        while path.exists() {
            // ponytail: naive "name (2)" dedupe, fine for local usage
            let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(&base);
            let ext = base.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
            path = dir.join(format!("{stem} ({i}).{ext}"));
            i += 1;
        }
        std::fs::write(&path, data).map_err(io_err)?;
        Ok(path.to_string_lossy().into_owned())
    }

    /// Self-contained encrypted backup: a VACUUM INTO snapshot of the
    /// SQLCipher database bundled with the password-wrapped `vault.key`, so a
    /// fresh install can restore with the same password (issue #185). The key
    /// file stays password-wrapped; no plaintext secret is added.
    pub fn backup_vault(&self) -> CoreResult<String> {
        let exports_dir = self.app_dir.join("exports");
        std::fs::create_dir_all(&exports_dir).map_err(io_err)?;
        let stamp = core_db::backup_timestamp();
        let snapshot = exports_dir.join(format!(".enclave-snapshot-{stamp}.db"));
        let _ = std::fs::remove_file(&snapshot);
        let sql = format!(
            "VACUUM INTO '{}'",
            snapshot.to_string_lossy().replace('\'', "''")
        );
        let result = self.with_db(|db| db.execute(&sql, []).map(|_| ()).map_err(db_err));
        if let Err(error) = result {
            let _ = std::fs::remove_file(&snapshot);
            return Err(error);
        }
        let db_bytes = match std::fs::read(&snapshot) {
            Ok(bytes) => bytes,
            Err(error) => {
                let _ = std::fs::remove_file(&snapshot);
                return Err(io_err(error));
            }
        };
        let _ = std::fs::remove_file(&snapshot);
        let sync_key = self
            .sync_key
            .lock()
            .map_err(|_| poisoned())?
            .ok_or(CoreError::VaultLocked)?;
        let pack_key = backup_attachments_key(&sync_key);
        let files = collect_attachment_files(&self.app_dir.join("attachments"))?;
        let plain_pack = encode_attachment_pack(&files);
        let encrypted_pack = encrypt_attachment_pack(&pack_key, &plain_pack)?;
        let key_blob = self.load_vault_key().unwrap_or_default();
        let container = encode_backup(&key_blob, &db_bytes, &encrypted_pack);
        let dest = exports_dir.join(format!("enclave-backup-{stamp}.enclave"));
        std::fs::write(&dest, container).map_err(io_err)?;
        Ok(dest.to_string_lossy().to_string())
    }

    /// Derive the vault key from a password or a 12-word recovery phrase.
    /// Used by restore to re-authenticate a destructive operation.
    fn key_from_secret(&self, secret: &str) -> CoreResult<[u8; 32]> {
        let trimmed = secret.trim();
        let lowered = trimmed.to_lowercase();
        if crypto::validate_mnemonic(&lowered) {
            return crypto::derive_master_key(&lowered);
        }
        let blob = self.load_vault_key()?;
        let mnemonic = crypto::decrypt_with_password(&blob, secret)?;
        if !crypto::validate_mnemonic(&mnemonic) {
            return Err(CoreError::InvalidInput(
                "Invalid password — check it, or use the recovery phrase".into(),
            ));
        }
        crypto::derive_master_key(&mnemonic)
    }

    /// Replace the vault database (and, for a self-contained container, the
    /// password-wrapped key file) with a backup snapshot.
    ///
    /// `secret` is the backup's password or its 12-word recovery phrase: a
    /// restore is destructive, so it re-authenticates the owner instead of
    /// reusing a session. For a container backup the password is checked
    /// against the bundled `vault.key`, so a fresh install can restore with
    /// the same password; legacy DB-only backups keep the old behaviour and
    /// need the recovery phrase when no local key file exists. The database is
    /// validated on a temp copy first with the derived key, then the live
    /// vault is locked and its files are replaced; the core ends locked.
    pub async fn restore_vault(&self, secret: &str, backup: &[u8]) -> CoreResult<()> {
        let parsed = parse_backup(backup)?;
        let key = if let Some(key_blob) = parsed.key_blob {
            key_from_backup_secret(secret, key_blob)?
        } else {
            self.key_from_secret(secret)?
        };

        let restore_dir = self.app_dir.join("restore");
        let _ = std::fs::remove_dir_all(&restore_dir);
        std::fs::create_dir_all(&restore_dir).map_err(io_err)?;
        let staged = restore_dir.join("restore.db");
        std::fs::write(&staged, parsed.db_bytes).map_err(io_err)?;

        // A v3 container carries the backup's attachment pack. Decrypt and
        // stage it (or an empty attachments directory) before touching the
        // live vault, so corruption fails closed.
        let staged_attachments = if let Some(pack) = parsed.attachment_pack {
            let pack_key = backup_attachments_key(&core_network::crypto::derive_sync_key(&key));
            let plain = match decrypt_attachment_pack(&pack_key, pack) {
                Ok(plain) => plain,
                Err(error) => {
                    let _ = std::fs::remove_dir_all(&restore_dir);
                    return Err(error);
                }
            };
            let entries = match parse_attachment_pack(&plain) {
                Ok(entries) => entries,
                Err(error) => {
                    let _ = std::fs::remove_dir_all(&restore_dir);
                    return Err(error);
                }
            };
            let dir = restore_dir.join("attachments");
            let staged = (|| -> CoreResult<()> {
                std::fs::create_dir_all(&dir).map_err(io_err)?;
                for entry in &entries {
                    let doc_dir = dir.join(entry.document_id);
                    std::fs::create_dir_all(&doc_dir).map_err(io_err)?;
                    std::fs::write(doc_dir.join(entry.filename), entry.bytes).map_err(io_err)?;
                }
                Ok(())
            })();
            if let Err(error) = staged {
                let _ = std::fs::remove_dir_all(&restore_dir);
                return Err(error);
            }
            Some(dir)
        } else {
            None
        };

        let check = match core_db::open_vault(&staged, &key) {
            Ok(conn) => conn,
            Err(_) => {
                let _ = std::fs::remove_dir_all(&restore_dir);
                return Err(CoreError::InvalidInput(
                    "That backup does not open with that password or recovery phrase — it belongs to a different vault".into(),
                ));
            }
        };
        let version: i32 = check
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(db_err)?;
        if version > core_db::SCHEMA_VERSION {
            drop(check);
            let _ = std::fs::remove_dir_all(&restore_dir);
            return Err(CoreError::InvalidInput(format!(
                "That backup is from a newer Enclave (vault schema v{version}) — update the app first"
            )));
        }
        drop(check);

        // Close the live vault (and its network) before swapping the file.
        self.lock_vault().await?;
        let dest = self.app_dir.join(DB_FILENAME);
        std::fs::rename(&staged, &dest).map_err(io_err)?;
        // The previous vault's write-ahead files must not sit next to the new
        // database; SQLCipher would refuse the mismatched WAL.
        let _ = std::fs::remove_file(self.app_dir.join(format!("{DB_FILENAME}-wal")));
        let _ = std::fs::remove_file(self.app_dir.join(format!("{DB_FILENAME}-shm")));
        // A v3 backup replaces the local attachment folder with its pack;
        // v2 and legacy DB-only backups leave existing attachments untouched.
        if let Some(staged_attachments) = staged_attachments {
            let live = self.app_dir.join("attachments");
            let previous = self.app_dir.join("attachments.restore-old");
            let _ = std::fs::remove_dir_all(&previous);
            let had_live = live.exists();
            if had_live {
                if let Err(error) = std::fs::rename(&live, &previous) {
                    let _ = std::fs::remove_dir_all(&restore_dir);
                    return Err(io_err(error));
                }
            }
            if let Err(error) = std::fs::rename(&staged_attachments, &live) {
                if had_live {
                    let _ = std::fs::rename(&previous, &live);
                }
                let _ = std::fs::remove_dir_all(&restore_dir);
                return Err(io_err(error));
            }
            let _ = std::fs::remove_dir_all(&previous);
        }
        let _ = std::fs::remove_dir_all(&restore_dir);
        // A container carries the backup's password-wrapped key file; write it
        // so the restored vault can be unlocked with that password. Legacy
        // DB-only backups leave the existing key file untouched.
        if let Some(key_blob) = parsed.key_blob {
            if !key_blob.is_empty() {
                self.store_vault_key(key_blob)?;
            }
        }
        Ok(())
    }

    // ── Vault key file (encrypted seed phrase for password-based login) ─────

    pub fn store_vault_key(&self, key_data: &[u8]) -> CoreResult<()> {
        std::fs::write(self.app_dir.join(KEY_FILENAME), key_data).map_err(io_err)
    }

    pub fn load_vault_key(&self) -> CoreResult<Vec<u8>> {
        std::fs::read(self.app_dir.join(KEY_FILENAME))
            .map_err(|_| CoreError::InvalidInput("No password set".to_string()))
    }

    // ── P2P network ─────────────────────────────────────────────────────────

    pub async fn start_network(&self, name: Option<String>) -> CoreResult<()> {
        let name = name.unwrap_or_else(|| "Enclave".to_string());
        let key = self
            .sync_key
            .lock()
            .map_err(|_| poisoned())?
            .ok_or_else(|| {
                CoreError::InvalidInput("Vault is locked — unlock before enabling sync".to_string())
            })?;
        self.network
            .start(&name, key)
            .await
            .map_err(CoreError::Network)
    }

    pub async fn stop_network(&self) -> CoreResult<()> {
        self.network.stop().await.map_err(CoreError::Network)
    }

    /// Manual peer connect for networks where mDNS discovery is blocked.
    pub async fn connect_peer(&self, host: &str, port: u16) -> CoreResult<()> {
        self.network
            .connect_peer(host, port)
            .await
            .map_err(CoreError::Network)
    }

    pub async fn network_status(&self) -> NetworkStatus {
        self.network.status().await
    }

    /// Merge a peer snapshot (doc-level LWW). Used by the built-in message
    /// handler and by shells that drive the sync loop themselves.
    pub fn merge_snapshot(&self, docs: &[Document], blocks: &[Block]) -> CoreResult<SyncStats> {
        self.with_db(|db| {
            let stats = core_db::sync_merge(db, docs, blocks).map_err(db_err)?;
            // Merges happen inside the core, so this bump is what lets a shell
            // notice that widget-visible data changed.
            self.bump_revision();
            Ok(stats)
        })
    }

    // ── Sync protocol (LAN v3 — incremental) ────────────────────────────────

    /// Wire protocol: both sides send hello on connect; each answers with a
    /// digest of doc metadata (id, rev, updated_at, deleted_at). The digest
    /// receiver diffs it against its own index and pulls only newer/missing
    /// docs via need → partial snapshot → merge (doc-level LWW) → ack. A
    /// converged pair exchanges need([]) → snapshot([]) → ack, which also
    /// refreshes "last synced" without moving payload.
    /// Consume peer messages for the lifetime of the process and merge
    /// snapshots into the vault. Call once after unlock — the first caller
    /// wins the message receiver; events fan out to [`subscribe_sync_events`].
    ///
    /// Owning the loop in the core (not in a shell) is what lets the native
    /// Android app sync without the WebView editor island running.
    pub async fn run_sync_loop(self: Arc<Self>) {
        let rx = {
            let mut guard = self.network.message_rx.lock().await;
            guard.take()
        };
        let Some(mut rx) = rx else {
            return; // loop already running (or the network was never set up)
        };
        while let Some(msg) = rx.recv().await {
            let tx = self.sync_events.clone();
            self.handle_sync_message(msg, move |event| {
                let _ = tx.send(event);
            })
            .await;
        }
    }

    pub fn sync_digest(&self) -> Option<String> {
        let payload = self.with_db(|db| {
            let index = core_db::query_doc_index(db).map_err(db_err)?;
            SyncFrame::Digest { docs: index }
                .to_json()
                .map_err(|e| CoreError::InvalidInput(format!("digest frame: {e}")))
        });
        payload.ok()
    }

    pub fn sync_snapshot_for(&self, ids: &[String]) -> Option<String> {
        let payload = self.with_db(|db| {
            let (docs, blocks, folders) = core_db::query_sync_data_for(db, ids).map_err(db_err)?;
            SyncFrame::Snapshot {
                docs,
                blocks,
                folders,
            }
            .to_json()
            .map_err(|e| CoreError::InvalidInput(format!("snapshot frame: {e}")))
        });
        payload.ok()
    }

    /// Handle one peer message; `emit` receives shell-facing events. The
    /// Android shell passes a callback that maps these onto UI/notification.
    pub async fn handle_sync_message(&self, msg: PeerMessage, emit: impl Fn(SyncEvent)) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&msg.payload) else {
            return;
        };
        match v["kind"].as_str() {
            Some("hello") => {
                let peer_id = v["peer_id"].as_str().unwrap_or(&msg.from_peer).to_string();
                if let Some(digest) = self.sync_digest() {
                    self.network.send_to(&peer_id, digest).await;
                    eprintln!("sync: hello from {peer_id} — digest sent");
                } else {
                    eprintln!("sync: hello from {peer_id} — digest unavailable (vault locked?)");
                }
            }
            Some("digest") => {
                let peer_id = v["peer_id"].as_str().unwrap_or(&msg.from_peer).to_string();
                // Strict parse (issue #57 lesson): a malformed digest is
                // dropped, never silently treated as "nothing changed".
                let Ok(remote_index) =
                    serde_json::from_value::<Vec<DocIndexEntry>>(v["docs"].clone())
                else {
                    eprintln!("sync: malformed digest from {peer_id} ignored");
                    return;
                };
                let want = self.with_db(|db| {
                    let local = core_db::query_doc_index(db).map_err(db_err)?;
                    Ok(core_db::diff_doc_index(&local, &remote_index))
                });
                match want {
                    Ok(want) => {
                        if !want.is_empty() {
                            eprintln!(
                                "sync: digest from {peer_id} — pulling {} doc(s)",
                                want.len()
                            );
                        }
                        let need = SyncFrame::Need { ids: want };
                        match need.to_json() {
                            Ok(need) => self.network.send_to(&peer_id, need).await,
                            Err(e) => eprintln!("sync: need frame from {peer_id} failed: {e}"),
                        }
                    }
                    Err(e) => eprintln!("sync: digest from {peer_id} — local index failed: {e}"),
                }
            }
            Some("need") => {
                let peer_id = v["peer_id"].as_str().unwrap_or(&msg.from_peer).to_string();
                let Ok(ids) = serde_json::from_value::<Vec<String>>(v["ids"].clone()) else {
                    eprintln!("sync: malformed need from {peer_id} ignored");
                    return;
                };
                if let Some(snapshot) = self.sync_snapshot_for(&ids) {
                    self.network.send_to(&peer_id, snapshot).await;
                    eprintln!("sync: need from {peer_id} — sent {} doc(s)", ids.len());
                } else {
                    eprintln!("sync: need from {peer_id} — snapshot unavailable (vault locked?)");
                }
            }
            Some("snapshot") => {
                let peer_id = v["peer_id"].as_str().unwrap_or(&msg.from_peer).to_string();
                // Parse strictly: a malformed snapshot must NOT merge an empty
                // set and must NOT report a successful sync.
                let (docs, blocks) = match (
                    serde_json::from_value::<Vec<Document>>(v["docs"].clone()),
                    serde_json::from_value::<Vec<Block>>(v["blocks"].clone()),
                ) {
                    (Ok(d), Ok(b)) => (d, b),
                    (e1, e2) => {
                        eprintln!(
                            "sync: malformed snapshot from {peer_id} ignored (docs: {:?}, blocks: {:?})",
                            e1.err(),
                            e2.err()
                        );
                        return;
                    }
                };
                // Folders first so the docs that reference them land in place.
                // Missing `folders` (older peer) is fine — empty list.
                let folders =
                    serde_json::from_value::<Vec<Folder>>(v["folders"].clone()).unwrap_or_default();
                match self.with_db(|db| core_db::merge_folders(db, &folders).map_err(db_err)) {
                    Ok(added) if added > 0 => {
                        eprintln!("sync: folders from {peer_id} — {} new folder(s)", added)
                    }
                    Ok(_) => {}
                    Err(e) => eprintln!("sync: folder merge from {peer_id} failed: {e}"),
                }
                match self.merge_snapshot(&docs, &blocks) {
                    Ok(stats) => {
                        eprintln!(
                            "sync: merged snapshot from {peer_id} — {} docs / {} blocks changed (received {} docs, {} blocks)",
                            stats.docs_changed, stats.blocks_changed, docs.len(), blocks.len()
                        );
                        self.network.mark_synced().await;
                        let ack = SyncFrame::Ack {
                            docs_changed: stats.docs_changed as u64,
                            blocks_changed: stats.blocks_changed as u64,
                        };
                        match ack.to_json() {
                            Ok(ack) => self.network.send_to(&peer_id, ack).await,
                            Err(e) => eprintln!("sync: ack frame to {peer_id} failed: {e}"),
                        }
                        emit(SyncEvent::Done {
                            peer: peer_id,
                            docs_changed: stats.docs_changed as u64,
                            blocks_changed: stats.blocks_changed as u64,
                        });
                    }
                    Err(CoreError::VaultLocked) => {
                        eprintln!("sync: snapshot from {peer_id} ignored — vault locked");
                    }
                    Err(e) => {
                        // Never silent: a merge failure used to vanish into the
                        // old `Err(_) => ignore` arm. Log it and toast it.
                        eprintln!("sync: snapshot merge from {peer_id} failed: {e}");
                        emit(SyncEvent::PeerFailed {
                            host: peer_id,
                            error: format!("merge failed: {e}"),
                        });
                    }
                }
            }
            Some("session_failed") => {
                // Transport-level failure worth surfacing (wrong-key peer,
                // dead handshake) — the UI listens for this and toasts it.
                emit(SyncEvent::PeerFailed {
                    host: v["host"].as_str().unwrap_or(&msg.from_peer).to_string(),
                    error: v["error"]
                        .as_str()
                        .unwrap_or("connection failed")
                        .to_string(),
                });
            }
            Some("ack") => {
                self.network.mark_synced().await;
                emit(SyncEvent::Done {
                    peer: v["peer_id"].as_str().unwrap_or(&msg.from_peer).to_string(),
                    docs_changed: v["docs_changed"].as_u64().unwrap_or(0),
                    blocks_changed: v["blocks_changed"].as_u64().unwrap_or(0),
                });
            }
            _ => {}
        }
    }
}

/// Keep unicode letters/digits (CJK, accents survive); only path separators
/// and control characters become underscores.
/// Document ids become directory names under attachments/; reject path
/// separators, traversal and control characters instead of trusting callers.
fn is_safe_storage_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id != "."
        && id != ".."
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
}

fn directory_size(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| {
            let path = entry.path();
            let Ok(meta) = path.symlink_metadata() else {
                return 0;
            };
            if meta.is_dir() {
                directory_size(&path)
            } else if meta.is_file() {
                meta.len()
            } else {
                0
            }
        })
        .sum()
}

fn sanitize_filename(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = safe.trim();
    if trimmed.is_empty() {
        "untitled".into()
    } else {
        trimmed.into()
    }
}

/// Build the v3 self-contained backup container: magic, u32-le key length,
/// wrapped key-file bytes, u64-le database length, raw database, then a
/// u64-le length-prefixed encrypted attachment pack.
fn encode_backup(key_blob: &[u8], db_bytes: &[u8], attachment_pack: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(
        BACKUP_PREFIX_LEN + key_blob.len() + 8 + db_bytes.len() + 8 + attachment_pack.len(),
    );
    out.extend_from_slice(BACKUP_MAGIC_V3);
    out.extend_from_slice(&(key_blob.len() as u32).to_le_bytes());
    out.extend_from_slice(key_blob);
    out.extend_from_slice(&(db_bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(db_bytes);
    out.extend_from_slice(&(attachment_pack.len() as u64).to_le_bytes());
    out.extend_from_slice(attachment_pack);
    out
}

struct ParsedBackup<'a> {
    key_blob: Option<&'a [u8]>,
    db_bytes: &'a [u8],
    attachment_pack: Option<&'a [u8]>,
}

fn take_backup_bytes<'a>(
    data: &'a [u8],
    pos: &mut usize,
    len: usize,
    error: &str,
) -> CoreResult<&'a [u8]> {
    let end = pos
        .checked_add(len)
        .filter(|end| *end <= data.len())
        .ok_or_else(|| CoreError::InvalidInput(error.to_owned()))?;
    let slice = &data[*pos..end];
    *pos = end;
    Ok(slice)
}

fn parse_backup_v3(data: &[u8]) -> CoreResult<ParsedBackup<'_>> {
    let malformed = || CoreError::InvalidInput("The backup container is malformed".into());
    let mut pos = 0;
    let key_len_bytes = take_backup_bytes(data, &mut pos, 4, "The backup container is truncated")?;
    let key_len = u32::from_le_bytes(key_len_bytes.try_into().expect("4 bytes")) as usize;
    if key_len > MAX_BACKUP_KEY_BYTES {
        return Err(malformed());
    }
    let key_blob = take_backup_bytes(data, &mut pos, key_len, "The backup container is malformed")?;
    let db_len_bytes = take_backup_bytes(data, &mut pos, 8, "The backup container is truncated")?;
    let db_len = u64::from_le_bytes(db_len_bytes.try_into().expect("8 bytes"));
    let db_len = usize::try_from(db_len).map_err(|_| malformed())?;
    if db_len == 0 {
        return Err(CoreError::InvalidInput(
            "The backup container contains no vault database".into(),
        ));
    }
    let db_bytes = take_backup_bytes(data, &mut pos, db_len, "The backup container is truncated")?;
    let pack_len_bytes = take_backup_bytes(data, &mut pos, 8, "The backup container is truncated")?;
    let pack_len = u64::from_le_bytes(pack_len_bytes.try_into().expect("8 bytes"));
    let pack_len = usize::try_from(pack_len).map_err(|_| malformed())?;
    // Four-byte file count, then up to 399 bytes of lengths/ids/names per
    // file, plus the attachment limit, nonce and AEAD tag.
    let max_pack_len = MAX_ATTACHMENTS_TOTAL_BYTES
        .saturating_add(MAX_BACKUP_ATTACHMENT_FILES as u64 * 400)
        .saturating_add((4 + BACKUP_ATTACHMENT_NONCE_LEN + BACKUP_ATTACHMENT_TAG_LEN) as u64);
    if pack_len < BACKUP_ATTACHMENT_NONCE_LEN + BACKUP_ATTACHMENT_TAG_LEN + 4
        || u64::try_from(pack_len).unwrap_or(u64::MAX) > max_pack_len
    {
        return Err(malformed());
    }
    let attachment_pack = take_backup_bytes(
        data,
        &mut pos,
        pack_len,
        "The backup container is truncated",
    )?;
    if pos != data.len() {
        return Err(CoreError::InvalidInput(
            "The backup container has trailing bytes".into(),
        ));
    }
    Ok(ParsedBackup {
        key_blob: Some(key_blob),
        db_bytes,
        attachment_pack: Some(attachment_pack),
    })
}

/// Split a backup into its key file, database bytes and optional encrypted
/// attachment pack. A legacy DB-only file returns no key and no attachment
/// pack; v2 containers return a key and database only.
fn parse_backup(backup: &[u8]) -> CoreResult<ParsedBackup<'_>> {
    if backup.is_empty() {
        return Err(CoreError::InvalidInput("The backup file is empty".into()));
    }
    if let Some(data) = backup.strip_prefix(BACKUP_MAGIC_V3) {
        return parse_backup_v3(data);
    }
    let Some(rest) = backup.strip_prefix(BACKUP_MAGIC) else {
        return Ok(ParsedBackup {
            key_blob: None,
            db_bytes: backup,
            attachment_pack: None,
        });
    };
    if rest.len() < 4 {
        return Err(CoreError::InvalidInput(
            "The backup container is truncated".into(),
        ));
    }
    let key_len = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
    let rest = &rest[4..];
    if key_len > MAX_BACKUP_KEY_BYTES || key_len > rest.len() {
        return Err(CoreError::InvalidInput(
            "The backup container is malformed".into(),
        ));
    }
    let (key_blob, db_bytes) = rest.split_at(key_len);
    if db_bytes.is_empty() {
        return Err(CoreError::InvalidInput(
            "The backup container contains no vault database".into(),
        ));
    }
    Ok(ParsedBackup {
        key_blob: Some(key_blob),
        db_bytes,
        attachment_pack: None,
    })
}

fn backup_attachments_key(sync_key: &[u8; 32]) -> [u8; 32] {
    core_network::crypto::derive_key(sync_key, BACKUP_ATTACHMENTS_SALT, BACKUP_ATTACHMENTS_INFO)
}

struct OwnedBackupAttachment {
    document_id: String,
    filename: String,
    bytes: Vec<u8>,
}

fn is_safe_attachment_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
}

fn collect_attachment_files(root: &Path) -> CoreResult<Vec<OwnedBackupAttachment>> {
    let mut files = Vec::new();
    if !root.exists() {
        return Ok(files);
    }
    let mut doc_entries: Vec<_> = std::fs::read_dir(root)
        .map_err(io_err)?
        .flatten()
        .filter_map(|entry| {
            let file_type = entry.file_type().ok()?;
            file_type.is_dir().then(|| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    entry.path(),
                )
            })
        })
        .collect();
    doc_entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut total = 0u64;
    for (document_id, doc_dir) in doc_entries {
        if !is_safe_storage_id(&document_id) {
            continue;
        }
        let mut file_entries: Vec<_> = std::fs::read_dir(&doc_dir)
            .map_err(io_err)?
            .flatten()
            .filter_map(|entry| {
                let file_type = entry.file_type().ok()?;
                file_type.is_file().then(|| {
                    (
                        entry.file_name().to_string_lossy().into_owned(),
                        entry.path(),
                    )
                })
            })
            .collect();
        file_entries.sort_by(|a, b| a.0.cmp(&b.0));
        for (filename, path) in file_entries {
            if !is_safe_attachment_filename(&filename) {
                continue;
            }
            let meta = std::fs::symlink_metadata(&path).map_err(io_err)?;
            total = total.saturating_add(meta.len());
            if total > MAX_ATTACHMENTS_TOTAL_BYTES {
                return Err(CoreError::InvalidInput(
                    "Vault attachments exceed the 512 MiB backup limit".into(),
                ));
            }
            if files.len() >= MAX_BACKUP_ATTACHMENT_FILES {
                return Err(CoreError::InvalidInput(
                    "Vault attachments exceed the backup file-count limit".into(),
                ));
            }
            let bytes = std::fs::read(&path).map_err(io_err)?;
            files.push(OwnedBackupAttachment {
                document_id: document_id.clone(),
                filename,
                bytes,
            });
        }
    }
    Ok(files)
}

fn encode_attachment_pack(files: &[OwnedBackupAttachment]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for file in files {
        out.extend_from_slice(&(file.document_id.len() as u32).to_le_bytes());
        out.extend_from_slice(file.document_id.as_bytes());
        out.extend_from_slice(&(file.filename.len() as u32).to_le_bytes());
        out.extend_from_slice(file.filename.as_bytes());
        out.extend_from_slice(&(file.bytes.len() as u64).to_le_bytes());
        out.extend_from_slice(&file.bytes);
    }
    out
}

struct AttachmentPackEntry<'a> {
    document_id: &'a str,
    filename: &'a str,
    bytes: &'a [u8],
}

fn parse_attachment_pack(pack: &[u8]) -> CoreResult<Vec<AttachmentPackEntry<'_>>> {
    let malformed = || CoreError::InvalidInput("The backup attachment pack is malformed".into());
    let mut pos = 0;
    let count_bytes =
        take_backup_bytes(pack, &mut pos, 4, "The backup attachment pack is truncated")?;
    let count = u32::from_le_bytes(count_bytes.try_into().expect("4 bytes")) as usize;
    if count > MAX_BACKUP_ATTACHMENT_FILES {
        return Err(malformed());
    }
    let mut entries = Vec::with_capacity(count);
    let mut total = 0u64;
    for _ in 0..count {
        let doc_len = u32::from_le_bytes(
            take_backup_bytes(pack, &mut pos, 4, "The backup attachment pack is truncated")?
                .try_into()
                .expect("4 bytes"),
        ) as usize;
        if doc_len == 0 || doc_len > 128 {
            return Err(malformed());
        }
        let doc_bytes = take_backup_bytes(
            pack,
            &mut pos,
            doc_len,
            "The backup attachment pack is truncated",
        )?;
        let document_id = std::str::from_utf8(doc_bytes).map_err(|_| malformed())?;
        if !is_safe_storage_id(document_id) {
            return Err(malformed());
        }
        let name_len = u32::from_le_bytes(
            take_backup_bytes(pack, &mut pos, 4, "The backup attachment pack is truncated")?
                .try_into()
                .expect("4 bytes"),
        ) as usize;
        if name_len == 0 || name_len > 255 {
            return Err(malformed());
        }
        let name_bytes = take_backup_bytes(
            pack,
            &mut pos,
            name_len,
            "The backup attachment pack is truncated",
        )?;
        let filename = std::str::from_utf8(name_bytes).map_err(|_| malformed())?;
        if !is_safe_attachment_filename(filename) {
            return Err(malformed());
        }
        let len_bytes =
            take_backup_bytes(pack, &mut pos, 8, "The backup attachment pack is truncated")?;
        let data_len = u64::from_le_bytes(len_bytes.try_into().expect("8 bytes"));
        total = total.saturating_add(data_len);
        if total > MAX_ATTACHMENTS_TOTAL_BYTES {
            return Err(CoreError::InvalidInput(
                "The backup attachment pack exceeds the 512 MiB limit".into(),
            ));
        }
        let data_len = usize::try_from(data_len).map_err(|_| malformed())?;
        let bytes = take_backup_bytes(
            pack,
            &mut pos,
            data_len,
            "The backup attachment pack is truncated",
        )?;
        entries.push(AttachmentPackEntry {
            document_id,
            filename,
            bytes,
        });
    }
    if pos != pack.len() {
        return Err(malformed());
    }
    Ok(entries)
}

fn encrypt_attachment_pack(pack_key: &[u8; 32], plaintext: &[u8]) -> CoreResult<Vec<u8>> {
    let mut nonce = [0u8; BACKUP_ATTACHMENT_NONCE_LEN];
    {
        use rand::RngCore as _;
        rand::rng().fill_bytes(&mut nonce);
    }
    let encrypted = core_network::crypto::encrypt(pack_key, &nonce, plaintext)
        .map_err(CoreError::InvalidInput)?;
    let mut out = Vec::with_capacity(BACKUP_ATTACHMENT_NONCE_LEN + encrypted.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&encrypted);
    Ok(out)
}

fn decrypt_attachment_pack(pack_key: &[u8; 32], blob: &[u8]) -> CoreResult<Vec<u8>> {
    if blob.len() < BACKUP_ATTACHMENT_NONCE_LEN + BACKUP_ATTACHMENT_TAG_LEN {
        return Err(CoreError::InvalidInput(
            "The backup attachment pack is truncated".into(),
        ));
    }
    let (nonce_bytes, ciphertext) = blob.split_at(BACKUP_ATTACHMENT_NONCE_LEN);
    let nonce: [u8; BACKUP_ATTACHMENT_NONCE_LEN] = nonce_bytes.try_into().expect("24 bytes");
    core_network::crypto::decrypt(pack_key, &nonce, ciphertext).map_err(|_| {
        CoreError::InvalidInput(
            "The backup's attachments could not be decrypted — the file is corrupt or tampered"
                .into(),
        )
    })
}

/// Derive the database key for a self-contained backup: a recovery phrase
/// derives the master key directly, while a password unwraps the container's
/// password-wrapped `vault.key` (which works on a fresh install).
fn key_from_backup_secret(secret: &str, key_blob: &[u8]) -> CoreResult<[u8; 32]> {
    let trimmed = secret.trim();
    let lowered = trimmed.to_lowercase();
    if crypto::validate_mnemonic(&lowered) {
        return crypto::derive_master_key(&lowered);
    }
    if key_blob.is_empty() {
        return Err(CoreError::InvalidInput(
            "This backup has no password key — use the 12-word recovery phrase".into(),
        ));
    }
    let mnemonic = crypto::decrypt_with_password(key_blob, secret)?;
    if !crypto::validate_mnemonic(&mnemonic) {
        return Err(CoreError::InvalidInput(
            "Invalid password — check it, or use the recovery phrase".into(),
        ));
    }
    crypto::derive_master_key(&mnemonic)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unlocked() -> (tempfile::TempDir, EnclaveCore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let core = EnclaveCore::new(dir.path());
        assert!(!core.is_vault_initialized());
        core.init_vault(&[7u8; 32]).expect("init vault");
        (dir, core)
    }

    #[test]
    fn locked_vault_rejects_data_access() {
        let dir = tempfile::tempdir().unwrap();
        let core = EnclaveCore::new(dir.path());
        assert!(matches!(core.list_documents(), Err(CoreError::VaultLocked)));
        assert!(matches!(core.get_blocks("x"), Err(CoreError::VaultLocked)));
    }

    /// The home screen's projection has to carry a real note's text, not only
    /// parse a hand-written payload: this exercises the same path the FFI takes
    /// (create a document, write its `doc` block, read `home_notes`).
    #[test]
    fn home_notes_carry_the_preview_and_the_icon() {
        let (_dir, core) = unlocked();
        let doc = core.create_document("Standup").unwrap();

        let content = serde_json::json!({
            "type": "doc",
            "content": [
                {"type": "paragraph", "content": [{"type": "text", "text": "Notes from the standup"}]},
                {"type": "taskList", "content": [
                    {"type": "taskItem", "attrs": {"checked": true},
                     "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Ship it"}]}]}
                ]}
            ]
        });
        core.upsert_block(&doc.id, &doc.id, "doc", content.clone(), 1.0)
            .unwrap();
        core.upsert_block(
            "icon-block",
            &doc.id,
            "icon",
            serde_json::json!({"emoji": "🎯"}),
            2.0,
        )
        .unwrap();

        let notes = core.home_notes().unwrap();
        let note = notes
            .iter()
            .find(|n| n.document.id == doc.id)
            .expect("note");
        assert_eq!(
            note.doc_json
                .as_deref()
                .map(crate::preview::plain_text)
                .unwrap_or_default(),
            "Notes from the standup\n☑ Ship it",
        );
        assert_eq!(note.emoji.as_deref(), Some("🎯"));
    }

    #[test]
    fn vault_lifecycle() {
        let (_dir, core) = unlocked();
        assert!(core.is_vault_initialized());
        assert!(matches!(
            core.init_vault(&[1u8; 32]),
            Err(CoreError::VaultAlreadyExists)
        ));
        core.reset_vault().unwrap();
        assert!(!core.is_vault_initialized());
    }

    #[test]
    fn document_and_block_round_trip() {
        let (_dir, core) = unlocked();

        let doc = core.create_document("Hello").unwrap();
        assert_eq!(core.list_documents().unwrap().len(), 1);
        // create_document seeds one empty paragraph block.
        assert_eq!(core.get_blocks(&doc.id).unwrap().len(), 1);

        let block = core
            .upsert_block(
                "block-1",
                &doc.id,
                "doc",
                serde_json::json!({ "type": "doc", "content": [] }),
                0.0,
            )
            .unwrap();
        assert_eq!(block.block_type, "doc");
        assert_eq!(core.get_blocks(&doc.id).unwrap().len(), 2);

        core.update_document_title(&doc.id, "Renamed").unwrap();
        assert_eq!(core.get_document(&doc.id).unwrap().title, "Renamed");

        core.delete_block("block-1").unwrap();
        assert_eq!(core.get_blocks(&doc.id).unwrap().len(), 1);
    }

    #[test]
    fn folders_favorites_and_archive() {
        let (_dir, core) = unlocked();
        let doc = core.create_document("Doc").unwrap();
        let folder = core.create_folder("Projects").unwrap();
        assert_eq!(core.list_folders().unwrap().len(), 1);

        let moved = core.move_document(&doc.id, Some(&folder.id)).unwrap();
        assert_eq!(moved.folder_id.as_deref(), Some(folder.id.as_str()));
        core.rename_folder(&folder.id, "Work").unwrap();
        assert_eq!(core.list_folders().unwrap()[0].name, "Work");

        assert!(!core.get_document(&doc.id).unwrap().is_favorite);
        assert!(core.toggle_favorite(&doc.id).unwrap().is_favorite);

        core.archive_document(&doc.id).unwrap();
        assert_eq!(core.list_documents().unwrap().len(), 0);
        assert_eq!(core.list_archived_documents().unwrap().len(), 1);
        core.restore_document(&doc.id).unwrap();
        assert_eq!(core.list_archived_documents().unwrap().len(), 0);

        // Nested folders: create a child, move a grandchild, refuse cycles and
        // promote children when the parent is deleted.
        let child = core.create_folder_in("2026", Some(&folder.id)).unwrap();
        assert_eq!(child.parent_id.as_deref(), Some(folder.id.as_str()));
        let grandchild = core.create_folder("Q4").unwrap();
        core.move_folder(&grandchild.id, Some(&child.id)).unwrap();
        assert_eq!(
            core.list_folders()
                .unwrap()
                .into_iter()
                .find(|f| f.id == grandchild.id)
                .unwrap()
                .parent_id
                .as_deref(),
            Some(child.id.as_str())
        );
        assert!(core.move_folder(&folder.id, Some(&grandchild.id)).is_err());
        assert!(core.move_folder(&folder.id, Some(&folder.id)).is_err());
        assert!(core
            .create_folder_in("Orphan", Some("missing-parent"))
            .is_err());
        assert!(core.move_folder("missing-folder", None).is_err());

        core.move_folder(&grandchild.id, None).unwrap();
        assert_eq!(
            core.list_folders()
                .unwrap()
                .into_iter()
                .find(|f| f.id == grandchild.id)
                .unwrap()
                .parent_id,
            None
        );
        core.move_folder(&grandchild.id, Some(&child.id)).unwrap();

        // Deleting a folder keeps its pages and promotes child folders.
        core.delete_folder(&folder.id).unwrap();
        assert_eq!(core.get_document(&doc.id).unwrap().folder_id, None);
        let remaining = core.list_folders().unwrap();
        assert_eq!(remaining.len(), 2);
        assert_eq!(
            remaining
                .iter()
                .find(|f| f.id == child.id)
                .unwrap()
                .parent_id,
            None
        );
        assert_eq!(
            remaining
                .iter()
                .find(|f| f.id == grandchild.id)
                .unwrap()
                .parent_id
                .as_deref(),
            Some(child.id.as_str())
        );
    }

    #[test]
    fn search_tags_and_meta() {
        let (_dir, core) = unlocked();
        let doc = core.create_document("Searchable").unwrap();
        core.set_setting("theme", "dark").unwrap();
        assert_eq!(core.get_setting("theme").unwrap().as_deref(), Some("dark"));

        core.upsert_block(
            "tags-1",
            &doc.id,
            "tags",
            serde_json::json!({ "tags": ["alpha", "beta"] }),
            2.0,
        )
        .unwrap();
        let tags = core.get_all_tags().unwrap();
        let row = tags.iter().find(|t| t.doc_id == doc.id).expect("tag row");
        assert!(row.tags.iter().any(|t| t == "alpha"));

        assert!(core
            .get_page_list()
            .unwrap()
            .iter()
            .any(|p| p.title == "Searchable"));
    }

    #[test]
    fn files_attachments_and_key_file() {
        let (dir, core) = unlocked();

        let export = core.export_file("note.md", b"# hi").unwrap();
        assert!(Path::new(&export).exists());
        assert_eq!(core.read_file(&export).unwrap(), "# hi");

        let attachment = core.save_attachment("doc-1", "photo.png", b"png").unwrap();
        assert!(Path::new(&attachment).exists());
        // Second write with the same name must not clobber the first.
        let attachment2 = core.save_attachment("doc-1", "photo.png", b"png2").unwrap();
        assert_ne!(attachment, attachment2);

        let backup = core.backup_vault().unwrap();
        assert!(Path::new(&backup).exists());

        core.store_vault_key(b"encrypted-seed").unwrap();
        assert_eq!(core.load_vault_key().unwrap(), b"encrypted-seed");
        assert!(dir.path().join("vault.key").exists());
    }

    #[test]
    fn attachment_lifecycle_cleanup_quota_and_safe_ids() {
        let (dir, core) = unlocked();
        let doc = core.create_document("Attachments").unwrap();
        let path = core
            .save_attachment(&doc.id, "report.txt", b"hello")
            .unwrap();
        assert!(Path::new(&path).exists());

        // Doc ids are used as directory names: traversal and separators fail.
        for bad in ["", ".", "..", "../escape", "a/b", "a\\b"] {
            assert!(
                core.save_attachment(bad, "x.txt", b"x").is_err(),
                "unsafe id accepted: {bad:?}"
            );
        }

        // Total attachment storage is bounded (raw limit, then default).
        assert!(core
            .save_attachment_limited(&doc.id, "part-a.txt", b"12345", 8)
            .is_err());
        assert!(core
            .save_attachment_limited(&doc.id, "part-a.txt", b"123", 8)
            .is_ok());
        assert!(core
            .save_attachment_limited(&doc.id, "part-b.txt", b"12345", 8)
            .is_err());

        // Archiving for trash keeps attachments; permanent delete removes them.
        core.archive_document(&doc.id).unwrap();
        assert!(Path::new(&path).exists());
        core.delete_document(&doc.id).unwrap();
        assert!(!Path::new(&path).exists());
        assert!(!dir.path().join("attachments").join(&doc.id).exists());
    }

    #[test]
    fn sync_digest_diff_round_trip() {
        let (_dir, core) = unlocked();
        let doc = core.create_document("Synced").unwrap();

        let digest: serde_json::Value = serde_json::from_str(&core.sync_digest().unwrap()).unwrap();
        assert_eq!(digest["kind"], "digest");
        assert_eq!(digest["docs"][0]["id"], doc.id);

        let index: Vec<DocIndexEntry> = serde_json::from_value(digest["docs"].clone()).unwrap();
        assert!(core_db::diff_doc_index(&index, &index).is_empty());

        let snapshot: serde_json::Value = serde_json::from_str(
            &core
                .sync_snapshot_for(std::slice::from_ref(&doc.id))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(snapshot["kind"], "snapshot");
        assert_eq!(snapshot["docs"][0]["id"], doc.id);
        assert!(!snapshot["blocks"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn lock_stops_access() {
        let (_dir, core) = unlocked();
        let doc = core.create_document("Doc").unwrap();
        core.lock_vault().await.unwrap();
        assert!(matches!(
            core.get_document(&doc.id),
            Err(CoreError::VaultLocked)
        ));
        // Unlocking again restores access (same key).
        core.unlock_vault(&[7u8; 32]).unwrap();
        assert_eq!(core.get_document(&doc.id).unwrap().title, "Doc");
    }

    #[tokio::test]
    async fn password_vault_flow() {
        let dir = tempfile::tempdir().unwrap();
        let core = EnclaveCore::new(dir.path());
        let mnemonic = core.create_vault("s3cret-password").unwrap();
        assert_eq!(mnemonic.split(' ').count(), 12);
        assert!(dir.path().join("enclave.db").exists());
        assert!(dir.path().join("vault.key").exists());

        let doc = core.create_document("Note").unwrap();
        core.lock_vault().await.unwrap();
        assert!(matches!(core.list_documents(), Err(CoreError::VaultLocked)));
        assert!(core.unlock_with_password("wrong").is_err());

        core.unlock_with_password("s3cret-password").unwrap();
        assert_eq!(core.get_document(&doc.id).unwrap().title, "Note");
    }

    #[tokio::test]
    async fn mnemonic_unlock_then_password_setup() {
        let dir = tempfile::tempdir().unwrap();
        let core = EnclaveCore::new(dir.path());
        let mnemonic = core.create_vault("first-password").unwrap();
        core.lock_vault().await.unwrap();

        // Seed-phrase unlock, then opt into a new password (VaultGuard flow).
        core.unlock_with_mnemonic(&mnemonic.to_uppercase()).unwrap();
        core.set_vault_password(&mnemonic, "second-password")
            .unwrap();
        core.lock_vault().await.unwrap();

        assert!(core.unlock_with_password("first-password").is_err());
        core.unlock_with_password("second-password").unwrap();
        assert!(core.is_vault_initialized());
    }

    #[test]
    fn error_messages_match_existing_contract() {
        assert_eq!(CoreError::VaultLocked.to_string(), "Vault is locked");
        assert_eq!(
            CoreError::VaultAlreadyExists.to_string(),
            "Vault already exists"
        );
        assert_eq!(
            CoreError::InvalidInput("No password set".into()).to_string(),
            "No password set"
        );
    }

    // ── Widget projection (#122) ────────────────────────────────────────────

    fn sample_doc_json() -> serde_json::Value {
        serde_json::json!({
            "type": "doc",
            "content": [
                { "type": "paragraph", "content": [
                    { "type": "text", "text": "Intro line" },
                    { "type": "hardBreak" },
                    { "type": "text", "text": "continued" }
                ]},
                { "type": "taskList", "content": [
                    { "type": "taskItem", "attrs": { "checked": false }, "content": [
                        { "type": "paragraph", "content": [ { "type": "text", "text": "milk" } ] }
                    ]},
                    { "type": "taskItem", "attrs": { "checked": true }, "content": [
                        { "type": "paragraph", "content": [ { "type": "text", "text": "bread" } ] }
                    ]}
                ]}
            ]
        })
    }

    fn widget_source(
        widget: Option<&str>,
        tags: Option<&str>,
        doc: Option<&str>,
    ) -> core_db::WidgetSource {
        core_db::WidgetSource {
            document: Document {
                id: "doc-1".into(),
                title: "Groceries".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-02T00:00:00Z".into(),
                is_favorite: true,
                is_archived: false,
                rev: 1,
                deleted_at: None,
                folder_id: None,
            },
            widget_json: widget.map(str::to_string),
            tags_json: tags.map(str::to_string),
            doc_json: doc.map(str::to_string),
        }
    }

    #[test]
    fn widget_projection_extracts_body_checklist_and_labels() {
        let notes = project_widget_notes(vec![widget_source(
            Some(r#"{"enabled":true}"#),
            Some(r#"{"tags":["home","","errands"]}"#),
            Some(&sample_doc_json().to_string()),
        )]);
        assert_eq!(notes.len(), 1);
        let note = &notes[0];
        assert_eq!(note.text, "Intro line\ncontinued");
        assert_eq!(note.labels, vec!["home", "errands"]);
        assert_eq!(
            note.checklist,
            vec![
                ChecklistRow {
                    text: "milk".into(),
                    checked: false
                },
                ChecklistRow {
                    text: "bread".into(),
                    checked: true
                },
            ]
        );
        assert!(note.is_favorite);
    }

    #[test]
    fn widget_projection_skips_unshared_and_malformed_notes() {
        assert!(project_widget_notes(vec![widget_source(None, None, None)]).is_empty());
        assert!(project_widget_notes(vec![widget_source(
            Some(r#"{"enabled":false}"#),
            None,
            None
        )])
        .is_empty());
        assert!(project_widget_notes(vec![widget_source(Some("junk"), None, None)]).is_empty());

        // Shared but empty document: still a note, with empty fields.
        let notes =
            project_widget_notes(vec![widget_source(Some(r#"{"enabled":true}"#), None, None)]);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].text.is_empty());
        assert!(notes[0].checklist.is_empty());
        assert!(notes[0].labels.is_empty());
    }

    #[test]
    fn widget_notes_and_toggle_work_through_a_vault() {
        let (_dir, core) = unlocked();
        let doc = core.create_document("Groceries").unwrap();
        core.upsert_block(
            &format!("{}-content", doc.id),
            &doc.id,
            "doc",
            sample_doc_json(),
            0.0,
        )
        .unwrap();
        core.upsert_block(
            &format!("{}-tags", doc.id),
            &doc.id,
            "tags",
            serde_json::json!({ "tags": ["home"] }),
            2.0,
        )
        .unwrap();
        core.upsert_block(
            &format!("{}-widget", doc.id),
            &doc.id,
            "widget",
            serde_json::json!({ "enabled": true }),
            4.0,
        )
        .unwrap();

        // A second, unshared note must not appear.
        core.create_document("Private").unwrap();

        let notes = core.widget_notes().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].title, "Groceries");
        assert!(notes[0].checklist[1].checked);

        core.toggle_checklist_item(&doc.id, 1).unwrap();
        let notes = core.widget_notes().unwrap();
        assert!(!notes[0].checklist[1].checked);

        // Out-of-range and checklist-less documents are rejected, not ignored.
        assert!(matches!(
            core.toggle_checklist_item(&doc.id, 9),
            Err(CoreError::InvalidInput(_))
        ));
        let plain = core.create_document("No checklist").unwrap();
        assert!(matches!(
            core.toggle_checklist_item(&plain.id, 0),
            Err(CoreError::InvalidInput(_))
        ));
    }

    #[test]
    fn widget_notes_reject_a_locked_vault() {
        let dir = tempfile::tempdir().unwrap();
        let core = EnclaveCore::new(dir.path());
        assert!(matches!(core.widget_notes(), Err(CoreError::VaultLocked)));
        assert!(matches!(
            core.toggle_checklist_item("x", 0),
            Err(CoreError::VaultLocked)
        ));
    }

    #[tokio::test]
    async fn restore_replaces_the_vault_after_re_authentication() {
        let dir = tempfile::tempdir().unwrap();
        let core = EnclaveCore::new(dir.path());
        core.create_vault("correct horse").unwrap();
        let kept = core.create_document("Kept").unwrap();

        let backup = std::fs::read(core.backup_vault().unwrap()).unwrap();
        core.create_document("Discarded").unwrap();

        core.restore_vault("correct horse", &backup).await.unwrap();
        assert!(!core.is_unlocked(), "a restore ends locked");

        core.unlock_with_password("correct horse").unwrap();
        let docs = core.list_documents().unwrap();
        assert!(
            docs.iter().any(|d| d.id == kept.id),
            "the backed-up document is present"
        );
        assert!(
            !docs.iter().any(|d| d.title == "Discarded"),
            "post-backup data is gone"
        );
    }

    #[tokio::test]
    async fn restore_refuses_a_wrong_secret_or_empty_backup() {
        let dir = tempfile::tempdir().unwrap();
        let core = EnclaveCore::new(dir.path());
        let mnemonic = core.create_vault("correct horse").unwrap();
        let backup = std::fs::read(core.backup_vault().unwrap()).unwrap();

        assert!(core.restore_vault("wrong secret", &backup).await.is_err());
        assert!(core.restore_vault("correct horse", &[]).await.is_err());
        // A refused restore must leave the live vault untouched and unlocked.
        assert!(core.is_unlocked());
        assert!(core.list_documents().is_ok());

        // The recovery phrase is accepted in place of the password.
        core.restore_vault(mnemonic.trim(), &backup).await.unwrap();
        assert!(!core.is_unlocked());
    }
    #[tokio::test]
    async fn self_contained_backup_restores_on_a_fresh_install_with_the_password() {
        let source_dir = tempfile::tempdir().unwrap();
        let source = EnclaveCore::new(source_dir.path());
        let mnemonic = source.create_vault("correct horse").unwrap();
        let kept = source.create_document("Kept").unwrap();
        let backup_path = source.backup_vault().unwrap();
        assert!(
            backup_path.ends_with(".enclave"),
            "backup names carry the container extension: {backup_path}"
        );
        let backup = std::fs::read(&backup_path).unwrap();
        assert!(backup.starts_with(b"ENCLAVEBK3\n"), "container magic");
        // Sanity: a container is not a raw SQLCipher file.
        assert!(!backup.starts_with(b"SQLite format 3\0"));

        // Fresh install: there is no vault.key yet; the container's key file
        // must make the password restore and log in immediately.
        let fresh_dir = tempfile::tempdir().unwrap();
        let fresh = EnclaveCore::new(fresh_dir.path());
        fresh.restore_vault("correct horse", &backup).await.unwrap();
        assert!(!fresh.is_unlocked(), "a restore ends locked");
        fresh.unlock_with_password("correct horse").unwrap();
        let docs = fresh.list_documents().unwrap();
        assert!(
            docs.iter().any(|d| d.id == kept.id),
            "backed-up page is present"
        );

        // A wrong password is refused on another fresh install and leaves no vault.
        let wrong_dir = tempfile::tempdir().unwrap();
        let wrong = EnclaveCore::new(wrong_dir.path());
        assert!(wrong.restore_vault("wrong secret", &backup).await.is_err());
        assert!(!wrong.is_unlocked());
        assert!(!wrong_dir.path().join("vault.key").exists());

        // Tampering with the bundled key file fails closed.
        let mut tampered = backup.clone();
        let key_len = u32::from_le_bytes([
            tampered[BACKUP_MAGIC.len()],
            tampered[BACKUP_MAGIC.len() + 1],
            tampered[BACKUP_MAGIC.len() + 2],
            tampered[BACKUP_MAGIC.len() + 3],
        ]) as usize;
        assert!(key_len > 0);
        let key_start = BACKUP_PREFIX_LEN;
        tampered[key_start] ^= 0xFF;
        let tamper_dir = tempfile::tempdir().unwrap();
        let tamper = EnclaveCore::new(tamper_dir.path());
        assert!(tamper
            .restore_vault("correct horse", &tampered)
            .await
            .is_err());

        // Mixing vault A's key file with vault B's database fails validation.
        let other_dir = tempfile::tempdir().unwrap();
        let other = EnclaveCore::new(other_dir.path());
        let other_mnemonic = other.create_vault("other password").unwrap();
        let other_db = {
            let other_backup_path = other.backup_vault().unwrap();
            let bytes = std::fs::read(&other_backup_path).unwrap();
            parse_backup(&bytes).unwrap().db_bytes.to_vec()
        };
        let source_parsed = parse_backup(&backup).unwrap();
        let mixed = encode_backup(
            source_parsed.key_blob.unwrap(),
            &other_db,
            source_parsed.attachment_pack.unwrap(),
        );
        let mixed_dir = tempfile::tempdir().unwrap();
        let mixed_core = EnclaveCore::new(mixed_dir.path());
        let mixed_err = mixed_core
            .restore_vault("correct horse", &mixed)
            .await
            .unwrap_err();
        assert!(matches!(mixed_err, CoreError::InvalidInput(_)));

        // A legacy DB-only backup still restores with the recovery phrase.
        let legacy_db = parse_backup(&backup).unwrap().db_bytes.to_vec();
        let legacy_dir = tempfile::tempdir().unwrap();
        let legacy = EnclaveCore::new(legacy_dir.path());
        legacy
            .restore_vault(mnemonic.trim(), &legacy_db)
            .await
            .unwrap();
        legacy.unlock_with_mnemonic(mnemonic.trim()).unwrap();
        assert!(legacy
            .list_documents()
            .unwrap()
            .iter()
            .any(|d| d.id == kept.id));
        assert!(
            !legacy_dir.path().join("vault.key").exists(),
            "a legacy DB-only restore does not invent a key file"
        );

        // Password restore of a legacy DB-only backup still works on the
        // install that already has the matching key file (the desktop flow).
        source
            .restore_vault("correct horse", &legacy_db)
            .await
            .unwrap();
        source.unlock_with_password("correct horse").unwrap();
        let _ = other_mnemonic;
    }

    #[tokio::test]
    async fn v3_backup_carries_encrypted_attachments_through_restore() {
        let source_dir = tempfile::tempdir().unwrap();
        let source = EnclaveCore::new(source_dir.path());
        source.create_vault("correct horse").unwrap();
        let doc = source.create_document("With file").unwrap();
        let saved = source
            .save_attachment(&doc.id, "secret.txt", b"top secret attachment bytes")
            .unwrap();
        assert!(Path::new(&saved).exists());

        let backup = std::fs::read(source.backup_vault().unwrap()).unwrap();
        assert!(backup.starts_with(b"ENCLAVEBK3\n"), "v3 container magic");
        assert!(
            !backup
                .windows(b"top secret attachment bytes".len())
                .any(|window| window == b"top secret attachment bytes"),
            "attachment bytes are encrypted in the backup"
        );
        assert!(
            !backup
                .windows(b"secret.txt".len())
                .any(|window| window == b"secret.txt"),
            "attachment names are encrypted in the backup"
        );
        assert!(parse_backup(&backup).unwrap().attachment_pack.is_some());

        let fresh_dir = tempfile::tempdir().unwrap();
        let fresh = EnclaveCore::new(fresh_dir.path());
        fresh.restore_vault("correct horse", &backup).await.unwrap();
        fresh.unlock_with_password("correct horse").unwrap();
        let restored = fresh_dir.path().join("attachments").join(&doc.id);
        assert_eq!(
            std::fs::read(restored.join("secret.txt")).unwrap(),
            b"top secret attachment bytes"
        );

        // Tampering with the encrypted pack fails closed before any swap.
        let mut tampered = backup.clone();
        *tampered.last_mut().unwrap() ^= 0xff;
        let error = fresh
            .restore_vault("correct horse", &tampered)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("could not be decrypted"));
        assert!(
            fresh.is_unlocked(),
            "a refused restore leaves the live vault"
        );
        assert!(fresh.list_documents().is_ok());

        // Restoring a v3 backup with no attachments clears stale files.
        let empty_dir = tempfile::tempdir().unwrap();
        let empty = EnclaveCore::new(empty_dir.path());
        empty.create_vault("empty vault").unwrap();
        let empty_backup = std::fs::read(empty.backup_vault().unwrap()).unwrap();
        fresh
            .restore_vault("empty vault", &empty_backup)
            .await
            .unwrap();
        assert!(!restored.exists(), "stale attachment folders are replaced");
    }

    #[test]
    fn backup_container_parsing_is_strict() {
        assert!(parse_backup(&[]).is_err());
        assert!(parse_backup(b"ENCLAVEBK2\n").is_err());
        assert!(parse_backup(b"ENCLAVEBK2\n\x05\x00\x00\x00abc").is_err());
        assert!(parse_backup(b"ENCLAVEBK2\n\x00\x00\x00\x00").is_err());
        assert!(parse_backup(b"ENCLAVEBK3\n").is_err());
        assert!(parse_backup(b"ENCLAVEBK3\n\x03\x00\x00\x00key").is_err());
        // A v2 container still parses, with no attachment pack.
        let mut v2 = Vec::new();
        v2.extend_from_slice(b"ENCLAVEBK2\n");
        v2.extend_from_slice(&3u32.to_le_bytes());
        v2.extend_from_slice(b"key");
        v2.extend_from_slice(b"db");
        let old = parse_backup(&v2).unwrap();
        assert_eq!(old.key_blob, Some(b"key".as_slice()));
        assert_eq!(old.db_bytes, b"db");
        assert!(old.attachment_pack.is_none());

        let pack = vec![0u8; 44];
        let ok = encode_backup(b"key", b"db", &pack);
        let parsed = parse_backup(&ok).unwrap();
        assert_eq!(parsed.key_blob, Some(b"key".as_slice()));
        assert_eq!(parsed.db_bytes, b"db");
        assert_eq!(parsed.attachment_pack, Some(pack.as_slice()));
        let mut trailing = ok.clone();
        trailing.push(0);
        assert!(parse_backup(&trailing).is_err());
        // Legacy DB-only files pass through unchanged.
        let legacy = parse_backup(b"legacy encrypted database").unwrap();
        assert!(legacy.key_blob.is_none());
        assert!(legacy.attachment_pack.is_none());
        assert_eq!(legacy.db_bytes, b"legacy encrypted database");
    }
}
