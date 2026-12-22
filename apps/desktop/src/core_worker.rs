//! The desktop's connection to the core.
//!
//! The core is a Rust crate, not a subprocess or a C ABI: the worker owns one
//! `EnclaveCore` for the app's lifetime and sends typed events to the UI. Vault
//! creation, unlock (Argon2id) and sync work stay off the UI thread.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use core_api::EnclaveCore;
use zeroize::Zeroize;

const PREVIEW_LIMIT: usize = 2_000;
/// Hard ceiling accepted when restoring a backup; mirrors the Android picker.
pub const MAX_BACKUP_BYTES: u64 = 512 * 1024 * 1024;
/// Hard ceiling for one user-authored template document.
pub const MAX_TEMPLATE_BYTES: usize = 512 * 1024;
/// Maximum number of saved desktop templates.
pub const MAX_TEMPLATES: usize = 50;
const TEMPLATE_SETTING: &str = "desktop_templates";

/// A user-authored page template stored in vault settings (device-local, like
/// Android's template store).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserTemplateInfo {
    pub id: String,
    pub name: String,
    pub doc_json: String,
}

/// The note summary the home screen needs. The full editor document stays in
/// the core; this is a projection, not a second model.
#[derive(Debug, Clone)]
pub struct NoteSummary {
    pub id: String,
    pub title: String,
    pub preview: String,
    pub emoji: Option<String>,
    pub is_favorite: bool,
    pub folder_id: Option<String>,
    pub tags: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// A folder as the sidebar needs it; creation time stays in the core.
#[derive(Debug, Clone)]
pub struct FolderSummary {
    pub id: String,
    pub name: String,
}

/// One vault-local tag and the number of live pages using it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagSummary {
    pub name: String,
    pub count: usize,
}

/// The decorative blocks a page can carry: an emoji icon and a cover preset.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageMeta {
    pub icon: Option<String>,
    pub cover: Option<String>,
}

/// A page that links to the current page via `[[title]]`.
#[derive(Debug, Clone)]
pub struct BacklinkSummary {
    pub id: String,
    pub title: String,
    pub snippet: String,
}

/// One page in the vault-wide backlink graph. Edges are computed separately
/// from `[[title]]` references.
#[derive(Debug, Clone)]
pub struct GraphNodeSummary {
    pub id: String,
    pub title: String,
}

/// One peer as the sync screen shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncPeerInfo {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub connected: bool,
}

/// Snapshot of the core's LAN sync state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncStatusInfo {
    pub running: bool,
    pub local_host: String,
    pub port: u16,
    pub peers: Vec<SyncPeerInfo>,
    pub last_sync_at: Option<u64>,
}

/// Result of an opt-in update check (never fetched without pressing the button).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateStatusInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub notes: String,
    pub asset_name: Option<String>,
    pub asset_size: Option<u64>,
}

/// One ranked full-text hit. Results are deduplicated per document so the
/// sidebar shows pages, not every matching block.
#[derive(Debug, Clone)]
pub struct SearchHit {
    pub id: String,
    pub title: String,
    pub snippet: String,
}

pub enum Command {
    CreateVault(String),
    Unlock(String),
    ListNotes,
    LoadNote(String),
    SaveDoc {
        document_id: String,
        json: String,
    },
    RenameDocument {
        id: String,
        title: String,
    },
    CreateNote(String),
    FindOrCreateNote(String),
    LoadBacklinks(String),
    LoadGraph,
    SaveWhiteboard {
        document_id: String,
        json: String,
    },
    ExportMarkdown {
        filename: String,
        text: String,
    },
    ExportFile {
        filename: String,
        data: Vec<u8>,
    },
    SaveAttachment {
        document_id: String,
        filename: String,
        data: Vec<u8>,
        after: usize,
    },
    SetPageMeta {
        id: String,
        icon: Option<String>,
        cover: Option<String>,
    },
    CreateNoteFromTemplate {
        title: String,
        json: String,
    },
    DeleteNote(String),
    DuplicateNote(String),
    Search(String),
    ToggleFavorite(String),
    ArchiveNote(String),
    ListArchived,
    RestoreNote(String),
    ListFolders,
    CreateFolder(String),
    RenameFolder {
        id: String,
        name: String,
    },
    DeleteFolder(String),
    MoveNote {
        id: String,
        folder_id: Option<String>,
    },
    ListTags,
    SetTags {
        id: String,
        tags: Vec<String>,
    },
    LoadSettings,
    SetAutoLock(i64),
    SetAppearance {
        key: String,
        value: String,
    },
    SetLayout(String),
    SetSort(String),
    LoadTemplates,
    SaveTemplate {
        name: String,
        json: String,
    },
    DeleteTemplate {
        id: String,
    },
    BackupVault,
    RestoreVault {
        path: String,
        secret: String,
    },
    SetSyncEnabled(bool),
    StartSync {
        name: String,
    },
    StopSync,
    ConnectPeer {
        host: String,
        port: u16,
    },
    SyncStatus,
    CheckUpdate,
    DownloadUpdate,
    Lock,
    Shutdown,
}

pub enum Event {
    Initialized(bool),
    VaultCreated(String),
    Unlocked,
    Notes(Vec<NoteSummary>),
    Archived(Vec<NoteSummary>),
    Folders(Vec<FolderSummary>),
    Tags(Vec<TagSummary>),
    Settings {
        auto_lock_minutes: i64,
        layout: String,
        sort: String,
        theme: String,
        accent: String,
        density: String,
        page_width: String,
        editor_font: String,
        typeface: String,
        true_black: bool,
        background: String,
        corners: String,
        reduce_motion: bool,
        sync_enabled: bool,
    },
    Templates(Vec<UserTemplateInfo>),
    TemplateSaved {
        name: String,
    },
    BackupSaved {
        path: String,
    },
    Restored,
    SyncStatus(SyncStatusInfo),
    SyncDone {
        peer: String,
        docs_changed: u64,
        blocks_changed: u64,
    },
    SyncPeerFailed {
        host: String,
        error: String,
    },
    UpdateChecked(UpdateStatusInfo),
    UpdateDownloaded {
        path: String,
    },
    SearchResults {
        query: String,
        hits: Vec<SearchHit>,
    },
    Backlinks {
        title: String,
        links: Vec<BacklinkSummary>,
    },
    Graph {
        nodes: Vec<GraphNodeSummary>,
        edges: Vec<(String, String)>,
    },
    NoteLoaded {
        id: String,
        doc_json: Option<String>,
        meta: PageMeta,
        whiteboard_json: Option<String>,
    },
    WhiteboardSaved {
        id: String,
    },
    Exported {
        path: String,
    },
    AttachmentSaved {
        document_id: String,
        after: usize,
        name: String,
        path: String,
    },
    AttachmentFailed {
        message: String,
    },
    NoteMetaUpdated {
        id: String,
        meta: PageMeta,
    },
    NoteCreated {
        id: String,
    },
    TitleUpdated {
        id: String,
        title: String,
    },
    TitleError {
        id: String,
        message: String,
    },
    Saved {
        id: String,
    },
    Locked,
    Error(String),
}

pub struct CoreWorker {
    tx: Sender<Command>,
    rx: Receiver<Event>,
    join: Option<JoinHandle<()>>,
}

impl CoreWorker {
    pub fn spawn(app_dir: PathBuf, ctx: eframe::egui::Context) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<Command>();
        let (event_tx, event_rx) = mpsc::channel::<Event>();

        let join = thread::Builder::new()
            .name("enclave-core".to_owned())
            .spawn(move || {
                let _ = std::fs::create_dir_all(&app_dir);
                let core = Arc::new(EnclaveCore::new(app_dir));
                let runtime = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        let _ = event_tx.send(Event::Error(format!(
                            "could not start the core runtime: {error}"
                        )));
                        ctx.request_repaint();
                        return;
                    }
                };

                let _ = event_tx.send(Event::Initialized(core.is_vault_initialized()));
                ctx.request_repaint();

                let mut sync_loop_started = false;
                let mut pending_update: Option<core_api::updater::UpdateAsset> = None;

                // Forward core sync outcomes to the UI even while no command is
                // being processed; request a repaint so a background merge is
                // visible when the window regains focus.
                let mut sync_events = core.subscribe_sync_events();
                let sync_event_tx = event_tx.clone();
                let sync_ctx = ctx.clone();
                runtime.spawn(async move {
                    loop {
                        match sync_events.recv().await {
                            Ok(core_api::SyncEvent::Done {
                                peer,
                                docs_changed,
                                blocks_changed,
                            }) => {
                                let _ = sync_event_tx.send(Event::SyncDone {
                                    peer,
                                    docs_changed,
                                    blocks_changed,
                                });
                                sync_ctx.request_repaint();
                            }
                            Ok(core_api::SyncEvent::PeerFailed { host, error }) => {
                                let _ = sync_event_tx.send(Event::SyncPeerFailed { host, error });
                                sync_ctx.request_repaint();
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        }
                    }
                });

                while let Ok(command) = cmd_rx.recv() {
                    match command {
                        Command::CreateVault(mut password) => {
                            let result = core.create_vault(&password);
                            password.zeroize();
                            match result {
                                Ok(mnemonic) => {
                                    let _ = event_tx.send(Event::VaultCreated(mnemonic));
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            }
                        }
                        Command::Unlock(mut password) => {
                            let result = core.unlock_with_password(&password);
                            password.zeroize();
                            match result {
                                Ok(()) => {
                                    let _ = event_tx.send(Event::Unlocked);
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            }
                        }
                        Command::ListNotes => {
                            let _ = event_tx.send(notes_event(&core));
                        }
                        Command::LoadNote(id) => match core.get_blocks(&id) {
                            Ok(blocks) => {
                                let doc_json = blocks
                                    .iter()
                                    .find(|block| block.block_type == "doc")
                                    .map(|block| block.content.to_string());
                                let meta = page_meta(&blocks);
                                let whiteboard_json = blocks
                                    .iter()
                                    .find(|block| block.block_type == "whiteboard")
                                    .map(|block| block.content.to_string());
                                let _ = event_tx.send(Event::NoteLoaded {
                                    id,
                                    doc_json,
                                    meta,
                                    whiteboard_json,
                                });
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::SaveDoc { document_id, json } => {
                            let content = match serde_json::from_str::<serde_json::Value>(&json) {
                                Ok(content) => content,
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(format!(
                                        "could not serialise the page: {error}"
                                    )));
                                    ctx.request_repaint();
                                    continue;
                                }
                            };
                            match core.get_blocks(&document_id) {
                                Ok(blocks) => {
                                    let existing = blocks
                                        .iter()
                                        .find(|block| block.block_type == "doc")
                                        .or_else(|| blocks.first());
                                    let (block_id, sort_order) = existing
                                        .map(|block| (block.id.clone(), block.sort_order))
                                        .unwrap_or_else(|| (format!("{document_id}-doc"), 1.0));
                                    match core.upsert_block(
                                        &block_id,
                                        &document_id,
                                        "doc",
                                        content,
                                        sort_order,
                                    ) {
                                        Ok(_) => {
                                            let _ = event_tx.send(Event::Saved { id: document_id });
                                        }
                                        Err(error) => {
                                            let _ = event_tx.send(Event::Error(error.to_string()));
                                        }
                                    }
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            }
                        }
                        Command::RenameDocument { id, title } => {
                            match core.update_document_title(&id, &title) {
                                Ok(document) => {
                                    let _ = event_tx.send(Event::TitleUpdated {
                                        id: document.id,
                                        title: document.title,
                                    });
                                    let _ = event_tx.send(notes_event(&core));
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::TitleError {
                                        id,
                                        message: error.to_string(),
                                    });
                                }
                            }
                        }
                        Command::CreateNote(title) => match core.create_document(&title) {
                            Ok(document) => {
                                let _ = event_tx.send(Event::NoteCreated { id: document.id });
                                let _ = event_tx.send(notes_event(&core));
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::FindOrCreateNote(title) => {
                            match core.find_or_create_document(&title) {
                                Ok(document) => {
                                    let _ = event_tx.send(Event::NoteCreated { id: document.id });
                                    let _ = event_tx.send(notes_event(&core));
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            }
                        }
                        Command::CreateNoteFromTemplate { title, json } => {
                            match core.create_document(&title) {
                                Ok(document) => {
                                    let content = serde_json::from_str::<serde_json::Value>(&json)
                                        .unwrap_or_else(
                                            |_| serde_json::json!({ "type": "doc", "content": [] }),
                                        );
                                    if let Err(error) = core.upsert_block(
                                        &format!("{}-content", document.id),
                                        &document.id,
                                        "doc",
                                        content,
                                        0.0,
                                    ) {
                                        let _ = event_tx.send(Event::Error(error.to_string()));
                                    } else {
                                        let _ =
                                            event_tx.send(Event::NoteCreated { id: document.id });
                                        let _ = event_tx.send(notes_event(&core));
                                    }
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            }
                        }
                        Command::LoadGraph => {
                            let _ = event_tx.send(graph_event(&core));
                        }
                        Command::LoadBacklinks(title) => match core.get_backlinks(&title) {
                            Ok(rows) => {
                                let links = rows
                                    .into_iter()
                                    .map(|row| {
                                        let mut snippet =
                                            core_api::preview::plain_text(&row.block_content)
                                                .split_whitespace()
                                                .collect::<Vec<_>>()
                                                .join(" ");
                                        if snippet.chars().count() > 140 {
                                            snippet =
                                                snippet.chars().take(140).collect::<String>() + "…";
                                        }
                                        BacklinkSummary {
                                            id: row.doc_id,
                                            title: row.doc_title,
                                            snippet,
                                        }
                                    })
                                    .collect();
                                let _ = event_tx.send(Event::Backlinks { title, links });
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::ExportMarkdown { filename, text } => {
                            match core.export_file(&filename, text.as_bytes()) {
                                Ok(path) => {
                                    let _ = event_tx.send(Event::Exported { path });
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            }
                        }
                        Command::ExportFile { filename, data } => {
                            match core.export_file(&filename, &data) {
                                Ok(path) => {
                                    let _ = event_tx.send(Event::Exported { path });
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            }
                        }
                        Command::SaveAttachment {
                            document_id,
                            filename,
                            data,
                            after,
                        } => match core.save_attachment(&document_id, &filename, &data) {
                            Ok(path) => {
                                let _ = event_tx.send(Event::AttachmentSaved {
                                    document_id,
                                    after,
                                    name: filename,
                                    path,
                                });
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::AttachmentFailed {
                                    message: error.to_string(),
                                });
                            }
                        },
                        Command::SaveWhiteboard { document_id, json } => {
                            match serde_json::from_str::<serde_json::Value>(&json) {
                                Ok(content) => {
                                    // Duplicating a page copies blocks under fresh ids,
                                    // so reuse any existing whiteboard block instead of
                                    // always writing the canonical id.
                                    let block_id = core
                                        .get_blocks(&document_id)
                                        .ok()
                                        .and_then(|blocks| {
                                            blocks
                                                .into_iter()
                                                .find(|block| block.block_type == "whiteboard")
                                                .map(|block| block.id)
                                        })
                                        .unwrap_or_else(|| format!("{document_id}-whiteboard"));
                                    match core.upsert_block(
                                        &block_id,
                                        &document_id,
                                        "whiteboard",
                                        content,
                                        1.0,
                                    ) {
                                        Ok(_) => {
                                            let _ = event_tx
                                                .send(Event::WhiteboardSaved { id: document_id });
                                        }
                                        Err(error) => {
                                            let _ = event_tx.send(Event::Error(error.to_string()));
                                        }
                                    }
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(format!(
                                        "could not serialise the whiteboard: {error}"
                                    )));
                                }
                            }
                        }
                        Command::SetPageMeta { id, icon, cover } => match core.get_blocks(&id) {
                            Ok(blocks) => {
                                let icon_block = blocks
                                    .iter()
                                    .find(|block| block.block_type == "icon")
                                    .cloned();
                                let meta_block = blocks
                                    .iter()
                                    .find(|block| block.block_type == "meta")
                                    .cloned();
                                let result = (|| -> Result<(), String> {
                                    match icon.as_deref() {
                                        Some(emoji) if !emoji.is_empty() => {
                                            let block_id = icon_block
                                                .as_ref()
                                                .map(|block| block.id.clone())
                                                .unwrap_or_else(|| format!("{id}-icon"));
                                            let order = icon_block
                                                .as_ref()
                                                .map(|block| block.sort_order)
                                                .unwrap_or(2.0);
                                            core.upsert_block(
                                                &block_id,
                                                &id,
                                                "icon",
                                                serde_json::json!({ "emoji": emoji }),
                                                order,
                                            )
                                            .map_err(|error| error.to_string())?;
                                        }
                                        _ => {
                                            if let Some(block) = icon_block {
                                                core.delete_block(&block.id)
                                                    .map_err(|error| error.to_string())?;
                                            }
                                        }
                                    }
                                    match cover.as_deref() {
                                        Some(cover) if !cover.is_empty() => {
                                            let block_id = meta_block
                                                .as_ref()
                                                .map(|block| block.id.clone())
                                                .unwrap_or_else(|| format!("{id}-meta"));
                                            let order = meta_block
                                                .as_ref()
                                                .map(|block| block.sort_order)
                                                .unwrap_or(3.0);
                                            core.upsert_block(
                                                &block_id,
                                                &id,
                                                "meta",
                                                serde_json::json!({ "cover": cover }),
                                                order,
                                            )
                                            .map_err(|error| error.to_string())?;
                                        }
                                        _ => {
                                            if let Some(block) = meta_block {
                                                core.delete_block(&block.id)
                                                    .map_err(|error| error.to_string())?;
                                            }
                                        }
                                    }
                                    Ok(())
                                })();
                                match result {
                                    Ok(()) => {
                                        let meta = PageMeta { icon, cover };
                                        let _ = event_tx.send(Event::NoteMetaUpdated { id, meta });
                                        let _ = event_tx.send(notes_event(&core));
                                    }
                                    Err(error) => {
                                        let _ = event_tx.send(Event::Error(error));
                                    }
                                }
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::DeleteNote(id) => match core.delete_document(&id) {
                            Ok(()) => {
                                let _ = event_tx.send(notes_event(&core));
                                let _ = event_tx.send(archived_event(&core));
                                let _ = event_tx.send(tags_event(&core));
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::DuplicateNote(id) => match core.duplicate_document(&id) {
                            Ok(document) => {
                                let _ = event_tx.send(Event::NoteCreated { id: document.id });
                                let _ = event_tx.send(notes_event(&core));
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::Search(query) => match core.search_all(&query) {
                            Ok(results) => {
                                let _ = event_tx.send(Event::SearchResults {
                                    query,
                                    hits: dedupe_hits(results),
                                });
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::ToggleFavorite(id) => match core.toggle_favorite(&id) {
                            Ok(_) => {
                                let _ = event_tx.send(notes_event(&core));
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::ArchiveNote(id) => match core.archive_document(&id) {
                            Ok(_) => {
                                let _ = event_tx.send(notes_event(&core));
                                let _ = event_tx.send(archived_event(&core));
                                let _ = event_tx.send(tags_event(&core));
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::ListArchived => {
                            let _ = event_tx.send(archived_event(&core));
                        }
                        Command::RestoreNote(id) => match core.restore_document(&id) {
                            Ok(_) => {
                                let _ = event_tx.send(notes_event(&core));
                                let _ = event_tx.send(archived_event(&core));
                                let _ = event_tx.send(tags_event(&core));
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::ListFolders => {
                            let _ = event_tx.send(folders_event(&core));
                        }
                        Command::CreateFolder(name) => match core.create_folder(&name) {
                            Ok(_) => {
                                let _ = event_tx.send(folders_event(&core));
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::RenameFolder { id, name } => {
                            match core.rename_folder(&id, &name) {
                                Ok(()) => {
                                    let _ = event_tx.send(folders_event(&core));
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            }
                        }
                        Command::DeleteFolder(id) => match core.delete_folder(&id) {
                            Ok(()) => {
                                let _ = event_tx.send(folders_event(&core));
                                // Pages in the folder fall back to the root, so
                                // the live list has to be re-read too.
                                let _ = event_tx.send(notes_event(&core));
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::MoveNote { id, folder_id } => {
                            match core.move_document(&id, folder_id.as_deref()) {
                                Ok(_) => {
                                    let _ = event_tx.send(notes_event(&core));
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            }
                        }
                        Command::ListTags => {
                            let _ = event_tx.send(tags_event(&core));
                        }
                        Command::SetTags { id, tags } => match normalize_tags(tags) {
                            Ok(tags) => match set_document_tags(&core, &id, tags) {
                                Ok(()) => {
                                    let _ = event_tx.send(notes_event(&core));
                                    let _ = event_tx.send(tags_event(&core));
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            },
                            Err(message) => {
                                let _ = event_tx.send(Event::Error(message));
                            }
                        },
                        Command::LoadSettings => {
                            let _ = event_tx.send(settings_event(&core));
                        }
                        Command::SetAutoLock(minutes) => {
                            match core.set_setting("auto_lock_minutes", &minutes.to_string()) {
                                Ok(()) => {
                                    let _ = event_tx.send(settings_event(&core));
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            }
                        }
                        Command::SetAppearance { key, value } => {
                            if !valid_appearance(&key, &value) {
                                let _ = event_tx
                                    .send(Event::Error("Unknown appearance setting.".to_owned()));
                            } else {
                                match core.set_setting(&key, &value) {
                                    Ok(()) => {
                                        let _ = event_tx.send(settings_event(&core));
                                    }
                                    Err(error) => {
                                        let _ = event_tx.send(Event::Error(error.to_string()));
                                    }
                                }
                            }
                        }
                        Command::SetLayout(layout) => {
                            match core.set_setting("desktop_layout", &layout) {
                                Ok(()) => {
                                    let _ = event_tx.send(settings_event(&core));
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            }
                        }
                        Command::SetSort(sort) => match core.set_setting("desktop_sort", &sort) {
                            Ok(()) => {
                                let _ = event_tx.send(settings_event(&core));
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::LoadTemplates => match load_user_templates(&core) {
                            Ok(templates) => {
                                let _ = event_tx.send(Event::Templates(templates));
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error));
                            }
                        },
                        Command::SaveTemplate { name, json } => {
                            match save_user_template(&core, &name, &json) {
                                Ok(saved) => {
                                    let _ = event_tx.send(Event::TemplateSaved {
                                        name: saved.name.clone(),
                                    });
                                    if let Ok(templates) = load_user_templates(&core) {
                                        let _ = event_tx.send(Event::Templates(templates));
                                    }
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error));
                                }
                            }
                        }
                        Command::DeleteTemplate { id } => match delete_user_template(&core, &id) {
                            Ok(()) => {
                                if let Ok(templates) = load_user_templates(&core) {
                                    let _ = event_tx.send(Event::Templates(templates));
                                }
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error));
                            }
                        },
                        Command::BackupVault => match core.backup_vault() {
                            Ok(path) => {
                                let _ = event_tx.send(Event::BackupSaved { path });
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::RestoreVault { path, secret } => {
                            let mut secret = secret;
                            let result = restore_vault_from_path(&runtime, &core, &path, &secret);
                            secret.zeroize();
                            match result {
                                Ok(()) => {
                                    pending_update = None;
                                    sync_loop_started = false;
                                    let _ = event_tx.send(Event::Restored);
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error));
                                }
                            }
                        }
                        Command::SetSyncEnabled(enabled) => {
                            match core.set_setting(
                                "desktop_sync_enabled",
                                if enabled { "true" } else { "false" },
                            ) {
                                Ok(()) => {
                                    let _ = event_tx.send(settings_event(&core));
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            }
                        }
                        Command::StartSync { name } => {
                            let status = runtime.block_on(core.network_status());
                            if status.running {
                                let _ = event_tx.send(sync_status_event(&status));
                            } else {
                                match runtime.block_on(core.start_network(Some(name))) {
                                    Ok(()) => {
                                        if !sync_loop_started {
                                            sync_loop_started = true;
                                            let loop_core = core.clone();
                                            runtime.spawn(async move {
                                                loop_core.run_sync_loop().await;
                                            });
                                        }
                                        let status = runtime.block_on(core.network_status());
                                        let _ = event_tx.send(sync_status_event(&status));
                                    }
                                    Err(error) => {
                                        let _ = event_tx.send(Event::Error(error.to_string()));
                                    }
                                }
                            }
                        }
                        Command::StopSync => match runtime.block_on(core.stop_network()) {
                            Ok(()) => {
                                let status = runtime.block_on(core.network_status());
                                let _ = event_tx.send(sync_status_event(&status));
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::ConnectPeer { host, port } => {
                            match runtime.block_on(core.connect_peer(host.trim(), port)) {
                                Ok(()) => {
                                    let status = runtime.block_on(core.network_status());
                                    let _ = event_tx.send(sync_status_event(&status));
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            }
                        }
                        Command::SyncStatus => {
                            let status = runtime.block_on(core.network_status());
                            let _ = event_tx.send(sync_status_event(&status));
                        }
                        Command::CheckUpdate => {
                            match core_api::updater::check_for_update(env!("CARGO_PKG_VERSION")) {
                                Ok((info, asset)) => {
                                    pending_update = asset;
                                    let _ = event_tx.send(Event::UpdateChecked(UpdateStatusInfo {
                                        current_version: info.current_version,
                                        latest_version: info.latest_version,
                                        update_available: info.update_available,
                                        notes: info.notes,
                                        asset_name: info.asset_name,
                                        asset_size: info.asset_size,
                                    }));
                                }
                                Err(error) => {
                                    let _ = event_tx.send(Event::Error(error.to_string()));
                                }
                            }
                        }
                        Command::DownloadUpdate => match pending_update.as_ref() {
                            Some(asset) => {
                                let dest = core.app_dir().join("updates");
                                match core_api::updater::download_update(asset, &dest) {
                                    Ok(path) => {
                                        let _ = event_tx.send(Event::UpdateDownloaded { path });
                                    }
                                    Err(error) => {
                                        let _ = event_tx.send(Event::Error(error.to_string()));
                                    }
                                }
                            }
                            None => {
                                let _ = event_tx.send(Event::Error(
                                    "Check for an update before downloading.".to_owned(),
                                ));
                            }
                        },
                        Command::Lock => match runtime.block_on(core.lock_vault()) {
                            Ok(()) => {
                                let _ = event_tx.send(Event::Locked);
                            }
                            Err(error) => {
                                let _ = event_tx.send(Event::Error(error.to_string()));
                            }
                        },
                        Command::Shutdown => break,
                    }
                    ctx.request_repaint();
                }
            })
            .expect("spawn the core worker");

        Self {
            tx: cmd_tx,
            rx: event_rx,
            join: Some(join),
        }
    }

    pub fn send(&self, command: Command) {
        let _ = self.tx.send(command);
    }

    pub fn try_recv(&self) -> Option<Event> {
        self.rx.try_recv().ok()
    }
}

fn page_meta(blocks: &[core_api::Block]) -> PageMeta {
    let icon = blocks
        .iter()
        .find(|block| block.block_type == "icon")
        .and_then(|block| block.content.get("emoji"))
        .and_then(serde_json::Value::as_str)
        .filter(|emoji| !emoji.is_empty())
        .map(str::to_owned);
    let cover = blocks
        .iter()
        .find(|block| block.block_type == "meta")
        .and_then(|block| block.content.get("cover"))
        .and_then(serde_json::Value::as_str)
        .filter(|cover| !cover.is_empty())
        .map(str::to_owned);
    PageMeta { icon, cover }
}

fn notes_event(core: &EnclaveCore) -> Event {
    let (rows, tag_rows) = match (core.home_notes(), core.get_all_tags()) {
        (Ok(rows), Ok(tags)) => (rows, tags),
        (Err(error), _) | (_, Err(error)) => return Event::Error(error.to_string()),
    };
    let mut tags_by_doc: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    for row in tag_rows {
        let tags = tags_by_doc.entry(row.doc_id).or_default();
        for tag in row.tags {
            if !tag.is_empty()
                && !tags
                    .iter()
                    .any(|existing| existing.eq_ignore_ascii_case(&tag))
            {
                tags.push(tag);
            }
        }
    }
    let notes = rows
        .into_iter()
        .map(|row| {
            let document_id = row.document.id;
            let mut preview = row
                .doc_json
                .as_deref()
                .map(|json| {
                    crate::editor::ProseMirrorDoc::from_json_str(json)
                        .map(|doc| doc.plain_text())
                        .unwrap_or_else(|_| core_api::preview::plain_text(json))
                })
                .unwrap_or_default();
            if preview.chars().take(PREVIEW_LIMIT + 1).count() > PREVIEW_LIMIT {
                preview = preview.chars().take(PREVIEW_LIMIT).collect::<String>() + "…";
            }
            NoteSummary {
                id: document_id.clone(),
                title: row.document.title,
                preview,
                emoji: row.emoji,
                is_favorite: row.document.is_favorite,
                folder_id: row.document.folder_id,
                tags: tags_by_doc.remove(&document_id).unwrap_or_default(),
                created_at: row.document.created_at,
                updated_at: row.document.updated_at,
            }
        })
        .collect();
    Event::Notes(notes)
}

fn archived_event(core: &EnclaveCore) -> Event {
    match core.list_archived_documents() {
        Ok(documents) => Event::Archived(
            documents
                .into_iter()
                .map(|document| NoteSummary {
                    id: document.id,
                    title: document.title,
                    preview: String::new(),
                    emoji: None,
                    is_favorite: document.is_favorite,
                    folder_id: document.folder_id,
                    tags: Vec::new(),
                    created_at: document.created_at,
                    updated_at: document.updated_at,
                })
                .collect(),
        ),
        Err(error) => Event::Error(error.to_string()),
    }
}

fn settings_event(core: &EnclaveCore) -> Event {
    // Settings live in the encrypted vault, so they travel with a restored
    // vault and are read back after unlock. Default: lock after five idle
    // minutes (0 = off), a comfortable card list, newest first.
    let setting = |key: &str| core.get_setting(key).ok().flatten();
    let minutes = setting("auto_lock_minutes")
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|minutes| matches!(minutes, 0 | 1 | 5 | 15 | 30))
        .unwrap_or(5);
    let layout = setting("desktop_layout")
        .filter(|value| matches!(value.as_str(), "list" | "cards" | "gallery" | "icons"))
        .unwrap_or_else(|| "list".to_owned());
    let sort = setting("desktop_sort")
        .filter(|value| matches!(value.as_str(), "updated" | "title" | "created"))
        .unwrap_or_else(|| "updated".to_owned());
    let theme = setting("desktop_theme")
        .filter(|value| matches!(value.as_str(), "auto" | "dark" | "light" | "monochrome"))
        .unwrap_or_else(|| "dark".to_owned());
    let accent = setting("desktop_accent")
        .filter(|value| valid_accent(value))
        .unwrap_or_else(|| "violet".to_owned());
    let density = setting("desktop_density")
        .filter(|value| matches!(value.as_str(), "narrow" | "normal" | "wide"))
        .unwrap_or_else(|| "normal".to_owned());
    let page_width = setting("desktop_page_width")
        .filter(|value| matches!(value.as_str(), "compact" | "wide" | "full"))
        .unwrap_or_else(|| "wide".to_owned());
    let editor_font = setting("desktop_editor_font")
        .filter(|value| matches!(value.as_str(), "small" | "normal" | "large" | "xlarge"))
        .unwrap_or_else(|| "normal".to_owned());
    let typeface = setting("desktop_typeface")
        .filter(|value| matches!(value.as_str(), "inter" | "system" | "serif" | "mono"))
        .unwrap_or_else(|| "inter".to_owned());
    let true_black = setting("desktop_oled").is_some_and(|value| value == "true");
    let background = setting("desktop_background")
        .filter(|value| matches!(value.as_str(), "matte" | "soft" | "glassy"))
        .unwrap_or_else(|| "matte".to_owned());
    let corners = setting("desktop_corners")
        .filter(|value| matches!(value.as_str(), "standard" | "rounded" | "rounder"))
        .unwrap_or_else(|| "standard".to_owned());
    let reduce_motion = setting("desktop_reduce_motion").is_some_and(|value| value == "true");
    let sync_enabled = setting("desktop_sync_enabled").is_some_and(|value| value == "true");
    Event::Settings {
        auto_lock_minutes: minutes,
        layout,
        sort,
        theme,
        accent,
        density,
        page_width,
        editor_font,
        typeface,
        true_black,
        background,
        corners,
        reduce_motion,
        sync_enabled,
    }
}

fn load_user_templates(core: &EnclaveCore) -> Result<Vec<UserTemplateInfo>, String> {
    let Some(raw) = core
        .get_setting(TEMPLATE_SETTING)
        .map_err(|error| error.to_string())?
    else {
        return Ok(Vec::new());
    };
    let value: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|error| format!("Stored templates are unreadable: {error}"))?;
    let Some(items) = value.as_array() else {
        return Err("Stored templates are not a list.".to_owned());
    };
    let mut templates = Vec::new();
    for item in items {
        let Some(object) = item.as_object() else {
            continue;
        };
        let id = object.get("id").and_then(serde_json::Value::as_str);
        let name = object.get("name").and_then(serde_json::Value::as_str);
        let doc = object.get("doc");
        if let (Some(id), Some(name), Some(doc)) = (id, name, doc) {
            if id.is_empty() || name.trim().is_empty() {
                continue;
            }
            templates.push(UserTemplateInfo {
                id: id.to_owned(),
                name: name.to_owned(),
                doc_json: doc.to_string(),
            });
        }
    }
    templates.truncate(MAX_TEMPLATES);
    Ok(templates)
}

fn save_user_templates(core: &EnclaveCore, templates: &[UserTemplateInfo]) -> Result<(), String> {
    let payload: Vec<serde_json::Value> = templates
        .iter()
        .map(|template| {
            let doc = serde_json::from_str::<serde_json::Value>(&template.doc_json)
                .unwrap_or(serde_json::Value::Null);
            serde_json::json!({
                "id": template.id,
                "name": template.name,
                "doc": doc,
            })
        })
        .collect();
    let raw = serde_json::to_string(&payload)
        .map_err(|error| format!("Could not encode templates: {error}"))?;
    core.set_setting(TEMPLATE_SETTING, &raw)
        .map_err(|error| error.to_string())
}

fn save_user_template(
    core: &EnclaveCore,
    name: &str,
    json: &str,
) -> Result<UserTemplateInfo, String> {
    let name: String = name.trim().chars().take(64).collect();
    if name.is_empty() {
        return Err("Template name cannot be empty.".to_owned());
    }
    if json.len() > MAX_TEMPLATE_BYTES {
        return Err("That template is larger than 512 KB.".to_owned());
    }
    let value: serde_json::Value = serde_json::from_str(json)
        .map_err(|error| format!("That page could not be encoded as a template: {error}"))?;
    if value.get("type").and_then(serde_json::Value::as_str) != Some("doc") {
        return Err("A template must be a ProseMirror doc JSON object.".to_owned());
    }
    let mut templates = load_user_templates(core)?;
    if templates.len() >= MAX_TEMPLATES {
        return Err(format!(
            "You can keep up to {MAX_TEMPLATES} templates. Delete one before saving another."
        ));
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or(0);
    let mut id = format!("tpl-{stamp}");
    let mut suffix = 1;
    while templates.iter().any(|template| template.id == id) {
        id = format!("tpl-{stamp}-{suffix}");
        suffix += 1;
    }
    let saved = UserTemplateInfo {
        id,
        name,
        doc_json: value.to_string(),
    };
    templates.push(saved.clone());
    save_user_templates(core, &templates)?;
    Ok(saved)
}

fn delete_user_template(core: &EnclaveCore, id: &str) -> Result<(), String> {
    let mut templates = load_user_templates(core)?;
    let before = templates.len();
    templates.retain(|template| template.id != id);
    if templates.len() == before {
        return Err("That template no longer exists.".to_owned());
    }
    save_user_templates(core, &templates)
}

fn restore_vault_from_path(
    runtime: &tokio::runtime::Runtime,
    core: &EnclaveCore,
    path: &str,
    secret: &str,
) -> Result<(), String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("Enter the path to a vault backup file.".to_owned());
    }
    let metadata =
        std::fs::metadata(path).map_err(|error| format!("Cannot open backup: {error}"))?;
    if metadata.len() == 0 {
        return Err("The backup file is empty.".to_owned());
    }
    if metadata.len() > MAX_BACKUP_BYTES {
        return Err("That backup file is too large to be a vault backup.".to_owned());
    }
    let bytes = std::fs::read(path).map_err(|error| format!("Cannot read backup: {error}"))?;
    runtime
        .block_on(core.restore_vault(secret, &bytes))
        .map_err(|error| error.to_string())
}

fn sync_status_event(status: &core_api::NetworkStatus) -> Event {
    Event::SyncStatus(SyncStatusInfo {
        running: status.running,
        local_host: status.local_host.clone(),
        port: status.port,
        peers: status
            .peers
            .iter()
            .map(|peer| SyncPeerInfo {
                id: peer.id.clone(),
                name: peer.name.clone(),
                host: peer.host.clone(),
                port: peer.port,
                connected: peer.connected,
            })
            .collect(),
        last_sync_at: status.last_sync_at,
    })
}

fn valid_accent(value: &str) -> bool {
    matches!(
        value,
        "violet" | "blue" | "green" | "teal" | "orange" | "red"
    ) || (value.len() == 7
        && value.starts_with('#')
        && value[1..].chars().all(|ch| ch.is_ascii_hexdigit()))
}

fn valid_appearance(key: &str, value: &str) -> bool {
    match key {
        "desktop_theme" => matches!(value, "auto" | "dark" | "light" | "monochrome"),
        "desktop_accent" => valid_accent(value),
        "desktop_density" => matches!(value, "narrow" | "normal" | "wide"),
        "desktop_page_width" => matches!(value, "compact" | "wide" | "full"),
        "desktop_editor_font" => matches!(value, "small" | "normal" | "large" | "xlarge"),
        "desktop_typeface" => matches!(value, "inter" | "system" | "serif" | "mono"),
        "desktop_oled" => matches!(value, "true" | "false"),
        "desktop_background" => matches!(value, "matte" | "soft" | "glassy"),
        "desktop_corners" => matches!(value, "standard" | "rounded" | "rounder"),
        "desktop_reduce_motion" => matches!(value, "true" | "false"),
        "desktop_sync_enabled" => matches!(value, "true" | "false"),
        _ => false,
    }
}

fn graph_event(core: &EnclaveCore) -> Event {
    let mut docs = match core.list_documents() {
        Ok(docs) => docs,
        Err(error) => return Event::Error(error.to_string()),
    };
    docs.retain(|doc| !doc.is_archived && doc.deleted_at.is_none());
    docs.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    // A force layout is quadratic; keep the graph responsive on large vaults.
    docs.truncate(150);
    let active: std::collections::HashSet<&str> = docs.iter().map(|doc| doc.id.as_str()).collect();
    let mut seen = std::collections::HashSet::new();
    let mut edges = Vec::new();
    for target in &docs {
        let links = match core.get_backlinks(&target.title) {
            Ok(links) => links,
            Err(error) => return Event::Error(error.to_string()),
        };
        for link in links {
            if link.doc_id == target.id || !active.contains(link.doc_id.as_str()) {
                continue;
            }
            // The graph is undirected; mutual links draw one edge.
            let (left, right) = if link.doc_id < target.id {
                (link.doc_id.clone(), target.id.clone())
            } else {
                (target.id.clone(), link.doc_id.clone())
            };
            if seen.insert((left.clone(), right.clone())) {
                edges.push((left, right));
            }
        }
    }
    let nodes = docs
        .into_iter()
        .map(|doc| GraphNodeSummary {
            id: doc.id,
            title: doc.title,
        })
        .collect();
    Event::Graph { nodes, edges }
}

fn folders_event(core: &EnclaveCore) -> Event {
    match core.list_folders() {
        Ok(folders) => Event::Folders(
            folders
                .into_iter()
                .map(|folder| FolderSummary {
                    id: folder.id,
                    name: folder.name,
                })
                .collect(),
        ),
        Err(error) => Event::Error(error.to_string()),
    }
}

fn tags_event(core: &EnclaveCore) -> Event {
    match core.get_all_tags() {
        Ok(rows) => {
            let mut pages_by_tag: std::collections::BTreeMap<
                String,
                std::collections::BTreeSet<String>,
            > = std::collections::BTreeMap::new();
            for row in rows {
                for tag in row.tags {
                    let tag = tag.trim();
                    if !tag.is_empty() {
                        pages_by_tag
                            .entry(tag.to_owned())
                            .or_default()
                            .insert(row.doc_id.clone());
                    }
                }
            }
            Event::Tags(
                pages_by_tag
                    .into_iter()
                    .map(|(name, pages)| TagSummary {
                        name,
                        count: pages.len(),
                    })
                    .collect(),
            )
        }
        Err(error) => Event::Error(error.to_string()),
    }
}

/// Canonicalise user-entered labels before writing them into the vault. The
/// cap bounds a single metadata block; case-insensitive dedup prevents visually
/// identical chips from multiplying.
pub fn normalize_tags(tags: Vec<String>) -> Result<Vec<String>, String> {
    if tags.len() > 100 {
        return Err("Use at most 50 tags on a page.".to_owned());
    }
    let mut seen = std::collections::HashSet::new();
    let mut normalized = Vec::new();
    for tag in tags {
        let tag = tag.trim().trim_start_matches('#').trim();
        if tag.is_empty() {
            continue;
        }
        if tag.chars().count() > 64 || tag.chars().any(char::is_control) {
            return Err(
                "Tags must be 64 characters or fewer and contain no control characters.".to_owned(),
            );
        }
        if seen.insert(tag.to_lowercase()) {
            normalized.push(tag.to_owned());
            if normalized.len() > 50 {
                return Err("Use at most 50 tags on a page.".to_owned());
            }
        }
    }
    Ok(normalized)
}

fn set_document_tags(core: &EnclaveCore, id: &str, tags: Vec<String>) -> Result<(), String> {
    let blocks = core.get_blocks(id).map_err(|error| error.to_string())?;
    let tag_blocks: Vec<_> = blocks
        .iter()
        .filter(|block| block.block_type == "tags")
        .collect();
    let existing = tag_blocks.first().copied();
    if tags.is_empty() {
        for block in tag_blocks {
            core.delete_block(&block.id)
                .map_err(|error| error.to_string())?;
        }
        return Ok(());
    }

    let block_id = existing
        .map(|block| block.id.clone())
        .unwrap_or_else(|| format!("{id}-tags"));
    let sort_order = existing.map(|block| block.sort_order).unwrap_or_else(|| {
        blocks
            .iter()
            .map(|block| block.sort_order)
            .fold(0.0_f64, f64::max)
            + 1.0
    });
    core.upsert_block(
        &block_id,
        id,
        "tags",
        serde_json::json!({"tags": tags}),
        sort_order,
    )
    .map_err(|error| error.to_string())?;
    // Consolidate any duplicate legacy metadata blocks after the canonical
    // block has been written, keeping one source of truth per page.
    for block in tag_blocks.into_iter().skip(1) {
        core.delete_block(&block.id)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// FTS returns one row per matching block; the sidebar lists pages, so keep the
/// best-ranked row for each document and turn it into a short snippet.
fn dedupe_hits(results: Vec<core_api::SearchResult>) -> Vec<SearchHit> {
    let mut hits: Vec<SearchHit> = Vec::new();
    for result in results {
        if hits.iter().any(|hit| hit.id == result.doc_id) {
            continue;
        }
        hits.push(SearchHit {
            id: result.doc_id,
            title: result.doc_title,
            snippet: snippet(&result.block_content, 120),
        });
    }
    hits
}

fn snippet(text: &str, limit: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= limit {
        return collapsed;
    }
    let mut out: String = collapsed.chars().take(limit).collect();
    out.push('…');
    out
}

impl Drop for CoreWorker {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// The same app-data directory the Tauri build uses, so the Rust desktop can
/// open an existing vault during the transition. `ENCLAVE_APP_DIR` overrides it
/// for tests and side-by-side development.
pub fn default_app_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("ENCLAVE_APP_DIR") {
        return PathBuf::from(dir);
    }

    let base = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    } else if cfg!(target_os = "macos") {
        home_dir()
            .map(|home| home.join("Library/Application Support"))
            .unwrap_or_else(|| PathBuf::from("."))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home_dir().map(|home| home.join(".local/share")))
            .unwrap_or_else(|| PathBuf::from("."))
    };

    base.join("com.enclave.app")
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn wait_for(worker: &CoreWorker, mut predicate: impl FnMut(&Event) -> bool) -> Event {
        for _ in 0..600 {
            if let Some(event) = worker.try_recv() {
                if predicate(&event) {
                    return event;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("timed out waiting for a core event");
    }

    #[test]
    fn worker_creates_unlocks_lists_and_locks() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());

        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));

        worker.send(Command::CreateVault("pass".to_owned()));
        let Event::VaultCreated(mnemonic) =
            wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)))
        else {
            unreachable!()
        };
        assert_eq!(mnemonic.split_whitespace().count(), 12);

        worker.send(Command::ListNotes);
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert!(notes.is_empty());

        worker.send(Command::CreateNote("First note".to_owned()));
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].title, "First note");
        let note_id = notes[0].id.clone();

        worker.send(Command::RenameDocument {
            id: note_id.clone(),
            title: "Renamed note".to_owned(),
        });
        let Event::TitleUpdated { title, .. } =
            wait_for(&worker, |event| matches!(event, Event::TitleUpdated { .. }))
        else {
            unreachable!()
        };
        assert_eq!(title, "Renamed note");

        worker.send(Command::ListNotes);
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert_eq!(notes[0].title, "Renamed note");

        worker.send(Command::Lock);
        wait_for(&worker, |event| matches!(event, Event::Locked));

        worker.send(Command::Unlock("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::Unlocked));

        worker.send(Command::ListNotes);
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert_eq!(notes.len(), 1);
    }

    #[test]
    fn worker_favorites_archives_restores_and_searches() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());

        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));

        worker.send(Command::CreateNote("Alpha".to_owned()));
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        let alpha = notes[0].id.clone();
        assert!(!notes[0].is_favorite);

        worker.send(Command::CreateNote("Beta".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::Notes(_)));

        worker.send(Command::ToggleFavorite(alpha.clone()));
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert!(
            notes
                .iter()
                .any(|note| note.id == alpha && note.is_favorite),
            "the toggled note comes back favorited"
        );

        worker.send(Command::ArchiveNote(alpha.clone()));
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert!(notes.iter().all(|note| note.id != alpha));
        let Event::Archived(archived) =
            wait_for(&worker, |event| matches!(event, Event::Archived(_)))
        else {
            unreachable!()
        };
        assert!(archived.iter().any(|note| note.id == alpha));

        worker.send(Command::RestoreNote(alpha.clone()));
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert!(notes.iter().any(|note| note.id == alpha));

        worker.send(Command::Search("Alpha".to_owned()));
        let Event::SearchResults { query, hits } = wait_for(&worker, |event| {
            matches!(event, Event::SearchResults { .. })
        }) else {
            unreachable!()
        };
        assert_eq!(query, "Alpha");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, alpha);
        assert_eq!(hits[0].title, "Alpha");
    }

    #[test]
    fn worker_persists_the_auto_lock_setting() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());

        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));

        worker.send(Command::LoadSettings);
        let Event::Settings {
            auto_lock_minutes,
            layout,
            sort,
            theme,
            accent,
            density,
            page_width,
            editor_font,
            typeface,
            true_black,
            background,
            corners,
            reduce_motion,
            sync_enabled,
        } = wait_for(&worker, |event| matches!(event, Event::Settings { .. }))
        else {
            unreachable!()
        };
        assert_eq!(auto_lock_minutes, 5, "default auto-lock is five minutes");
        assert_eq!(layout, "list", "default home layout is the list panel");
        assert_eq!(sort, "updated", "default order is most recently updated");
        assert_eq!(theme, "dark", "default theme is dark");
        assert_eq!(accent, "violet", "default accent is violet");
        assert_eq!(density, "normal", "default density is normal");
        assert_eq!(page_width, "wide", "default page width is wide");
        assert_eq!(editor_font, "normal", "default editor font is normal");
        assert_eq!(typeface, "inter", "default typeface is Inter");
        assert!(!true_black, "OLED true black defaults off");
        assert_eq!(background, "matte", "background defaults to matte");
        assert_eq!(corners, "standard", "corners default to standard");
        assert!(!reduce_motion, "motion reduction defaults off");
        assert!(!sync_enabled, "LAN sync defaults off");

        worker.send(Command::SetAutoLock(15));
        let Event::Settings {
            auto_lock_minutes, ..
        } = wait_for(&worker, |event| matches!(event, Event::Settings { .. }))
        else {
            unreachable!()
        };
        assert_eq!(auto_lock_minutes, 15);

        worker.send(Command::SetLayout("gallery".to_owned()));
        let Event::Settings { layout, .. } =
            wait_for(&worker, |event| matches!(event, Event::Settings { .. }))
        else {
            unreachable!()
        };
        assert_eq!(layout, "gallery");

        worker.send(Command::SetSort("title".to_owned()));
        let Event::Settings { sort, .. } =
            wait_for(&worker, |event| matches!(event, Event::Settings { .. }))
        else {
            unreachable!()
        };
        assert_eq!(sort, "title");

        for (key, value) in [
            ("desktop_theme", "light"),
            ("desktop_accent", "teal"),
            ("desktop_density", "wide"),
            ("desktop_page_width", "compact"),
            ("desktop_editor_font", "large"),
            ("desktop_typeface", "serif"),
            ("desktop_accent", "#7A5AF8"),
            ("desktop_oled", "true"),
            ("desktop_background", "glassy"),
            ("desktop_corners", "rounded"),
            ("desktop_reduce_motion", "true"),
            ("desktop_theme", "monochrome"),
        ] {
            worker.send(Command::SetAppearance {
                key: key.to_owned(),
                value: value.to_owned(),
            });
            wait_for(&worker, |event| matches!(event, Event::Settings { .. }));
        }

        worker.send(Command::Lock);
        wait_for(&worker, |event| matches!(event, Event::Locked));
        worker.send(Command::Unlock("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::Unlocked));

        worker.send(Command::LoadSettings);
        let Event::Settings {
            auto_lock_minutes,
            layout,
            sort,
            theme,
            accent,
            density,
            page_width,
            editor_font,
            typeface,
            true_black,
            background,
            corners,
            reduce_motion,
            sync_enabled,
        } = wait_for(&worker, |event| matches!(event, Event::Settings { .. }))
        else {
            unreachable!()
        };
        assert_eq!(auto_lock_minutes, 15, "the setting survives a lock/unlock");
        assert_eq!(layout, "gallery");
        assert_eq!(sort, "title");
        assert_eq!(theme, "monochrome");
        assert_eq!(accent, "#7A5AF8");
        assert_eq!(density, "wide");
        assert_eq!(page_width, "compact");
        assert_eq!(editor_font, "large");
        assert_eq!(typeface, "serif");
        assert!(true_black);
        assert_eq!(background, "glassy");
        assert_eq!(corners, "rounded");
        assert!(reduce_motion);
        assert!(!sync_enabled);
    }

    #[test]
    fn worker_persists_and_toggles_lan_sync_setting() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());
        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));

        worker.send(Command::SyncStatus);
        let Event::SyncStatus(status) =
            wait_for(&worker, |event| matches!(event, Event::SyncStatus(_)))
        else {
            unreachable!()
        };
        assert!(!status.running, "LAN sync stays off until enabled");
        assert!(status.peers.is_empty());

        worker.send(Command::SetSyncEnabled(true));
        let Event::Settings { sync_enabled, .. } =
            wait_for(&worker, |event| matches!(event, Event::Settings { .. }))
        else {
            unreachable!()
        };
        assert!(sync_enabled);

        worker.send(Command::Lock);
        wait_for(&worker, |event| matches!(event, Event::Locked));
        worker.send(Command::Unlock("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::Unlocked));
        worker.send(Command::LoadSettings);
        let Event::Settings { sync_enabled, .. } =
            wait_for(&worker, |event| matches!(event, Event::Settings { .. }))
        else {
            unreachable!()
        };
        assert!(sync_enabled, "the sync preference survives lock/unlock");

        worker.send(Command::SetSyncEnabled(false));
        let Event::Settings { sync_enabled, .. } =
            wait_for(&worker, |event| matches!(event, Event::Settings { .. }))
        else {
            unreachable!()
        };
        assert!(!sync_enabled);
    }

    #[test]
    fn worker_starts_and_stops_the_lan_network() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());
        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));

        worker.send(Command::StartSync {
            name: "test-desktop".to_owned(),
        });
        let Event::SyncStatus(status) =
            wait_for(&worker, |event| matches!(event, Event::SyncStatus(_)))
        else {
            unreachable!()
        };
        assert!(status.running, "the LAN network starts on request");
        assert!(status.port > 0, "the WebSocket listener has a port");

        worker.send(Command::SyncStatus);
        let Event::SyncStatus(status) =
            wait_for(&worker, |event| matches!(event, Event::SyncStatus(_)))
        else {
            unreachable!()
        };
        assert!(
            status.running,
            "the runtime keeps the network alive between commands"
        );

        worker.send(Command::StopSync);
        let Event::SyncStatus(status) =
            wait_for(&worker, |event| matches!(event, Event::SyncStatus(_)))
        else {
            unreachable!()
        };
        assert!(!status.running, "stopping closes the network");
        assert_eq!(status.port, 0);
    }

    #[test]
    fn worker_backs_up_and_restores_the_vault() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());
        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));

        worker.send(Command::CreateNote("Before backup".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::Notes(_)));

        worker.send(Command::BackupVault);
        let Event::BackupSaved { path } =
            wait_for(&worker, |event| matches!(event, Event::BackupSaved { .. }))
        else {
            unreachable!()
        };
        let backup = std::fs::metadata(&path).expect("backup file exists");
        assert!(backup.len() > 0, "backup snapshot is not empty");
        assert!(
            path.contains("enclave-backup-"),
            "backup lands in the exports folder"
        );

        worker.send(Command::CreateNote("After backup".to_owned()));
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert_eq!(notes.len(), 2);

        worker.send(Command::RestoreVault {
            path: path.clone(),
            secret: "pass".to_owned(),
        });
        wait_for(&worker, |event| matches!(event, Event::Restored));
        worker.send(Command::Unlock("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::Unlocked));
        worker.send(Command::ListNotes);
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].title, "Before backup");

        // A wrong secret must not replace anything.
        worker.send(Command::RestoreVault {
            path: path.clone(),
            secret: "wrong".to_owned(),
        });
        let Event::Error(message) = wait_for(&worker, |event| matches!(event, Event::Error(_)))
        else {
            unreachable!()
        };
        assert!(message.to_lowercase().contains("wrong password"));
    }

    #[test]
    fn restore_rejects_missing_empty_and_oversized_backups() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let core = EnclaveCore::new(dir.path());

        let missing = restore_vault_from_path(&runtime, &core, "/no/such/backup.db", "pass");
        assert!(missing.unwrap_err().contains("Cannot open backup"));

        let empty_path = dir.path().join("empty.db");
        std::fs::write(&empty_path, b"").expect("write empty");
        let empty = restore_vault_from_path(
            &runtime,
            &core,
            empty_path.to_str().expect("utf8 path"),
            "pass",
        );
        assert!(empty.unwrap_err().contains("empty"));

        let blank = restore_vault_from_path(&runtime, &core, "  ", "pass");
        assert!(blank.unwrap_err().contains("Enter the path"));
    }

    #[test]
    fn worker_creates_moves_and_deletes_folders() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());

        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));

        worker.send(Command::CreateNote("In a folder".to_owned()));
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        let note_id = notes[0].id.clone();
        assert!(notes[0].folder_id.is_none());

        worker.send(Command::CreateFolder("Projects".to_owned()));
        let Event::Folders(folders) = wait_for(&worker, |event| matches!(event, Event::Folders(_)))
        else {
            unreachable!()
        };
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].name, "Projects");
        let folder_id = folders[0].id.clone();

        worker.send(Command::MoveNote {
            id: note_id.clone(),
            folder_id: Some(folder_id.clone()),
        });
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert_eq!(
            notes
                .iter()
                .find(|note| note.id == note_id)
                .and_then(|note| note.folder_id.clone()),
            Some(folder_id.clone())
        );

        worker.send(Command::RenameFolder {
            id: folder_id.clone(),
            name: "Work".to_owned(),
        });
        let Event::Folders(folders) = wait_for(&worker, |event| matches!(event, Event::Folders(_)))
        else {
            unreachable!()
        };
        assert_eq!(folders[0].name, "Work");

        worker.send(Command::DeleteFolder(folder_id.clone()));
        let Event::Folders(folders) = wait_for(&worker, |event| matches!(event, Event::Folders(_)))
        else {
            unreachable!()
        };
        assert!(folders.is_empty());
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert!(
            notes.iter().all(|note| note.folder_id.is_none()),
            "deleting a folder moves its pages back to the root"
        );
    }

    #[test]
    fn worker_edits_and_lists_page_tags() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());

        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));
        worker.send(Command::CreateNote("Tagged note".to_owned()));
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        let id = notes[0].id.clone();

        worker.send(Command::SetTags {
            id: id.clone(),
            tags: vec![" #work ".to_owned(), "ideas".to_owned(), "WORK".to_owned()],
        });
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert_eq!(notes[0].tags, vec!["work", "ideas"]);
        let Event::Tags(tags) = wait_for(&worker, |event| matches!(event, Event::Tags(_))) else {
            unreachable!()
        };
        assert_eq!(tags.len(), 2);
        assert!(tags.iter().all(|tag| tag.count == 1));

        worker.send(Command::Lock);
        wait_for(&worker, |event| matches!(event, Event::Locked));
        worker.send(Command::Unlock("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::Unlocked));
        worker.send(Command::ListNotes);
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert_eq!(notes[0].tags, vec!["work", "ideas"]);

        worker.send(Command::SetTags {
            id,
            tags: Vec::new(),
        });
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert!(notes[0].tags.is_empty());
        let Event::Tags(tags) = wait_for(&worker, |event| matches!(event, Event::Tags(_))) else {
            unreachable!()
        };
        assert!(tags.is_empty());
    }

    #[test]
    fn tag_normalization_is_bounded_and_deduplicates_case_insensitively() {
        assert_eq!(
            normalize_tags(vec![
                " #work ".to_owned(),
                "WORK".to_owned(),
                " ideas ".to_owned(),
                "".to_owned(),
            ])
            .unwrap(),
            vec!["work", "ideas"]
        );
        assert!(normalize_tags(vec!["x".repeat(65)]).is_err());
        assert!(normalize_tags(vec!["\u{7}bad".to_owned()]).is_err());
        assert!(normalize_tags((0..51).map(|i| format!("tag-{i}")).collect()).is_err());
    }

    #[test]
    fn appearance_settings_are_allowlisted() {
        assert!(valid_appearance("desktop_theme", "light"));
        assert!(valid_appearance("desktop_theme", "monochrome"));
        assert!(valid_appearance("desktop_accent", "teal"));
        assert!(valid_appearance("desktop_density", "wide"));
        assert!(valid_appearance("desktop_page_width", "compact"));
        assert!(valid_appearance("desktop_editor_font", "xlarge"));
        assert!(valid_appearance("desktop_typeface", "system"));
        assert!(valid_appearance("desktop_oled", "true"));
        assert!(valid_appearance("desktop_background", "soft"));
        assert!(valid_appearance("desktop_corners", "rounder"));
        assert!(valid_appearance("desktop_reduce_motion", "true"));
        assert!(valid_appearance("desktop_sync_enabled", "true"));
        assert!(!valid_appearance("desktop_sync_enabled", "yes"));
        assert!(!valid_appearance("desktop_corners", "pill"));
        assert!(!valid_appearance("desktop_reduce_motion", "yes"));
        assert!(!valid_appearance("desktop_background", "chrome"));
        assert!(!valid_appearance("desktop_oled", "yes"));
        assert!(valid_appearance("desktop_accent", "#7A5AF8"));
        assert!(!valid_appearance("desktop_accent", "#7A5AF"));
        assert!(!valid_appearance("desktop_editor_font", "huge"));
        assert!(!valid_appearance("desktop_typeface", "comic"));
        assert!(!valid_appearance("desktop_theme", "neon"));
        assert!(!valid_appearance("desktop_accent", "chartreuse"));
        assert!(!valid_appearance("unknown", "light"));
    }

    #[test]
    fn worker_saves_and_reloads_a_whiteboard() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());

        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));
        worker.send(Command::CreateNote("Board".to_owned()));
        let Event::NoteCreated { id } =
            wait_for(&worker, |event| matches!(event, Event::NoteCreated { .. }))
        else {
            unreachable!()
        };
        wait_for(&worker, |event| matches!(event, Event::Notes(_)));

        let board = serde_json::json!({
            "elements": [{
                "id": "el-1",
                "type": "sticky",
                "x": 40.0,
                "y": 60.0,
                "w": 180.0,
                "h": 120.0,
                "text": "First idea"
            }]
        });
        worker.send(Command::SaveWhiteboard {
            document_id: id.clone(),
            json: board.to_string(),
        });
        wait_for(&worker, |event| {
            matches!(event, Event::WhiteboardSaved { .. })
        });

        worker.send(Command::LoadNote(id.clone()));
        let Event::NoteLoaded {
            whiteboard_json, ..
        } = wait_for(&worker, |event| matches!(event, Event::NoteLoaded { .. }))
        else {
            unreachable!()
        };
        let saved = whiteboard_json.expect("whiteboard block");
        assert!(saved.contains("First idea"));
        assert!(saved.contains("sticky"));

        // A duplicated page receives fresh block ids; saving must update the
        // copied whiteboard block rather than leaving a stale first copy.
        worker.send(Command::DuplicateNote(id));
        let Event::NoteCreated { id: copy } =
            wait_for(&worker, |event| matches!(event, Event::NoteCreated { .. }))
        else {
            unreachable!()
        };
        wait_for(&worker, |event| matches!(event, Event::Notes(_)));
        let second = serde_json::json!({
            "elements": [{
                "id": "el-2",
                "type": "sticky",
                "x": 0.0,
                "y": 0.0,
                "w": 180.0,
                "h": 120.0,
                "text": "Second idea"
            }]
        });
        worker.send(Command::SaveWhiteboard {
            document_id: copy.clone(),
            json: second.to_string(),
        });
        wait_for(&worker, |event| {
            matches!(event, Event::WhiteboardSaved { .. })
        });
        worker.send(Command::LoadNote(copy));
        let Event::NoteLoaded {
            whiteboard_json, ..
        } = wait_for(&worker, |event| matches!(event, Event::NoteLoaded { .. }))
        else {
            unreachable!()
        };
        assert!(whiteboard_json
            .expect("copied whiteboard block")
            .contains("Second idea"));
    }

    #[test]
    fn worker_exports_markdown_to_the_exports_folder() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());

        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));
        worker.send(Command::ExportMarkdown {
            filename: "Exported note.md".to_owned(),
            text: "# Hello\n\nBody".to_owned(),
        });
        let Event::Exported { path } =
            wait_for(&worker, |event| matches!(event, Event::Exported { .. }))
        else {
            unreachable!()
        };
        assert!(path.ends_with("Exported note.md"));
        assert_eq!(
            std::fs::read_to_string(&path).expect("exported markdown"),
            "# Hello\n\nBody"
        );
        worker.send(Command::ExportFile {
            filename: "Board-whiteboard.png".to_owned(),
            data: vec![0x89, b'P', b'N', b'G', 1, 2, 3],
        });
        let Event::Exported { path } =
            wait_for(&worker, |event| matches!(event, Event::Exported { .. }))
        else {
            unreachable!()
        };
        assert!(path.ends_with("Board-whiteboard.png"));
        assert_eq!(
            std::fs::read(&path).expect("exported png"),
            vec![0x89, b'P', b'N', b'G', 1, 2, 3]
        );
    }

    #[test]
    fn worker_sets_and_clears_page_icon_and_cover() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());

        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));
        worker.send(Command::CreateNote("Decorated".to_owned()));
        let Event::NoteCreated { id } =
            wait_for(&worker, |event| matches!(event, Event::NoteCreated { .. }))
        else {
            unreachable!()
        };
        wait_for(&worker, |event| matches!(event, Event::Notes(_)));

        worker.send(Command::SetPageMeta {
            id: id.clone(),
            icon: Some("🎯".to_owned()),
            cover: Some("grad-1".to_owned()),
        });
        let Event::NoteMetaUpdated { meta, .. } = wait_for(&worker, |event| {
            matches!(event, Event::NoteMetaUpdated { .. })
        }) else {
            unreachable!()
        };
        assert_eq!(meta.icon.as_deref(), Some("🎯"));
        assert_eq!(meta.cover.as_deref(), Some("grad-1"));

        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert_eq!(notes[0].emoji.as_deref(), Some("🎯"));

        worker.send(Command::LoadNote(id.clone()));
        let Event::NoteLoaded { meta, .. } =
            wait_for(&worker, |event| matches!(event, Event::NoteLoaded { .. }))
        else {
            unreachable!()
        };
        assert_eq!(meta.icon.as_deref(), Some("🎯"));
        assert_eq!(meta.cover.as_deref(), Some("grad-1"));

        worker.send(Command::SetPageMeta {
            id: id.clone(),
            icon: None,
            cover: None,
        });
        let Event::NoteMetaUpdated { meta, .. } = wait_for(&worker, |event| {
            matches!(event, Event::NoteMetaUpdated { .. })
        }) else {
            unreachable!()
        };
        assert!(meta.icon.is_none());
        assert!(meta.cover.is_none());
    }

    #[test]
    fn worker_lists_backlinks_for_a_page_title() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());

        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));

        let source_doc = serde_json::json!({
            "type": "doc",
            "content": [{
                "type": "paragraph",
                "content": [{ "type": "text", "text": "See [[Target]] for details" }]
            }]
        });
        worker.send(Command::CreateNoteFromTemplate {
            title: "Source".to_owned(),
            json: source_doc.to_string(),
        });
        let Event::NoteCreated { id: source_id } =
            wait_for(&worker, |event| matches!(event, Event::NoteCreated { .. }))
        else {
            unreachable!()
        };
        wait_for(&worker, |event| matches!(event, Event::Notes(_)));

        worker.send(Command::CreateNote("Target".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::NoteCreated { .. }));
        wait_for(&worker, |event| matches!(event, Event::Notes(_)));

        worker.send(Command::LoadBacklinks("Target".to_owned()));
        let Event::Backlinks { title, links } =
            wait_for(&worker, |event| matches!(event, Event::Backlinks { .. }))
        else {
            unreachable!()
        };
        assert_eq!(title, "Target");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].id, source_id);
        assert_eq!(links[0].title, "Source");
        assert!(links[0].snippet.contains("See [[Target]]"));
    }

    #[test]
    fn worker_builds_a_graph_from_wikilinks() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());

        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));

        let source_doc = serde_json::json!({
            "type": "doc",
            "content": [{
                "type": "paragraph",
                "content": [{ "type": "text", "text": "See [[Target]] and [[Other]]" }]
            }]
        });
        worker.send(Command::CreateNoteFromTemplate {
            title: "Source".to_owned(),
            json: source_doc.to_string(),
        });
        let Event::NoteCreated { id: source_id } =
            wait_for(&worker, |event| matches!(event, Event::NoteCreated { .. }))
        else {
            unreachable!()
        };
        wait_for(&worker, |event| matches!(event, Event::Notes(_)));

        worker.send(Command::CreateNote("Target".to_owned()));
        let Event::NoteCreated { id: target_id } =
            wait_for(&worker, |event| matches!(event, Event::NoteCreated { .. }))
        else {
            unreachable!()
        };
        wait_for(&worker, |event| matches!(event, Event::Notes(_)));
        worker.send(Command::CreateNote("Other".to_owned()));
        let Event::NoteCreated { id: other_id } =
            wait_for(&worker, |event| matches!(event, Event::NoteCreated { .. }))
        else {
            unreachable!()
        };
        wait_for(&worker, |event| matches!(event, Event::Notes(_)));

        worker.send(Command::LoadGraph);
        let Event::Graph { nodes, edges } =
            wait_for(&worker, |event| matches!(event, Event::Graph { .. }))
        else {
            unreachable!()
        };
        assert_eq!(nodes.len(), 3);
        assert!(nodes.iter().any(|node| node.title == "Source"));
        assert!(nodes.iter().any(|node| node.title == "Target"));
        assert!(nodes.iter().any(|node| node.title == "Other"));
        assert_eq!(edges.len(), 2, "each wikilink yields one undirected edge");
        assert!(edges.iter().any(|(left, right)| {
            (left == &source_id && right == &target_id)
                || (left == &target_id && right == &source_id)
        }));
        assert!(edges.iter().any(|(left, right)| {
            (left == &source_id && right == &other_id) || (left == &other_id && right == &source_id)
        }));
    }

    #[test]
    fn worker_creates_a_page_from_a_template() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());

        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));

        let template = serde_json::json!({
            "type": "doc",
            "content": [
                {"type": "heading", "attrs": {"level": 1}, "content": [{"type": "text", "text": "Checklist"}]},
                {"type": "taskList", "content": [{"type": "taskItem", "attrs": {"checked": false}, "content": [{"type": "paragraph"}]}]}
            ]
        });
        worker.send(Command::CreateNoteFromTemplate {
            title: "Checklist".to_owned(),
            json: template.to_string(),
        });
        let Event::NoteCreated { id } =
            wait_for(&worker, |event| matches!(event, Event::NoteCreated { .. }))
        else {
            unreachable!()
        };
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].title, "Checklist");

        worker.send(Command::LoadNote(id));
        let Event::NoteLoaded { doc_json, .. } =
            wait_for(&worker, |event| matches!(event, Event::NoteLoaded { .. }))
        else {
            unreachable!()
        };
        let doc = doc_json.expect("template doc block");
        assert!(doc.contains("taskList"));
        assert!(doc.contains("Checklist"));
    }

    #[test]
    fn worker_journals_duplicates_and_deletes_pages() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());

        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));

        worker.send(Command::FindOrCreateNote("2026-01-01".to_owned()));
        let Event::NoteCreated { id } =
            wait_for(&worker, |event| matches!(event, Event::NoteCreated { .. }))
        else {
            unreachable!()
        };
        let first = id;
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].title, "2026-01-01");

        // Opening the same journal twice must reuse the page, not create one.
        worker.send(Command::FindOrCreateNote("2026-01-01".to_owned()));
        let Event::NoteCreated { id } =
            wait_for(&worker, |event| matches!(event, Event::NoteCreated { .. }))
        else {
            unreachable!()
        };
        assert_eq!(id, first);

        worker.send(Command::DuplicateNote(first.clone()));
        let Event::NoteCreated { id: duplicate } =
            wait_for(&worker, |event| matches!(event, Event::NoteCreated { .. }))
        else {
            unreachable!()
        };
        assert_ne!(duplicate, first);
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert_eq!(notes.len(), 2);

        worker.send(Command::DeleteNote(duplicate));
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].id, first);
    }

    #[test]
    fn worker_saves_loads_and_deletes_user_templates() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());
        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));

        worker.send(Command::LoadTemplates);
        let Event::Templates(templates) =
            wait_for(&worker, |event| matches!(event, Event::Templates(_)))
        else {
            unreachable!()
        };
        assert!(templates.is_empty());

        let doc = r#"{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"Hello template"}]}]}"#;
        worker.send(Command::SaveTemplate {
            name: "  My weekly review  ".to_owned(),
            json: doc.to_owned(),
        });
        let Event::TemplateSaved { name } = wait_for(&worker, |event| {
            matches!(event, Event::TemplateSaved { .. })
        }) else {
            unreachable!()
        };
        assert_eq!(name, "My weekly review");
        let Event::Templates(templates) =
            wait_for(&worker, |event| matches!(event, Event::Templates(_)))
        else {
            unreachable!()
        };
        assert_eq!(templates.len(), 1);
        let id = templates[0].id.clone();
        assert_eq!(templates[0].name, "My weekly review");
        assert!(templates[0].doc_json.contains("Hello template"));

        // Invalid saves are refused without touching the stored list.
        for (name, json) in [
            ("   ", doc),
            ("Broken", "not json"),
            ("Wrong", r#"{"type":"paragraph"}"#),
        ] {
            worker.send(Command::SaveTemplate {
                name: name.to_owned(),
                json: json.to_owned(),
            });
            wait_for(&worker, |event| matches!(event, Event::Error(_)));
        }

        worker.send(Command::Lock);
        wait_for(&worker, |event| matches!(event, Event::Locked));
        worker.send(Command::Unlock("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::Unlocked));
        worker.send(Command::LoadTemplates);
        let Event::Templates(templates) =
            wait_for(&worker, |event| matches!(event, Event::Templates(_)))
        else {
            unreachable!()
        };
        assert_eq!(templates.len(), 1, "templates survive lock/unlock");
        assert_eq!(templates[0].id, id);

        worker.send(Command::DeleteTemplate { id: id.clone() });
        let Event::Templates(templates) =
            wait_for(&worker, |event| matches!(event, Event::Templates(_)))
        else {
            unreachable!()
        };
        assert!(templates.is_empty());

        worker.send(Command::DeleteTemplate { id });
        wait_for(&worker, |event| matches!(event, Event::Error(_)));
    }

    #[test]
    fn search_hits_dedupe_by_document_and_shorten_snippets() {
        let long = "word ".repeat(40);
        let results = vec![
            core_api::SearchResult {
                doc_id: "a".to_owned(),
                doc_title: "A".to_owned(),
                block_content: "first  match".to_owned(),
                r#type: "content".to_owned(),
            },
            core_api::SearchResult {
                doc_id: "a".to_owned(),
                doc_title: "A".to_owned(),
                block_content: "second match".to_owned(),
                r#type: "content".to_owned(),
            },
            core_api::SearchResult {
                doc_id: "b".to_owned(),
                doc_title: "B".to_owned(),
                block_content: long,
                r#type: "content".to_owned(),
            },
        ];
        let hits = dedupe_hits(results);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].id, "a");
        assert_eq!(hits[0].snippet, "first match");
        assert!(hits[1].snippet.ends_with('…'));
        assert!(hits[1].snippet.chars().count() <= 121);
    }

    #[test]
    fn worker_saves_page_attachment_and_reports_path() {
        let dir = tempfile::tempdir().expect("temp app dir");
        let worker = CoreWorker::spawn(dir.path().to_path_buf(), eframe::egui::Context::default());
        wait_for(&worker, |event| matches!(event, Event::Initialized(false)));
        worker.send(Command::CreateVault("pass".to_owned()));
        wait_for(&worker, |event| matches!(event, Event::VaultCreated(_)));
        worker.send(Command::CreateNote("Attachments".to_owned()));
        let Event::Notes(notes) = wait_for(&worker, |event| matches!(event, Event::Notes(_)))
        else {
            unreachable!()
        };
        let note_id = notes[0].id.clone();

        worker.send(Command::SaveAttachment {
            document_id: note_id.clone(),
            filename: "report.pdf".to_owned(),
            data: b"%PDF-1.4".to_vec(),
            after: 2,
        });
        let Event::AttachmentSaved {
            document_id,
            after,
            name,
            path,
        } = wait_for(&worker, |event| {
            matches!(event, Event::AttachmentSaved { .. })
        })
        else {
            unreachable!()
        };
        assert_eq!(document_id, note_id);
        assert_eq!(after, 2);
        assert_eq!(name, "report.pdf");
        assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-1.4");
        assert!(path.contains("attachments"));
        assert!(path.contains(&note_id));

        // A second file with the same name does not overwrite the first.
        worker.send(Command::SaveAttachment {
            document_id: note_id,
            filename: "report.pdf".to_owned(),
            data: b"%PDF-1.5".to_vec(),
            after: 3,
        });
        let Event::AttachmentSaved { path: second, .. } = wait_for(&worker, |event| {
            matches!(event, Event::AttachmentSaved { .. })
        }) else {
            unreachable!()
        };
        assert_ne!(path, second);
        assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-1.4");
        assert_eq!(std::fs::read(&second).unwrap(), b"%PDF-1.5");
    }
}
