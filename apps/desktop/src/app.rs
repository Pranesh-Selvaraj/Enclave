//! The first desktop shell: vault gate, notes list and an editable document
//! view. Text blocks are bound to the headless engine, autosaved through the
//! core; IME, accessibility and table-cell polish are the next gate.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine as _;
use eframe::egui;
use zeroize::Zeroize;

use crate::ai::{self, AiCitation, AiConfig};
use crate::core_worker::{
    BacklinkSummary, Command, CoreWorker, Event, FolderSummary, NoteSummary, SearchHit,
    SyncPeerInfo, SyncStatusInfo, TagSummary, UpdateStatusInfo, UserTemplateInfo,
};
use crate::editor::{
    Editor, FindMatch, NodePath, ProseMirrorDoc, ProseMirrorMark, ProseMirrorNode, Selection,
};

/// Semantic colors for the custom-painted chrome, so the sidebar, cards and
/// rows follow the active dark/light theme and accent instead of fixed tokens.
trait Palette {
    fn ui(&self) -> &egui::Ui;

    fn paper(&self) -> egui::Color32 {
        self.ui().visuals().text_color()
    }
    fn muted(&self) -> egui::Color32 {
        self.ui().visuals().weak_text_color()
    }
    fn faint(&self) -> egui::Color32 {
        self.ui().visuals().widgets.noninteractive.fg_stroke.color
    }
    fn bg(&self) -> egui::Color32 {
        self.ui().visuals().panel_fill
    }
    fn surface(&self) -> egui::Color32 {
        self.ui().visuals().window_fill
    }
    fn surface_variant(&self) -> egui::Color32 {
        self.ui().visuals().widgets.inactive.bg_fill
    }
    fn outline(&self) -> egui::Color32 {
        self.ui().visuals().widgets.noninteractive.bg_stroke.color
    }
    fn outline_strong(&self) -> egui::Color32 {
        if crate::brand::is_monochrome(self.ui().ctx()) {
            crate::brand::MONO_OUTLINE_STRONG
        } else if self.ui().visuals().dark_mode {
            crate::brand::OUTLINE_STRONG
        } else {
            crate::brand::LIGHT_OUTLINE_STRONG
        }
    }
    fn accent(&self) -> egui::Color32 {
        self.ui().visuals().hyperlink_color
    }
    fn on_accent(&self) -> egui::Color32 {
        if crate::brand::is_monochrome(self.ui().ctx()) {
            return crate::brand::MONO_ON_ACCENT;
        }
        fn channel(value: u8) -> f32 {
            let value = value as f32 / 255.0;
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }
        fn luminance(color: egui::Color32) -> f32 {
            0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
        }
        let accent = luminance(self.accent());
        let white = 1.05 / (accent + 0.05);
        let ink = (accent + 0.05) / 0.055;
        if white >= ink {
            egui::Color32::WHITE
        } else {
            crate::brand::ON_ACCENT
        }
    }
    fn warning(&self) -> egui::Color32 {
        self.ui().visuals().warn_fg_color
    }
    fn success(&self) -> egui::Color32 {
        if crate::brand::is_monochrome(self.ui().ctx()) {
            crate::brand::MONO_SUCCESS
        } else if self.ui().visuals().dark_mode {
            crate::brand::SUCCESS
        } else {
            crate::brand::LIGHT_SUCCESS
        }
    }
    fn error(&self) -> egui::Color32 {
        self.ui().visuals().error_fg_color
    }
}

impl Palette for egui::Ui {
    fn ui(&self) -> &egui::Ui {
        self
    }
}

fn mono_color(ui: &egui::Ui, color: egui::Color32) -> egui::Color32 {
    if crate::brand::is_monochrome(ui.ctx()) {
        crate::brand::grayscale(color)
    } else {
        color
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Locked,
    Mnemonic,
    Unlocked,
}

pub struct EnclaveApp {
    worker: CoreWorker,
    screen: Screen,
    initialized: bool,
    busy: bool,
    error: Option<String>,
    password: String,
    confirm: String,
    gate_reset: bool,
    recovery_input: String,
    notes: Vec<NoteSummary>,
    selected: Option<String>,
    editor: Option<Editor>,
    loading_note: Option<String>,
    dirty: bool,
    saving: bool,
    pending_save: Option<(String, String)>,
    last_edit: Option<Instant>,
    title_edit: String,
    title_note_id: Option<String>,
    title_dirty: bool,
    title_in_flight: Option<String>,
    title_last_edit: Option<Instant>,
    focused_block: Option<NodePath>,
    focused_range: Option<(usize, usize)>,
    focused_rect: Option<egui::Rect>,
    block_rects: Vec<(NodePath, egui::Rect)>,
    block_drag: Option<BlockDrag>,
    block_insert: Option<BlockInsertMenu>,
    pending_focus: Option<NodePath>,
    slash: Option<SlashState>,
    page_link: Option<PageLinkState>,
    new_title: String,
    new_note_template: NoteTemplate,
    templates: Vec<UserTemplateInfo>,
    new_note_user_template: Option<String>,
    save_template_open: bool,
    save_template_name: String,
    save_template_json: Option<String>,
    save_template_focus_pending: bool,
    composer_open: bool,
    composer_focus: bool,
    search_query: String,
    search_results: Vec<SearchHit>,
    backlinks: Vec<BacklinkSummary>,
    backlinks_title: String,
    outline_open: bool,
    page_icon: String,
    icon_search: String,
    icon_error: Option<String>,
    page_cover: String,
    meta_open: bool,
    whiteboard_mode: bool,
    whiteboard: Vec<WhiteboardElement>,
    whiteboard_dirty: bool,
    whiteboard_saving: bool,
    whiteboard_last_edit: Option<Instant>,
    whiteboard_pan: egui::Vec2,
    whiteboard_zoom: f32,
    whiteboard_selected: Option<String>,
    whiteboard_drag: Option<WhiteboardDrag>,
    whiteboard_edit: Option<WhiteboardEdit>,
    whiteboard_embed_picker: Option<(String, String)>,
    whiteboard_tool: String,
    whiteboard_presenting: Option<usize>,
    whiteboard_export: Option<WhiteboardExport>,
    whiteboard_export_rx: Option<std::sync::mpsc::Receiver<Result<Vec<u8>, String>>>,
    whiteboard_fit_requested: bool,
    whiteboard_edit_focus: bool,
    pending_whiteboard_save: Option<(String, String)>,
    graph_open: bool,
    graph_loaded: bool,
    graph_nodes: Vec<GraphNode>,
    graph_edges: Vec<(usize, usize)>,
    graph_pan: egui::Vec2,
    graph_zoom: f32,
    graph_fit_requested: bool,
    graph_drag: Option<egui::Pos2>,
    markdown_open: bool,
    markdown_text: String,
    markdown_error: Option<String>,
    markdown_focus: bool,
    markdown_copied: bool,
    bookmark_modal: Option<BookmarkModal>,
    video_modal: Option<VideoModal>,
    database_options_modal: Option<DatabaseOptionsModal>,
    database_relation_modal: Option<DatabaseRelationModal>,
    page_embed_modal: Option<PageEmbedModal>,
    open_page_request: Option<String>,
    shortcuts_open: bool,
    ai_open: bool,
    ai_settings_open: bool,
    ai_loaded: bool,
    ai_config: AiConfig,
    ai_models: Vec<String>,
    ai_models_loading: bool,
    ai_models_error: Option<String>,
    ai_question: String,
    ai_answer: String,
    ai_sources: Vec<AiCitation>,
    ai_asking: bool,
    ai_indexing: bool,
    ai_status: Option<String>,
    ai_index_progress: Option<(usize, usize)>,
    ai_focus_pending: bool,
    notice: Option<(String, Instant)>,
    split_open: bool,
    split_note_id: Option<String>,
    split_loading: Option<String>,
    split_editor: Option<Editor>,
    split_dirty: bool,
    split_saving: bool,
    split_pending_save: Option<(String, String)>,
    split_last_edit: Option<Instant>,
    split_focused_block: Option<NodePath>,
    split_focused_range: Option<(usize, usize)>,
    split_focused_rect: Option<egui::Rect>,
    split_pending_focus: Option<NodePath>,
    split_error: Option<String>,
    split_ratio: f32,
    find_open: bool,
    find_query: String,
    find_replace: String,
    find_case_sensitive: bool,
    find_index: usize,
    find_focus_pending: bool,
    search_last_edit: Option<Instant>,
    search_sent: String,
    archived: Vec<NoteSummary>,
    show_archive: bool,
    auto_lock_minutes: i64,
    theme_mode: String,
    accent: String,
    density: String,
    page_width: String,
    editor_font: String,
    typeface: String,
    true_black: bool,
    background_style: String,
    corner_style: String,
    reduce_motion: bool,
    accent_pending: Option<String>,
    settings_open: bool,
    appearance_dirty: bool,
    sync_open: bool,
    sync_running: bool,
    sync_local_host: String,
    sync_port: u16,
    sync_peers: Vec<SyncPeerInfo>,
    sync_last_sync_at: Option<u64>,
    sync_enabled_setting: bool,
    sync_armed: bool,
    sync_host_input: String,
    sync_port_input: String,
    sync_last_poll: Option<Instant>,
    restore_open: bool,
    restore_path: String,
    restore_secret: String,
    restore_confirm: bool,
    restore_focus_pending: bool,
    file_picker: Option<FilePickerState>,
    trash_undo: Option<(String, String, Instant)>,
    update_checking: bool,
    update_status: Option<UpdateStatusInfo>,
    update_channel: String,
    update_downloading: bool,
    update_path: Option<String>,
    note_layout: NoteLayout,
    note_sort: NoteSort,
    palette_open: bool,
    palette_query: String,
    palette_selection: usize,
    palette_focus_pending: bool,
    palette_last_edit: Option<Instant>,
    palette_sent: String,
    last_activity: Instant,
    sidebar_open: bool,
    show_all_home: bool,
    pending_delete: Option<String>,
    folders: Vec<FolderSummary>,
    active_folder: Option<String>,
    tags: Vec<TagSummary>,
    active_tag: Option<String>,
    tag_editor_note: Option<String>,
    tag_editor_focus_pending: bool,
    tag_input: String,
    new_folder_open: bool,
    new_folder_name: String,
    new_folder_parent: Option<String>,
    renaming_folder: Option<(String, String)>,
    rename_folder_name: String,
    mnemonic: Option<String>,
    glow_texture: egui::TextureHandle,
    started_at: Instant,
    initialized_known: bool,
    gate_form_visible: bool,
    gate_focus_pending: bool,
}

impl EnclaveApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::brand::install(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let glow_texture = crate::brand::load_glow(&cc.egui_ctx);
        let app_dir = crate::core_worker::default_app_dir();
        Self {
            worker: CoreWorker::spawn(app_dir, cc.egui_ctx.clone()),
            screen: Screen::Locked,
            initialized: false,
            busy: true,
            error: None,
            password: String::new(),
            confirm: String::new(),
            gate_reset: false,
            recovery_input: String::new(),
            notes: Vec::new(),
            selected: None,
            editor: None,
            loading_note: None,
            dirty: false,
            saving: false,
            pending_save: None,
            last_edit: None,
            title_edit: String::new(),
            title_note_id: None,
            title_dirty: false,
            title_in_flight: None,
            title_last_edit: None,
            focused_block: None,
            focused_range: None,
            focused_rect: None,
            block_rects: Vec::new(),
            block_drag: None,
            block_insert: None,
            pending_focus: None,
            slash: None,
            page_link: None,
            new_title: String::new(),
            new_note_template: NoteTemplate::Blank,
            templates: Vec::new(),
            new_note_user_template: None,
            save_template_open: false,
            save_template_name: String::new(),
            save_template_json: None,
            save_template_focus_pending: false,
            composer_open: false,
            composer_focus: false,
            search_query: String::new(),
            search_results: Vec::new(),
            backlinks: Vec::new(),
            backlinks_title: String::new(),
            outline_open: true,
            page_icon: String::new(),
            icon_search: String::new(),
            icon_error: None,
            page_cover: String::new(),
            meta_open: false,
            whiteboard_mode: false,
            whiteboard: Vec::new(),
            whiteboard_dirty: false,
            whiteboard_saving: false,
            whiteboard_last_edit: None,
            whiteboard_pan: egui::Vec2::ZERO,
            whiteboard_zoom: 1.0,
            whiteboard_selected: None,
            whiteboard_drag: None,
            whiteboard_edit: None,
            whiteboard_embed_picker: None,
            whiteboard_tool: "select".to_owned(),
            whiteboard_presenting: None,
            whiteboard_export: None,
            whiteboard_export_rx: None,
            whiteboard_fit_requested: false,
            whiteboard_edit_focus: false,
            pending_whiteboard_save: None,
            graph_open: false,
            graph_loaded: false,
            graph_nodes: Vec::new(),
            graph_edges: Vec::new(),
            graph_pan: egui::Vec2::ZERO,
            graph_zoom: 1.0,
            graph_fit_requested: false,
            graph_drag: None,
            markdown_open: false,
            markdown_text: String::new(),
            markdown_error: None,
            markdown_focus: false,
            markdown_copied: false,
            bookmark_modal: None,
            video_modal: None,
            database_options_modal: None,
            database_relation_modal: None,
            page_embed_modal: None,
            open_page_request: None,
            shortcuts_open: false,
            ai_open: false,
            ai_settings_open: false,
            ai_loaded: false,
            ai_config: AiConfig::default(),
            ai_models: Vec::new(),
            ai_models_loading: false,
            ai_models_error: None,
            ai_question: String::new(),
            ai_answer: String::new(),
            ai_sources: Vec::new(),
            ai_asking: false,
            ai_indexing: false,
            ai_status: None,
            ai_index_progress: None,
            ai_focus_pending: false,
            notice: None,
            split_open: false,
            split_note_id: None,
            split_loading: None,
            split_editor: None,
            split_dirty: false,
            split_saving: false,
            split_pending_save: None,
            split_last_edit: None,
            split_focused_block: None,
            split_focused_range: None,
            split_focused_rect: None,
            split_pending_focus: None,
            split_error: None,
            split_ratio: 0.5,
            find_open: false,
            find_query: String::new(),
            find_replace: String::new(),
            find_case_sensitive: false,
            find_index: 0,
            find_focus_pending: false,
            search_last_edit: None,
            search_sent: String::new(),
            archived: Vec::new(),
            show_archive: false,
            auto_lock_minutes: 5,
            theme_mode: "dark".to_owned(),
            accent: "violet".to_owned(),
            density: "normal".to_owned(),
            page_width: "wide".to_owned(),
            editor_font: "normal".to_owned(),
            typeface: "inter".to_owned(),
            true_black: false,
            background_style: "matte".to_owned(),
            corner_style: "standard".to_owned(),
            reduce_motion: false,
            accent_pending: None,
            settings_open: false,
            appearance_dirty: false,
            sync_open: false,
            sync_running: false,
            sync_local_host: String::new(),
            sync_port: 0,
            sync_peers: Vec::new(),
            sync_last_sync_at: None,
            sync_enabled_setting: false,
            sync_armed: false,
            sync_host_input: String::new(),
            sync_port_input: String::new(),
            sync_last_poll: None,
            restore_open: false,
            restore_path: String::new(),
            restore_secret: String::new(),
            restore_confirm: false,
            restore_focus_pending: false,
            file_picker: None,
            trash_undo: None,
            update_checking: false,
            update_status: None,
            update_channel: "stable".to_owned(),
            update_downloading: false,
            update_path: None,
            note_layout: NoteLayout::List,
            note_sort: NoteSort::Updated,
            palette_open: false,
            palette_query: String::new(),
            palette_selection: 0,
            palette_focus_pending: false,
            palette_last_edit: None,
            palette_sent: String::new(),
            last_activity: Instant::now(),
            sidebar_open: true,
            show_all_home: false,
            pending_delete: None,
            folders: Vec::new(),
            active_folder: None,
            tags: Vec::new(),
            active_tag: None,
            tag_editor_note: None,
            tag_editor_focus_pending: false,
            tag_input: String::new(),
            new_folder_open: false,
            new_folder_name: String::new(),
            new_folder_parent: None,
            renaming_folder: None,
            rename_folder_name: String::new(),
            mnemonic: None,
            glow_texture,
            started_at: Instant::now(),
            initialized_known: false,
            gate_form_visible: false,
            gate_focus_pending: false,
        }
    }

    fn clear_secrets(&mut self) {
        self.password.zeroize();
        self.confirm.zeroize();
        self.recovery_input.zeroize();
        self.password.clear();
        self.confirm.clear();
        self.recovery_input.clear();
    }

    fn gate_ready(&self) -> bool {
        !self.busy
            && !self.password.is_empty()
            && if self.gate_reset {
                !self.recovery_input.trim().is_empty() && self.password == self.confirm
            } else {
                self.initialized || self.password == self.confirm
            }
    }

    fn submit_gate(&mut self) {
        if self.busy {
            return;
        }
        if self.gate_reset {
            if self.recovery_input.trim().is_empty() {
                self.error = Some("Enter your 12-word recovery phrase.".to_owned());
                return;
            }
            if self.password.is_empty() {
                self.error = Some("Choose a new password.".to_owned());
                return;
            }
            if self.password != self.confirm {
                self.error = Some("The passwords do not match.".to_owned());
                return;
            }
            self.error = None;
            self.busy = true;
            self.worker.send(Command::ResetPassword {
                mnemonic: self.recovery_input.clone(),
                new_password: self.password.clone(),
            });
            return;
        }
        if self.password.is_empty() {
            self.error = Some("Enter a password.".to_owned());
            return;
        }
        if !self.initialized && self.password != self.confirm {
            self.error = Some("The passwords do not match.".to_owned());
            return;
        }
        self.error = None;
        self.busy = true;
        if self.initialized {
            self.worker.send(Command::Unlock(self.password.clone()));
        } else {
            self.worker
                .send(Command::CreateVault(self.password.clone()));
        }
    }

    fn clear_mnemonic(&mut self) {
        if let Some(mut mnemonic) = self.mnemonic.take() {
            mnemonic.zeroize();
        }
    }

    fn clear_title_state(&mut self) {
        self.title_edit.clear();
        self.title_note_id = None;
        self.title_dirty = false;
        self.title_in_flight = None;
        self.title_last_edit = None;
    }

    fn flush_title(&mut self) {
        if self.title_in_flight.is_some() || !self.title_dirty {
            return;
        }
        let Some(id) = self.title_note_id.clone() else {
            return;
        };
        let title = self.title_edit.trim().to_owned();
        self.title_dirty = false;
        self.title_in_flight = Some(title.clone());
        self.worker.send(Command::RenameDocument { id, title });
    }

    fn mark_dirty(&mut self) {
        self.dirty = true;
        self.last_edit = Some(Instant::now());
    }

    fn save_selected(&mut self) {
        if self.saving || !self.dirty {
            return;
        }
        let (Some(id), Some(editor)) = (self.selected.clone(), self.editor.as_ref()) else {
            return;
        };
        self.saving = true;
        self.dirty = false;
        let json = editor.to_json_string();
        self.pending_save = Some((id.clone(), json.clone()));
        self.worker.send(Command::SaveDoc {
            document_id: id,
            json,
        });
    }

    fn save_whiteboard(&mut self) {
        if !self.whiteboard_dirty || self.whiteboard_saving {
            return;
        }
        let Some(id) = self.selected.clone() else {
            return;
        };
        let doc = WhiteboardDoc {
            elements: self.whiteboard.clone(),
            extra: serde_json::Map::new(),
        };
        let Ok(json) = serde_json::to_string(&doc) else {
            return;
        };
        self.whiteboard_dirty = false;
        self.whiteboard_saving = true;
        self.pending_whiteboard_save = Some((id.clone(), json.clone()));
        self.worker.send(Command::SaveWhiteboard {
            document_id: id,
            json,
        });
    }

    fn save_split(&mut self) {
        if !self.split_dirty || self.split_saving {
            return;
        }
        let (Some(id), Some(editor)) = (self.split_note_id.clone(), self.split_editor.as_ref())
        else {
            return;
        };
        let json = editor.to_json_string();
        self.split_dirty = false;
        self.split_saving = true;
        self.split_pending_save = Some((id.clone(), json.clone()));
        self.worker.send(Command::SaveDoc {
            document_id: id,
            json,
        });
    }

    fn clear_split_pane(&mut self) {
        self.split_note_id = None;
        self.split_loading = None;
        self.split_editor = None;
        self.split_dirty = false;
        self.split_saving = false;
        self.split_pending_save = None;
        self.split_last_edit = None;
        self.split_focused_block = None;
        self.split_focused_range = None;
        self.split_focused_rect = None;
        self.split_pending_focus = None;
        self.split_error = None;
    }

    fn load_split_note(&mut self, id: String) {
        if self.selected.as_deref() == Some(id.as_str()) {
            return;
        }
        self.save_split();
        self.clear_split_pane();
        self.split_note_id = Some(id.clone());
        self.split_loading = Some(id.clone());
        self.worker.send(Command::LoadNote(id));
    }

    fn toggle_split_view(&mut self) {
        if self.split_open {
            self.close_split();
            return;
        }
        if self.editor.is_none() {
            return;
        }
        self.split_open = true;
        self.outline_open = false;
        if self.split_editor.is_none() && self.split_loading.is_none() {
            let next = self
                .notes
                .iter()
                .find(|note| self.selected.as_deref() != Some(note.id.as_str()))
                .map(|note| note.id.clone());
            if let Some(id) = next {
                self.load_split_note(id);
            }
        }
    }

    fn close_split(&mut self) {
        self.save_split();
        self.split_open = false;
        self.clear_split_pane();
    }

    fn save_before_switch(&mut self) {
        if self.saving || !self.dirty {
            return;
        }
        let (Some(id), Some(editor)) = (self.selected.clone(), self.editor.as_ref()) else {
            return;
        };
        self.saving = true;
        self.dirty = false;
        let json = editor.to_json_string();
        self.pending_save = Some((id.clone(), json.clone()));
        self.worker.send(Command::SaveDoc {
            document_id: id,
            json,
        });
    }

    fn lock_now(&mut self) {
        self.flush_title();
        self.save_selected();
        self.save_whiteboard();
        self.save_split();
        self.split_open = false;
        if let Some(value) = self.accent_pending.take() {
            self.worker.send(Command::SetAppearance {
                key: "desktop_accent".to_owned(),
                value,
            });
        }
        self.shortcuts_open = false;
        self.notice = None;
        self.whiteboard_tool = "select".to_owned();
        self.whiteboard_presenting = None;
        self.whiteboard_export = None;
        self.whiteboard_export_rx = None;
        self.busy = true;
        self.worker.send(Command::Lock);
    }

    fn open_sync(&mut self) {
        self.sync_open = true;
        self.sync_last_poll = None;
        self.worker.send(Command::SyncStatus);
    }

    fn export_open_page_markdown(&mut self) {
        let Some(doc) = self.editor.as_ref().map(|editor| editor.doc().clone()) else {
            self.notice = Some(("Open a page to export Markdown".to_owned(), Instant::now()));
            return;
        };
        let title = self
            .selected
            .as_ref()
            .and_then(|id| self.notes.iter().find(|note| &note.id == id))
            .map(|note| note.title.as_str())
            .unwrap_or("note");
        let filename = export_markdown_filename(title);
        self.worker.send(Command::ExportMarkdown {
            filename: filename.clone(),
            text: crate::markdown::to_markdown(&doc),
        });
        self.notice = Some((format!("Exporting {filename}…"), Instant::now()));
    }

    fn export_open_page_html(&mut self) {
        let Some(doc) = self.editor.as_ref().map(|editor| editor.doc().clone()) else {
            self.notice = Some(("Open a page to export HTML".to_owned(), Instant::now()));
            return;
        };
        let title = self
            .selected
            .as_ref()
            .and_then(|id| self.notes.iter().find(|note| &note.id == id))
            .map(|note| note.title.as_str())
            .unwrap_or("note");
        let filename = export_html_filename(title);
        self.worker.send(Command::ExportMarkdown {
            filename: filename.clone(),
            text: crate::markdown::to_html(&doc, title),
        });
        self.notice = Some((format!("Exporting {filename}…"), Instant::now()));
    }

    fn open_restore(&mut self) {
        self.restore_open = true;
        self.restore_path.clear();
        self.restore_secret.zeroize();
        self.restore_secret.clear();
        self.restore_confirm = false;
        self.restore_focus_pending = true;
    }

    /// Clear all unlocked-vault UI state after the core locks (manual lock,
    /// auto-lock, or a completed restore). Shared by `Event::Locked` and
    /// `Event::Restored`.
    fn reset_to_locked_state(&mut self) {
        self.screen = Screen::Locked;
        self.notes.clear();
        self.selected = None;
        self.editor = None;
        self.loading_note = None;
        self.search_query.clear();
        self.search_results.clear();
        self.archived.clear();
        self.show_archive = false;
        self.graph_open = false;
        self.markdown_open = false;
        self.markdown_error = None;
        self.markdown_copied = false;
        self.bookmark_modal = None;
        self.video_modal = None;
        self.database_options_modal = None;
        self.database_relation_modal = None;
        self.page_embed_modal = None;
        self.folders.clear();
        self.active_folder = None;
        self.tags.clear();
        self.active_tag = None;
        self.tag_editor_note = None;
        self.tag_input.clear();
        self.ai_open = false;
        self.ai_settings_open = false;
        self.ai_loaded = false;
        self.ai_models.clear();
        self.ai_models_loading = false;
        self.ai_models_error = None;
        self.ai_question.clear();
        self.ai_answer.clear();
        self.ai_sources.clear();
        self.ai_asking = false;
        self.ai_indexing = false;
        self.ai_status = None;
        self.ai_index_progress = None;
        self.ai_focus_pending = false;
        self.ai_config.api_key.clear();
        self.new_folder_open = false;
        self.new_folder_parent = None;
        self.renaming_folder = None;
        self.clear_title_state();
        self.dirty = false;
        self.saving = false;
        self.pending_save = None;
        self.last_edit = None;
        self.focused_block = None;
        self.focused_range = None;
        self.focused_rect = None;
        self.block_rects.clear();
        self.block_drag = None;
        self.block_insert = None;
        self.pending_focus = None;
        self.page_icon.clear();
        self.page_cover.clear();
        self.meta_open = false;
        self.icon_error = None;
        self.templates.clear();
        self.new_note_user_template = None;
        self.save_template_open = false;
        self.save_template_name.clear();
        self.save_template_json = None;
        self.find_open = false;
        self.find_query.clear();
        self.find_replace.clear();
        self.find_case_sensitive = false;
        self.find_index = 0;
        self.find_focus_pending = false;
        self.whiteboard_mode = false;
        self.whiteboard.clear();
        self.whiteboard_dirty = false;
        self.whiteboard_selected = None;
        self.whiteboard_edit_focus = false;
        self.whiteboard_tool = "select".to_owned();
        self.whiteboard_embed_picker = None;
        self.slash = None;
        self.page_link = None;
        self.sync_open = false;
        self.sync_running = false;
        self.sync_local_host.clear();
        self.sync_port = 0;
        self.sync_peers.clear();
        self.sync_last_sync_at = None;
        self.sync_armed = false;
        self.sync_last_poll = None;
        self.restore_open = false;
        self.restore_path.clear();
        self.restore_secret.zeroize();
        self.restore_secret.clear();
        self.restore_confirm = false;
        self.restore_focus_pending = false;
        self.file_picker = None;
        self.trash_undo = None;
        self.settings_open = false;
        self.shortcuts_open = false;
        self.composer_open = false;
        self.update_checking = false;
        self.update_downloading = false;
        self.update_status = None;
        self.update_path = None;
        self.clear_secrets();
        self.clear_mnemonic();
        self.gate_reset = false;
        self.gate_form_visible = true;
        self.gate_focus_pending = true;
        self.busy = false;
        self.error = None;
    }

    fn open_composer(&mut self) {
        self.composer_open = true;
        self.composer_focus = true;
        self.new_title.clear();
        self.new_note_template = NoteTemplate::Blank;
        self.new_note_user_template = None;
    }

    fn open_graph(&mut self) {
        self.go_home();
        self.graph_open = true;
        self.graph_loaded = false;
        self.graph_nodes.clear();
        self.graph_edges.clear();
        self.graph_pan = egui::Vec2::ZERO;
        self.graph_zoom = 1.0;
        self.graph_drag = None;
        self.graph_fit_requested = true;
        self.worker.send(Command::LoadGraph);
    }

    fn select_note(&mut self, id: String) {
        if self.selected.as_deref() == Some(id.as_str()) && self.editor.is_some() {
            return;
        }
        if self.split_note_id.as_deref() == Some(id.as_str()) {
            self.save_split();
            self.clear_split_pane();
        }
        self.graph_open = false;
        self.markdown_open = false;
        self.find_open = false;
        self.find_index = 0;
        self.markdown_error = None;
        self.markdown_copied = false;
        self.bookmark_modal = None;
        self.video_modal = None;
        self.database_options_modal = None;
        self.database_relation_modal = None;
        self.page_embed_modal = None;
        self.save_whiteboard();
        self.flush_title();
        self.save_before_switch();
        self.clear_title_state();
        self.selected = Some(id.clone());
        self.editor = None;
        self.loading_note = Some(id.clone());
        self.focused_block = None;
        self.focused_range = None;
        self.focused_rect = None;
        self.block_rects.clear();
        self.block_drag = None;
        self.block_insert = None;
        self.pending_focus = None;
        self.slash = None;
        self.page_link = None;
        self.busy = true;
        self.worker.send(Command::LoadNote(id));
    }

    /// Apply a sidebar click after the panel closure has released its borrows.
    /// Leave the editor and return to the dashboard, flushing pending edits.
    fn go_home(&mut self) {
        self.save_whiteboard();
        self.flush_title();
        self.save_before_switch();
        self.clear_title_state();
        self.selected = None;
        self.editor = None;
        self.loading_note = None;
        self.show_archive = false;
        self.save_split();
        self.split_open = false;
        self.clear_split_pane();
        self.graph_open = false;
        self.markdown_open = false;
        self.markdown_error = None;
        self.markdown_copied = false;
        self.bookmark_modal = None;
        self.video_modal = None;
        self.database_options_modal = None;
        self.database_relation_modal = None;
        self.page_embed_modal = None;
        self.active_folder = None;
        self.active_tag = None;
        self.page_icon.clear();
        self.page_cover.clear();
        self.meta_open = false;
        self.icon_error = None;
        self.whiteboard_mode = false;
        self.whiteboard.clear();
        self.whiteboard_dirty = false;
        self.whiteboard_selected = None;
        self.whiteboard_edit_focus = false;
        self.whiteboard_tool = "select".to_owned();
        self.whiteboard_embed_picker = None;
        self.whiteboard_presenting = None;
        self.whiteboard_export = None;
        self.whiteboard_export_rx = None;
        self.slash = None;
        self.page_link = None;
        self.focused_rect = None;
        self.block_rects.clear();
        self.block_drag = None;
        self.block_insert = None;
        self.pending_focus = None;
        self.dirty = false;
        self.saving = false;
        self.pending_save = None;
        self.last_edit = None;
        self.focused_block = None;
        self.focused_range = None;
    }

    fn go_trash(&mut self) {
        self.save_whiteboard();
        self.flush_title();
        self.save_before_switch();
        self.clear_title_state();
        self.selected = None;
        self.editor = None;
        self.loading_note = None;
        self.show_archive = true;
        self.save_split();
        self.split_open = false;
        self.clear_split_pane();
        self.graph_open = false;
        self.markdown_open = false;
        self.markdown_error = None;
        self.markdown_copied = false;
        self.bookmark_modal = None;
        self.video_modal = None;
        self.database_options_modal = None;
        self.database_relation_modal = None;
        self.page_embed_modal = None;
        self.page_icon.clear();
        self.page_cover.clear();
        self.meta_open = false;
        self.icon_error = None;
        self.whiteboard_mode = false;
        self.whiteboard.clear();
        self.whiteboard_dirty = false;
        self.whiteboard_selected = None;
        self.whiteboard_edit_focus = false;
        self.whiteboard_tool = "select".to_owned();
        self.whiteboard_embed_picker = None;
        self.whiteboard_presenting = None;
        self.whiteboard_export = None;
        self.whiteboard_export_rx = None;
        self.slash = None;
        self.page_link = None;
        self.focused_rect = None;
        self.block_rects.clear();
        self.block_drag = None;
        self.block_insert = None;
        self.pending_focus = None;
        self.busy = true;
        self.worker.send(Command::ListArchived);
    }

    fn play_journal(&mut self) {
        let today = jiff::Timestamp::now()
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .date();
        let title = format!(
            "{:04}-{:02}-{:02}",
            today.year(),
            today.month(),
            today.day()
        );
        self.show_archive = false;
        self.active_folder = None;
        self.active_tag = None;
        self.busy = true;
        self.worker.send(Command::FindOrCreateNote(title));
    }

    /// Apply a sidebar click after the panel closure has released its borrows.
    fn apply_home_intent(&mut self, intent: HomeIntent) {
        match intent {
            HomeIntent::Home => self.go_home(),
            HomeIntent::Search => {
                self.palette_open = true;
                self.palette_focus_pending = true;
                self.palette_query.clear();
                self.palette_selection = 0;
            }
            HomeIntent::Graph => self.open_graph(),
            HomeIntent::Ai => self.open_ai(),
            HomeIntent::Trash => self.go_trash(),
            HomeIntent::NewNote => {
                self.show_archive = false;
                self.active_folder = None;
                self.active_tag = None;
                self.open_composer();
            }
            HomeIntent::Journal => self.play_journal(),
            HomeIntent::ShowAll => self.show_all_home = true,
            HomeIntent::Settings => self.settings_open = !self.settings_open,
            HomeIntent::Sync => self.open_sync(),
            HomeIntent::Select(id) => self.select_note(id),
            HomeIntent::ToggleFavorite(id) => {
                self.busy = true;
                self.worker.send(Command::ToggleFavorite(id));
            }
            HomeIntent::Archive(id) => {
                if self.selected.as_deref() == Some(id.as_str()) {
                    // Autosave before the note leaves the live list, so an
                    // unsaved edit is not silently discarded by archiving.
                    self.save_before_switch();
                    self.selected = None;
                    self.editor = None;
                    self.clear_title_state();
                }
                let title = self
                    .notes
                    .iter()
                    .find(|note| note.id == id)
                    .map(|note| note.title.clone())
                    .unwrap_or_default();
                self.busy = true;
                self.worker.send(Command::ArchiveNote(id.clone()));
                self.trash_undo = Some((id, title, Instant::now()));
            }
            HomeIntent::SelectFolder(folder) => {
                self.graph_open = false;
                self.active_folder = folder;
            }
            HomeIntent::SelectTag(tag) => {
                self.graph_open = false;
                self.active_tag = tag;
            }
            HomeIntent::EditTags(id) => {
                self.tag_input = self
                    .notes
                    .iter()
                    .find(|note| note.id == id)
                    .map(|note| note.tags.join(", "))
                    .unwrap_or_default();
                self.tag_editor_note = Some(id);
                self.tag_editor_focus_pending = true;
            }
            HomeIntent::NewFolder => {
                self.new_folder_open = true;
                self.new_folder_parent = None;
                self.new_folder_name.clear();
            }
            HomeIntent::NewSubfolder(parent_id) => {
                self.new_folder_open = true;
                self.new_folder_parent = Some(parent_id);
                self.new_folder_name.clear();
            }
            HomeIntent::RenameFolderStart { id, name } => {
                self.renaming_folder = Some((id, name.clone()));
                self.rename_folder_name = name;
            }
            HomeIntent::MoveFolder { id, parent_id } => {
                self.busy = true;
                self.worker.send(Command::MoveFolder { id, parent_id });
            }
            HomeIntent::DeleteFolder(id) => {
                if self.active_folder.as_deref() == Some(id.as_str()) {
                    self.active_folder = None;
                }
                self.busy = true;
                self.worker.send(Command::DeleteFolder(id));
            }
            HomeIntent::Move { id, folder_id } => {
                self.busy = true;
                self.worker.send(Command::MoveNote { id, folder_id });
            }
        }
    }

    fn note_matches_home_filters(&self, note: &NoteSummary) -> bool {
        self.active_folder
            .as_ref()
            .is_none_or(|folder| note.folder_id.as_deref() == Some(folder.as_str()))
            && self
                .active_tag
                .as_ref()
                .is_none_or(|tag| note.tags.iter().any(|note_tag| note_tag == tag))
    }

    fn search_hit_matches_home_filters(&self, hit: &SearchHit) -> bool {
        self.notes
            .iter()
            .find(|note| note.id == hit.id)
            .is_some_and(|note| self.note_matches_home_filters(note))
    }

    /// Live pages matching the active folder/tag filters, in the chosen order.
    fn visible_notes(&self) -> Vec<&NoteSummary> {
        let mut visible: Vec<&NoteSummary> = self
            .notes
            .iter()
            .filter(|note| self.note_matches_home_filters(note))
            .collect();
        match self.note_sort {
            NoteSort::Updated => visible.sort_by(|a, b| b.updated_at.cmp(&a.updated_at)),
            NoteSort::Title => visible.sort_by_key(|note| note.title.to_lowercase()),
            NoteSort::Created => visible.sort_by(|a, b| b.created_at.cmp(&a.created_at)),
        }
        visible
    }

    fn palette_items(&self) -> Vec<(PaletteItem, String)> {
        let query = self.palette_query.trim();
        let mut items: Vec<(PaletteItem, String)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        if query.is_empty() {
            for note in self.visible_notes().iter().take(8) {
                seen.insert(note.id.clone());
                items.push((
                    PaletteItem::Note(note.id.clone()),
                    format!("Open page · {}", note.title),
                ));
            }
        } else {
            for hit in self
                .search_results
                .iter()
                .filter(|hit| self.search_hit_matches_home_filters(hit))
            {
                if !seen.insert(hit.id.clone()) {
                    continue;
                }
                let label = if hit.snippet.is_empty() {
                    format!("Open page · {}", hit.title)
                } else {
                    format!(
                        "Open page · {}  —  {}",
                        hit.title,
                        clip_text(&hit.snippet, 44)
                    )
                };
                items.push((PaletteItem::Note(hit.id.clone()), label));
            }
            for note in self.visible_notes() {
                if seen.contains(&note.id) {
                    continue;
                }
                if palette_matches(&note.title, query)
                    || note.tags.iter().any(|tag| palette_matches(tag, query))
                {
                    seen.insert(note.id.clone());
                    let tags = if note.tags.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "  {}",
                            note.tags
                                .iter()
                                .map(|tag| format!("#{tag}"))
                                .collect::<Vec<_>>()
                                .join(" ")
                        )
                    };
                    items.push((
                        PaletteItem::Note(note.id.clone()),
                        format!("Open page · {}{}", note.title, tags),
                    ));
                }
            }
        }

        let archive_label = if self.show_archive {
            "Hide trash"
        } else {
            "Show trash"
        };
        let settings_label = if self.settings_open {
            "Close settings"
        } else {
            "Open settings"
        };
        let split_label = if self.split_open {
            "Close split view"
        } else {
            "Open split view"
        };
        let theme_label = if self.theme_mode == "light" {
            "Switch to dark theme"
        } else {
            "Switch to light theme"
        };
        let actions = [
            (PaletteItem::NewNote, "New page"),
            (PaletteItem::NewFolder, "New folder"),
            (PaletteItem::FindInPage, "Find in page"),
            (PaletteItem::Graph, "Graph view"),
            (PaletteItem::Ai, "Ask AI"),
            (PaletteItem::SyncDevices, "Sync devices"),
            (PaletteItem::ToggleArchive, archive_label),
            (PaletteItem::ImportMarkdown, "Import Markdown file"),
            (PaletteItem::ExportMarkdown, "Export page as Markdown"),
            (PaletteItem::ExportHtml, "Export page as HTML"),
            (PaletteItem::BackupVault, "Back up vault"),
            (PaletteItem::RestoreBackup, "Restore from backup"),
            (PaletteItem::CheckUpdates, "Check for updates"),
            (PaletteItem::Settings, settings_label),
            (PaletteItem::Shortcuts, "Keyboard shortcuts"),
            (PaletteItem::Split, split_label),
            (PaletteItem::Theme, theme_label),
            (PaletteItem::Lock, "Lock vault"),
        ];
        for (item, label) in actions {
            if palette_matches(label, query) {
                items.push((item, label.to_owned()));
            }
        }
        items.truncate(24);
        items
    }

    fn run_palette_item(&mut self, item: PaletteItem) {
        self.palette_open = false;
        self.palette_query.clear();
        self.palette_selection = 0;
        match item {
            PaletteItem::NewNote => self.open_composer(),
            PaletteItem::NewFolder => {
                self.new_folder_open = true;
                self.new_folder_parent = None;
                self.new_folder_name.clear();
            }
            PaletteItem::FindInPage => self.open_find(),
            PaletteItem::Graph => self.open_graph(),
            PaletteItem::Ai => self.open_ai(),
            PaletteItem::SyncDevices => self.open_sync(),
            PaletteItem::ToggleArchive => {
                self.show_archive = !self.show_archive;
                if self.show_archive {
                    self.worker.send(Command::ListArchived);
                }
            }
            PaletteItem::ImportMarkdown => self.native_import_markdown(),
            PaletteItem::ExportMarkdown => self.export_open_page_markdown(),
            PaletteItem::ExportHtml => self.export_open_page_html(),
            PaletteItem::BackupVault => {
                self.busy = true;
                self.worker.send(Command::BackupVault);
            }
            PaletteItem::RestoreBackup => self.open_restore(),
            PaletteItem::CheckUpdates => {
                self.settings_open = true;
                self.update_checking = true;
                self.update_status = None;
                self.update_path = None;
                self.error = None;
                self.worker.send(Command::CheckUpdate);
            }
            PaletteItem::Settings => self.settings_open = !self.settings_open,
            PaletteItem::Shortcuts => self.shortcuts_open = true,
            PaletteItem::Split => self.toggle_split_view(),
            PaletteItem::Theme => {
                let next = if self.theme_mode == "light" {
                    "dark"
                } else {
                    "light"
                };
                self.theme_mode = next.to_owned();
                self.appearance_dirty = true;
                self.worker.send(Command::SetAppearance {
                    key: "desktop_theme".to_owned(),
                    value: next.to_owned(),
                });
            }
            PaletteItem::Lock => self.lock_now(),
            PaletteItem::Note(id) => self.select_note(id),
        }
    }

    fn palette_ui(&mut self, ctx: &egui::Context) {
        let items = self.palette_items();
        if self.palette_selection >= items.len() {
            self.palette_selection = items.len().saturating_sub(1);
        }
        let mut execute = None;
        let mut close = false;
        egui::Window::new("Command palette")
            .id(egui::Id::unique("command-palette"))
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 84.0))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .default_width(540.0)
            .min_width(540.0)
            .frame(
                egui::Frame::window(&ctx.global_style())
                    .inner_margin(egui::Margin::symmetric(14, 12)),
            )
            .show(ctx, |ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.palette_query)
                        .hint_text("Type a command or page…")
                        .desired_width(f32::INFINITY),
                );
                if self.palette_focus_pending {
                    response.request_focus();
                    self.palette_focus_pending = false;
                }
                if response.changed() {
                    self.palette_selection = 0;
                    if self.palette_query.trim().is_empty() {
                        self.search_results.clear();
                        self.palette_sent.clear();
                        self.palette_last_edit = None;
                    } else {
                        self.palette_last_edit = Some(Instant::now());
                    }
                }
                if let Some(last) = self.palette_last_edit {
                    let query = self.palette_query.trim().to_owned();
                    if last.elapsed() >= Duration::from_millis(150) {
                        self.palette_last_edit = None;
                        if query != self.palette_sent {
                            self.palette_sent = query.clone();
                            self.worker.send(Command::Search(query));
                        }
                    } else {
                        ui.ctx().request_repaint_after(Duration::from_millis(150));
                    }
                }
                if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
                if ui.input(|input| input.key_pressed(egui::Key::ArrowDown)) && !items.is_empty() {
                    self.palette_selection = (self.palette_selection + 1) % items.len();
                }
                if ui.input(|input| input.key_pressed(egui::Key::ArrowUp)) && !items.is_empty() {
                    self.palette_selection =
                        (self.palette_selection + items.len() - 1) % items.len();
                }
                if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    if let Some((item, _)) = items.get(self.palette_selection) {
                        execute = Some(item.clone());
                    }
                }
                ui.add_space(4.0);
                if items.is_empty() {
                    ui.weak("No matching commands.");
                }
                for (index, (item, label)) in items.iter().enumerate() {
                    let selected = index == self.palette_selection;
                    if ui.selectable_label(selected, label).clicked() {
                        execute = Some(item.clone());
                    }
                }
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("↑↓ move · Enter run · Esc close")
                        .small()
                        .color(ui.muted()),
                );
            });
        if let Some(item) = execute {
            self.run_palette_item(item);
        }
        if close {
            self.palette_open = false;
            self.palette_query.clear();
            self.palette_selection = 0;
        }
    }

    fn load_selected(&mut self) {
        if self.loading_note.is_some() || self.editor.is_some() {
            return;
        }
        if let Some(id) = self.selected.clone() {
            self.loading_note = Some(id.clone());
            self.busy = true;
            self.worker.send(Command::LoadNote(id));
        }
    }

    fn editor_tools(&mut self, ui: &mut egui::Ui) {
        if self.editor.is_none() || self.whiteboard_mode || self.graph_open {
            return;
        }
        let mut undo = false;
        let mut redo = false;
        let mut save = false;
        let mut mark: Option<&'static str> = None;
        let mut list_type: Option<&'static str> = None;
        let mut table_action: Option<TableAction> = None;
        egui::Panel::bottom("editor-tools").show(ui, |ui| {
            ui.horizontal(|ui| {
                let can_undo = self.editor.as_ref().is_some_and(Editor::can_undo);
                let can_redo = self.editor.as_ref().is_some_and(Editor::can_redo);
                if ui
                    .add_enabled(can_undo, egui::Button::new("↶"))
                    .on_hover_text("Undo")
                    .accessible_name("Undo")
                    .clicked()
                {
                    undo = true;
                }
                if ui
                    .add_enabled(can_redo, egui::Button::new("↷"))
                    .on_hover_text("Redo")
                    .accessible_name("Redo")
                    .clicked()
                {
                    redo = true;
                }
                ui.separator();
                let table_dims = self
                    .editor
                    .as_ref()
                    .and_then(|editor| editor.table_dimensions());
                let can_table = self.focused_block.is_some();
                ui.add_enabled_ui(can_table, |ui| {
                    ui.menu_button("Table", |ui| {
                        if ui.button("Insert 2 × 2 table").clicked() {
                            table_action = Some(TableAction::Insert);
                            ui.close();
                        }
                        if let Some((rows, columns)) = table_dims {
                            ui.separator();
                            if ui.button("Add row below").clicked() {
                                table_action = Some(TableAction::AddRow);
                                ui.close();
                            }
                            if rows > 1 && ui.button("Delete row").clicked() {
                                table_action = Some(TableAction::DeleteRow);
                                ui.close();
                            }
                            if ui.button("Add column right").clicked() {
                                table_action = Some(TableAction::AddColumn);
                                ui.close();
                            }
                            if columns > 1 && ui.button("Delete column").clicked() {
                                table_action = Some(TableAction::DeleteColumn);
                                ui.close();
                            }
                            ui.separator();
                            if ui.button("Wider column").clicked() {
                                table_action = Some(TableAction::WidenColumn);
                                ui.close();
                            }
                            if ui.button("Narrower column").clicked() {
                                table_action = Some(TableAction::NarrowColumn);
                                ui.close();
                            }
                            if ui.button("Reset column widths").clicked() {
                                table_action = Some(TableAction::ResetColumnWidths);
                                ui.close();
                            }
                        }
                    })
                    .response
                    .on_hover_text("Table actions")
                    .accessible_name("Table actions");
                });
                ui.separator();
                let can_list = self.focused_block.is_some();
                if ui
                    .add_enabled(can_list, egui::Button::new("• List"))
                    .on_hover_text("Bullet list")
                    .accessible_name("Bullet list")
                    .clicked()
                {
                    list_type = Some("bulletList");
                }
                if ui
                    .add_enabled(can_list, egui::Button::new("1. List"))
                    .on_hover_text("Ordered list")
                    .accessible_name("Ordered list")
                    .clicked()
                {
                    list_type = Some("orderedList");
                }
                if ui
                    .add_enabled(can_list, egui::Button::new("☑ Task"))
                    .on_hover_text("Task list")
                    .accessible_name("Task list")
                    .clicked()
                {
                    list_type = Some("taskList");
                }
                ui.separator();
                let can_mark = self.focused_range.is_some_and(|(start, end)| start < end);
                if ui
                    .add_enabled(
                        can_mark,
                        egui::Button::new(egui::RichText::new("B").strong()),
                    )
                    .on_hover_text("Bold")
                    .accessible_name("Bold")
                    .clicked()
                {
                    mark = Some("bold");
                }
                if ui
                    .add_enabled(
                        can_mark,
                        egui::Button::new(egui::RichText::new("I").italics()),
                    )
                    .on_hover_text("Italic")
                    .accessible_name("Italic")
                    .clicked()
                {
                    mark = Some("italic");
                }
                if ui
                    .add_enabled(
                        can_mark,
                        egui::Button::new(egui::RichText::new("S").strikethrough()),
                    )
                    .on_hover_text("Strikethrough")
                    .accessible_name("Strikethrough")
                    .clicked()
                {
                    mark = Some("strike");
                }
                if ui
                    .add_enabled(
                        can_mark,
                        egui::Button::new(egui::RichText::new("</>").monospace()),
                    )
                    .on_hover_text("Inline code")
                    .accessible_name("Inline code")
                    .clicked()
                {
                    mark = Some("code");
                }
                ui.separator();
                if self.saving {
                    ui.label("Saving…");
                } else if self.dirty {
                    ui.label("● Unsaved");
                } else {
                    ui.weak("Saved");
                }
                if ui
                    .add_enabled(self.dirty && !self.saving, egui::Button::new("Save"))
                    .accessible_name("Save note")
                    .clicked()
                {
                    save = true;
                }
            });
        });

        if let Some(action) = table_action {
            let offset = self.focused_range.map(|(start, _)| start).unwrap_or(0);
            let mut changed = false;
            if let (Some(path), Some(editor)) = (self.focused_block.clone(), self.editor.as_mut()) {
                editor.set_selection(Selection::caret(path, offset));
                changed = match action {
                    TableAction::Insert => editor.insert_table(2, 2),
                    TableAction::AddRow => editor.add_table_row(),
                    TableAction::DeleteRow => editor.delete_table_row(),
                    TableAction::AddColumn => editor.add_table_column(),
                    TableAction::DeleteColumn => editor.delete_table_column(),
                    TableAction::WidenColumn => editor.resize_table_column(32),
                    TableAction::NarrowColumn => editor.resize_table_column(-32),
                    TableAction::ResetColumnWidths => editor.reset_table_column_widths(),
                };
                if changed {
                    self.pending_focus = Some(editor.selection().path.clone());
                }
            }
            if changed {
                self.mark_dirty();
            }
        }
        if let Some(list_type) = list_type {
            let offset = self.focused_range.map(|(start, _)| start).unwrap_or(0);
            let mut changed = false;
            if let (Some(path), Some(editor)) = (self.focused_block.clone(), self.editor.as_mut()) {
                editor.set_selection(Selection::caret(path, offset));
                changed = editor.set_list_type(list_type);
                if changed {
                    self.pending_focus = Some(editor.selection().path.clone());
                }
            }
            if changed {
                self.mark_dirty();
            }
        }
        if undo {
            if let Some(editor) = self.editor.as_mut() {
                if editor.undo() {
                    self.mark_dirty();
                }
            }
        }
        if redo {
            if let Some(editor) = self.editor.as_mut() {
                if editor.redo() {
                    self.mark_dirty();
                }
            }
        }
        if let Some(mark_type) = mark {
            if let (Some(path), Some((start, end))) =
                (self.focused_block.clone(), self.focused_range)
            {
                if start < end {
                    if let Some(editor) = self.editor.as_mut() {
                        editor.set_selection(Selection::range(path, start, end));
                        if editor.toggle_mark(ProseMirrorMark::new(mark_type)) {
                            self.mark_dirty();
                        }
                    }
                }
            }
        }
        if save {
            self.save_selected();
        }
    }

    fn apply_actions(&mut self, actions: Vec<EditorAction>) {
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let mut changed = false;
        let mut edit_bookmark = None;
        let mut edit_embed = None;
        let mut edit_options = None;
        let mut edit_relation = None;
        let had_actions = !actions.is_empty();
        let mut link_trigger: Option<(NodePath, usize, usize, String)> = None;
        for action in actions {
            let is_replace = matches!(&action, EditorAction::Replace { .. });
            changed |= match action {
                EditorAction::Replace { path, text } => {
                    let changed = replace_text_or_markdown_paste(editor, &path, &text);
                    self.slash = slash_state(editor, &path);
                    link_trigger = None;
                    if changed {
                        let selection = editor.selection();
                        if let Some(node) = editor.doc().node(&selection.path) {
                            if node.node_type == "paragraph" && selection.is_caret() {
                                link_trigger =
                                    page_link_trigger(&node.inline_text(), selection.head).map(
                                        |(start, query)| {
                                            (selection.path.clone(), start, selection.head, query)
                                        },
                                    );
                            }
                        }
                    }
                    // An input rule can wrap the paragraph in a list, which
                    // moves the text widget to a nested path; follow it so the
                    // caret stays in the block the user just started.
                    if changed
                        && editor.doc().node(&path).is_some_and(|node| {
                            matches!(
                                node.node_type.as_str(),
                                "bulletList" | "orderedList" | "taskList"
                            )
                        })
                    {
                        self.pending_focus = Some(editor.selection().path.clone());
                    }
                    changed
                }
                EditorAction::Split { path, offset } => {
                    editor.set_selection(Selection::caret(path, offset));
                    let changed = editor.split_block();
                    if changed {
                        self.pending_focus = Some(editor.selection().path.clone());
                    }
                    changed
                }
                EditorAction::MergeBackward { path } => {
                    editor.set_selection(Selection::caret(path, 0));
                    let changed = editor.delete_backward();
                    if changed {
                        self.pending_focus = Some(editor.selection().path.clone());
                    }
                    changed
                }
                EditorAction::ToggleTask { path } => {
                    editor.set_selection(Selection::caret(path, 0));
                    editor.toggle_task()
                }
                EditorAction::CycleCallout(path) => editor.cycle_callout(&path),
                EditorAction::ToggleToggle(path) => editor.toggle_toggle_block(&path),
                EditorAction::OpenPageEmbed(doc_id) => {
                    self.open_page_request = Some(doc_id);
                    false
                }
                EditorAction::EditPageEmbed(path) => {
                    edit_embed = Some(path);
                    false
                }
                EditorAction::UpdateDatabase { path, data } => editor.update_database(&path, &data),
                EditorAction::EditDatabaseOptions { path, column_id } => {
                    let database = editor
                        .doc()
                        .node(&path)
                        .and_then(|node| attr_str(node, "data"))
                        .and_then(crate::database::parse);
                    if let Some(column) = database.as_ref().and_then(|database| {
                        database
                            .columns
                            .iter()
                            .find(|column| column.id == column_id)
                    }) {
                        edit_options = Some((
                            path,
                            column_id,
                            column.name.clone(),
                            column.options.clone().unwrap_or_default(),
                            false,
                        ));
                    }
                    false
                }
                EditorAction::EditDatabaseRelation {
                    path,
                    row_index,
                    column_id,
                } => {
                    edit_relation = Some((path, row_index, column_id, false));
                    false
                }
                EditorAction::CreateLinkedDatabase { path } => {
                    let source = path.first().copied().and_then(|index| {
                        let node = editor.doc().content.get(index)?;
                        if attr_str(node, "sourceId").is_some_and(|id| !id.trim().is_empty()) {
                            return None;
                        }
                        let data = attr_str(node, "data")?.to_owned();
                        let database = crate::database::parse(&data)?;
                        Some((index, database.id?, data))
                    });
                    if let Some((index, source_id, data)) = source {
                        let changed = editor.insert_linked_database_after(index, &source_id, &data);
                        if changed {
                            self.pending_focus = Some(editor.selection().path.clone());
                        }
                        changed
                    } else {
                        false
                    }
                }
                EditorAction::SetCodeLanguage { path, language } => {
                    editor.set_selection(Selection::caret(path, 0));
                    let next = if language == "plaintext" {
                        None
                    } else {
                        Some(language.as_str())
                    };
                    editor.set_code_language(next)
                }
                EditorAction::EditBookmark(path) => {
                    if let Some(node) = editor.doc().node(&path) {
                        edit_bookmark = Some((
                            path,
                            attr_str(node, "url").unwrap_or("").to_owned(),
                            attr_str(node, "title").unwrap_or("").to_owned(),
                        ));
                    }
                    false
                }
                EditorAction::Tab { path, backwards } => {
                    editor.set_selection(Selection::caret(path, 0));
                    if editor.move_table_cell(backwards) {
                        self.pending_focus = Some(editor.selection().path.clone());
                        false
                    } else {
                        let changed = if backwards {
                            editor.outdent_list_item()
                        } else {
                            editor.indent_list_item()
                        };
                        if changed {
                            self.pending_focus = Some(editor.selection().path.clone());
                        }
                        changed
                    }
                }
            };
            if !is_replace {
                link_trigger = None;
            }
        }
        if had_actions {
            self.update_page_link(link_trigger);
        }
        if changed {
            self.mark_dirty();
        }
        if let Some((path, url, title)) = edit_bookmark {
            self.open_bookmark_edit(path, url, title);
        }
        if let Some(path) = edit_embed {
            self.open_page_embed_edit(path);
        }
        if let Some((path, column_id, name, options, split)) = edit_options {
            self.open_database_options(path, column_id, name, options, split);
        }
        if let Some((path, row_index, column_id, split)) = edit_relation {
            self.open_database_relation(path, row_index, column_id, split);
        }
    }

    fn acknowledge_mnemonic(&mut self) {
        self.screen = Screen::Unlocked;
        self.busy = true;
        self.worker.send(Command::ListNotes);
        self.worker.send(Command::ListFolders);
        self.worker.send(Command::ListTags);
        self.worker.send(Command::ListArchived);
        self.worker.send(Command::LoadSettings);
        self.worker.send(Command::LoadTemplates);
        self.worker.send(Command::LoadAiSettings);
    }

    fn enter_unlocked(&mut self) {
        self.screen = Screen::Unlocked;
        self.busy = false;
        self.error = None;
        self.gate_reset = false;
        self.editor = None;
        self.loading_note = None;
        self.clear_title_state();
        self.clear_mnemonic();
        self.clear_secrets();
        self.worker.send(Command::ListNotes);
        self.worker.send(Command::ListFolders);
        self.worker.send(Command::ListTags);
        self.worker.send(Command::ListArchived);
        self.worker.send(Command::LoadSettings);
        self.worker.send(Command::LoadTemplates);
        self.worker.send(Command::LoadAiSettings);
        self.appearance_dirty = true;
        self.last_activity = Instant::now();
    }

    fn handle_event(&mut self, event: Event) {
        match event {
            Event::Initialized(initialized) => {
                self.initialized = initialized;
                self.initialized_known = true;
                self.busy = false;
            }
            Event::VaultCreated(mnemonic) => {
                self.clear_mnemonic();
                self.mnemonic = Some(mnemonic);
                self.screen = Screen::Mnemonic;
                self.busy = false;
                self.error = None;
            }
            Event::Unlocked => self.enter_unlocked(),
            Event::PasswordReset => {
                self.enter_unlocked();
                self.notice = Some((
                    "Password updated — use it the next time you unlock.".to_owned(),
                    Instant::now(),
                ));
            }
            Event::Templates(templates) => {
                self.templates = templates;
                if let Some(selected) = &self.new_note_user_template {
                    if !self
                        .templates
                        .iter()
                        .any(|template| &template.id == selected)
                    {
                        self.new_note_user_template = None;
                    }
                }
            }
            Event::TemplateSaved { name } => {
                self.notice = Some((format!("Saved template “{name}”"), Instant::now()));
            }
            Event::Notes(notes) => {
                self.notes = notes;
                self.busy = false;
                self.error = None;
                if let Some(selected) = &self.selected {
                    if !self.notes.iter().any(|note| &note.id == selected) {
                        self.selected = None;
                        self.editor = None;
                    }
                }
                if self.selected.is_none() {
                    self.selected = self.notes.first().map(|note| note.id.clone());
                }
                if !self.title_dirty && self.title_in_flight.is_none() {
                    if let Some(selected) = &self.selected {
                        if let Some(note) = self.notes.iter().find(|note| &note.id == selected) {
                            self.title_edit = note.title.clone();
                            self.title_note_id = Some(selected.clone());
                        }
                    }
                }
                self.load_selected();
            }
            Event::Archived(archived) => {
                self.archived = archived;
                self.busy = false;
                self.error = None;
            }
            Event::Folders(folders) => {
                self.folders = folders;
                if let Some(active) = &self.active_folder {
                    if !self.folders.iter().any(|folder| &folder.id == active) {
                        self.active_folder = None;
                    }
                }
            }
            Event::Tags(tags) => {
                self.tags = tags;
                if let Some(active) = &self.active_tag {
                    if !self.tags.iter().any(|tag| &tag.name == active) {
                        self.active_tag = None;
                    }
                }
            }
            Event::Settings {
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
                update_channel,
            } => {
                self.auto_lock_minutes = auto_lock_minutes;
                self.note_layout = NoteLayout::parse(&layout);
                self.note_sort = NoteSort::parse(&sort);
                self.theme_mode = theme;
                self.accent = accent;
                self.density = density;
                self.page_width = page_width;
                self.editor_font = editor_font;
                self.typeface = typeface;
                self.true_black = true_black;
                self.background_style = background;
                self.corner_style = corners;
                self.reduce_motion = reduce_motion;
                self.update_channel = update_channel;
                self.sync_enabled_setting = sync_enabled;
                if sync_enabled && !self.sync_armed {
                    self.sync_armed = true;
                    self.worker.send(Command::StartSync {
                        name: desktop_device_name(),
                    });
                }
                self.appearance_dirty = true;
            }
            Event::Graph { nodes, edges } => {
                let mut index = std::collections::HashMap::new();
                let mut graph_nodes: Vec<GraphNode> = nodes
                    .into_iter()
                    .enumerate()
                    .map(|(position, node)| {
                        index.insert(node.id.clone(), position);
                        GraphNode {
                            id: node.id,
                            title: node.title,
                            x: 0.0,
                            y: 0.0,
                            degree: 0,
                        }
                    })
                    .collect();
                let mut graph_edges = Vec::new();
                for (source, target) in edges {
                    let (Some(&source), Some(&target)) = (index.get(&source), index.get(&target))
                    else {
                        continue;
                    };
                    if source == target {
                        continue;
                    }
                    graph_edges.push((source, target));
                    graph_nodes[source].degree += 1;
                    graph_nodes[target].degree += 1;
                }
                layout_graph(&mut graph_nodes, &graph_edges);
                self.graph_nodes = graph_nodes;
                self.graph_edges = graph_edges;
                self.graph_loaded = true;
                self.graph_fit_requested = true;
            }
            Event::Exported { path } => {
                self.notice = Some((format!("Exported to {path}"), Instant::now()));
            }
            Event::AttachmentSaved {
                document_id,
                after,
                name,
                path,
            } => {
                if self.selected.as_deref() == Some(document_id.as_str()) {
                    self.insert_attachment_node(after, &name, &path);
                } else {
                    self.notice = Some((format!("Saved attachment {name}"), Instant::now()));
                }
            }
            Event::AttachmentFailed { message } => {
                self.notice = Some((message, Instant::now()));
            }
            Event::Backlinks { title, links } => {
                if title == self.title_edit.trim() || title == self.backlinks_title {
                    self.backlinks = links;
                    self.backlinks_title = title;
                }
            }
            Event::SearchResults { query, hits } => {
                // Ignore a reply that belongs to a query the user already moved
                // past. The palette is the only FTS caller, and its debounced
                // query is stored in `palette_sent`.
                if query == self.palette_sent || query == self.search_sent {
                    self.search_results = hits;
                }
            }
            Event::NoteLoaded {
                id,
                doc_json,
                meta,
                whiteboard_json,
            } => {
                if self.selected.as_deref() != Some(id.as_str()) {
                    if self.split_loading.as_deref() == Some(id.as_str()) {
                        self.split_loading = None;
                        self.split_note_id = Some(id.clone());
                        self.split_dirty = false;
                        self.split_saving = false;
                        self.split_pending_save = None;
                        self.split_last_edit = None;
                        self.split_focused_block = None;
                        self.split_focused_range = None;
                        self.split_focused_rect = None;
                        self.split_pending_focus = None;
                        self.split_error = None;
                        self.split_editor = match doc_json {
                            Some(json) => match Editor::from_json_str(&json) {
                                Ok(editor) => Some(editor),
                                Err(error) => {
                                    self.split_error =
                                        Some(format!("This page could not be opened: {error}"));
                                    None
                                }
                            },
                            None => Some(Editor::new(ProseMirrorDoc {
                                node_type: "doc".to_owned(),
                                content: vec![ProseMirrorNode::paragraph(Vec::new())],
                            })),
                        };
                    }
                    return;
                }
                self.loading_note = None;
                self.busy = false;
                self.error = None;
                self.title_edit = self
                    .notes
                    .iter()
                    .find(|note| note.id == id)
                    .map(|note| note.title.clone())
                    .unwrap_or_default();
                self.title_note_id = Some(id.clone());
                self.title_dirty = false;
                self.title_in_flight = None;
                self.title_last_edit = None;
                self.dirty = false;
                self.saving = false;
                self.pending_save = None;
                self.last_edit = None;
                self.focused_block = None;
                self.focused_range = None;
                self.focused_rect = None;
                self.block_rects.clear();
                self.block_drag = None;
                self.block_insert = None;
                self.pending_focus = None;
                self.page_icon = meta.icon.unwrap_or_default();
                self.page_cover = meta.cover.unwrap_or_default();
                self.meta_open = false;
                self.slash = None;
                self.page_link = None;
                self.whiteboard = whiteboard_json
                    .as_deref()
                    .and_then(|json| serde_json::from_str::<WhiteboardDoc>(json).ok())
                    .map(|doc| doc.elements)
                    .unwrap_or_default();
                self.whiteboard_mode = false;
                self.whiteboard_dirty = false;
                self.whiteboard_saving = false;
                self.whiteboard_last_edit = None;
                self.whiteboard_pan = egui::Vec2::ZERO;
                self.whiteboard_zoom = 1.0;
                self.whiteboard_selected = None;
                self.whiteboard_drag = None;
                self.whiteboard_edit = None;
                self.whiteboard_edit_focus = false;
                self.whiteboard_tool = "select".to_owned();
                self.whiteboard_embed_picker = None;
                self.whiteboard_fit_requested = !self.whiteboard.is_empty();
                self.editor = match doc_json {
                    Some(json) => match Editor::from_json_str(&json) {
                        Ok(editor) => Some(editor),
                        Err(error) => {
                            self.error = Some(format!("This page could not be opened: {error}"));
                            None
                        }
                    },
                    None => Some(Editor::new(ProseMirrorDoc {
                        node_type: "doc".to_owned(),
                        content: vec![ProseMirrorNode::paragraph(Vec::new())],
                    })),
                };
                self.backlinks.clear();
                self.backlinks_title = self.title_edit.trim().to_owned();
                if !self.backlinks_title.is_empty() {
                    self.worker
                        .send(Command::LoadBacklinks(self.backlinks_title.clone()));
                }
            }
            Event::WhiteboardSaved { id } => {
                if self
                    .pending_whiteboard_save
                    .as_ref()
                    .is_some_and(|(pending, _)| pending == &id)
                {
                    self.pending_whiteboard_save = None;
                    self.whiteboard_saving = false;
                }
            }
            Event::NoteMetaUpdated { id, meta } => {
                if self.selected.as_deref() == Some(id.as_str()) {
                    self.page_icon = meta.icon.unwrap_or_default();
                    self.page_cover = meta.cover.unwrap_or_default();
                }
            }
            Event::NoteCreated { id } => {
                self.busy = false;
                self.composer_open = false;
                self.composer_focus = false;
                self.select_note(id);
            }
            Event::TitleUpdated { id, title } => {
                if let Some(note) = self.notes.iter_mut().find(|note| note.id == id) {
                    note.title = title.clone();
                }
                if self.selected.as_deref() == Some(id.as_str()) {
                    self.backlinks.clear();
                    self.backlinks_title = title.clone();
                    if !title.is_empty() {
                        self.worker.send(Command::LoadBacklinks(title.clone()));
                    }
                }
                if self.title_in_flight.as_deref() == Some(title.as_str()) {
                    self.title_in_flight = None;
                }
                if self.selected.as_deref() == Some(id.as_str()) {
                    self.title_note_id = Some(id);
                    if !self.title_dirty {
                        self.title_edit = title;
                    }
                }
            }
            Event::TitleError { id, message } => {
                self.title_in_flight = None;
                self.error = Some(format!("Could not rename the note: {message}"));
                if self.selected.as_deref() == Some(id.as_str()) {
                    self.title_dirty = true;
                }
            }
            Event::Saved { id } => {
                let main_saved = self
                    .pending_save
                    .as_ref()
                    .is_some_and(|(pending_id, _)| pending_id == &id);
                if main_saved {
                    self.pending_save = None;
                    self.saving = false;
                    self.error = None;
                }
                if self
                    .split_pending_save
                    .as_ref()
                    .is_some_and(|(pending_id, _)| pending_id == &id)
                {
                    self.split_pending_save = None;
                    self.split_saving = false;
                }
            }
            Event::AiSettings(config) => {
                self.ai_config = config;
                self.ai_loaded = true;
            }
            Event::AiModels(models) => {
                self.ai_models = models;
                self.ai_models_loading = false;
                self.ai_models_error = None;
            }
            Event::AiModelsError(message) => {
                self.ai_models_loading = false;
                self.ai_models_error = Some(message);
            }
            Event::AiIndexProgress { done, total } => {
                self.ai_indexing = true;
                self.ai_asking = false;
                self.ai_index_progress = Some((done, total));
                self.ai_status = Some(if total == 0 {
                    "Nothing to index — this vault has no page text yet.".to_owned()
                } else {
                    format!("Indexing {done} / {total} pages…")
                });
            }
            Event::AiIndexDone {
                indexed,
                skipped,
                stopped,
            } => {
                self.ai_indexing = false;
                self.ai_index_progress = None;
                self.ai_status = Some(if stopped {
                    format!("Indexing stopped after {indexed} page(s).")
                } else if skipped > 0 {
                    format!("Indexed {indexed} page(s); skipped {skipped} empty page(s).")
                } else {
                    format!(
                        "Indexed {indexed} page(s). Embeddings are stored inside the encrypted vault."
                    )
                });
            }
            Event::AiStarted { sources } => {
                self.ai_asking = true;
                self.ai_answer.clear();
                self.ai_sources = sources;
                self.ai_status = Some("Retrieving vault context…".to_owned());
            }
            Event::AiSources(sources) => {
                self.ai_sources = sources;
            }
            Event::AiTool { detail } => {
                self.ai_answer.clear();
                self.ai_status = Some(format!("{detail}…"));
            }
            Event::AiDelta(delta) => {
                self.ai_status = None;
                self.ai_answer.push_str(&delta);
            }
            Event::AiDone { stopped } => {
                self.ai_asking = false;
                self.ai_indexing = false;
                self.ai_index_progress = None;
                self.ai_status = stopped.then(|| "Stopped.".to_owned());
            }
            Event::AiError(message) => {
                self.ai_asking = false;
                self.ai_indexing = false;
                self.ai_index_progress = None;
                self.ai_status = Some(message);
            }
            Event::Locked => self.reset_to_locked_state(),
            Event::BackupSaved { path } => {
                self.notice = Some((format!("Backup saved to {path}"), Instant::now()));
            }
            Event::Restored => {
                self.reset_to_locked_state();
                self.initialized = true;
                self.initialized_known = true;
                self.notice = Some((
                    "Vault restored — unlock with your password or recovery phrase.".to_owned(),
                    Instant::now(),
                ));
            }
            Event::SyncStatus(SyncStatusInfo {
                running,
                local_host,
                port,
                peers,
                last_sync_at,
            }) => {
                self.sync_running = running;
                self.sync_local_host = local_host;
                self.sync_port = port;
                self.sync_peers = peers;
                self.sync_last_sync_at = last_sync_at;
            }
            Event::SyncPeerFailed { host, error } => {
                let label = if let Some(peer) = self
                    .sync_peers
                    .iter()
                    .find(|peer| peer.id == host || peer.host == host)
                {
                    if peer.name.trim().is_empty() {
                        peer.host.clone()
                    } else {
                        peer.name.clone()
                    }
                } else if host.trim().is_empty() {
                    "a peer".to_owned()
                } else {
                    host.clone()
                };
                self.notice = Some((format!("Sync with {label} failed: {error}"), Instant::now()));
                self.worker.send(Command::SyncStatus);
            }
            Event::SyncDone {
                peer,
                docs_changed,
                blocks_changed,
            } => {
                let label = self
                    .sync_peers
                    .iter()
                    .find(|known| known.id == peer)
                    .map(|known| {
                        if known.name.trim().is_empty() {
                            known.host.clone()
                        } else {
                            known.name.clone()
                        }
                    })
                    .unwrap_or_else(|| {
                        if peer.trim().is_empty() {
                            "a peer".to_owned()
                        } else {
                            clip_text(&peer, 18)
                        }
                    });
                if docs_changed > 0 || blocks_changed > 0 {
                    let message = format!(
                        "Synced with {label} — {docs_changed} page{} and {blocks_changed} block{} updated",
                        if docs_changed == 1 { "" } else { "s" },
                        if blocks_changed == 1 { "" } else { "s" }
                    );
                    self.notice = Some((message, Instant::now()));
                    self.worker.send(Command::ListNotes);
                    self.worker.send(Command::ListFolders);
                    self.worker.send(Command::ListTags);
                    self.worker.send(Command::ListArchived);
                    let safe_to_reload = !self.dirty
                        && !self.saving
                        && !self.title_dirty
                        && self.title_in_flight.is_none()
                        && !self.whiteboard_dirty
                        && !self.whiteboard_saving
                        && !self.split_dirty
                        && !self.split_saving
                        && self.loading_note.is_none();
                    if safe_to_reload {
                        if let Some(id) = self.selected.clone() {
                            self.loading_note = Some(id.clone());
                            self.worker.send(Command::LoadNote(id));
                        }
                    }
                }
                self.worker.send(Command::SyncStatus);
            }
            Event::UpdateChecked(status) => {
                self.update_checking = false;
                self.update_downloading = false;
                self.update_path = None;
                self.update_status = Some(status);
            }
            Event::UpdateDownloaded { path } => {
                self.update_downloading = false;
                self.update_path = Some(path.clone());
                self.notice = Some((format!("Update downloaded to {path}"), Instant::now()));
            }
            Event::Error(error) => {
                self.update_checking = false;
                self.update_downloading = false;
                let was_saving = self.saving;
                self.error = Some(error);
                self.busy = false;
                self.loading_note = None;
                if self.whiteboard_saving {
                    self.whiteboard_saving = false;
                    self.whiteboard_dirty = true;
                    self.pending_whiteboard_save = None;
                }
                if was_saving {
                    self.saving = false;
                    self.dirty = true;
                    self.last_edit = None;
                    if let Some((id, json)) = self.pending_save.take() {
                        if self.selected.as_deref() != Some(id.as_str()) {
                            self.selected = Some(id);
                            self.editor = Editor::from_json_str(&json).ok();
                            self.loading_note = None;
                        }
                    }
                }
                if self.split_saving {
                    self.split_saving = false;
                    self.split_dirty = true;
                    self.split_last_edit = None;
                    self.split_pending_save = None;
                }
            }
        }
    }

    fn locked_ui(&mut self, ui: &mut egui::Ui) {
        if !self.gate_form_visible
            && (self.initialized_known || self.error.is_some())
            && self.started_at.elapsed() >= Duration::from_millis(900)
        {
            self.gate_form_visible = true;
            self.gate_focus_pending = true;
        }
        let form_progress = ui.ctx().animate_bool_with_time(
            egui::Id::unique("enclave-gate-form"),
            self.gate_form_visible,
            0.55,
        );
        let appeared =
            ui.ctx()
                .animate_bool_with_time(egui::Id::unique("enclave-gate-lockup"), true, 0.6);

        let glow_texture = self.glow_texture.id();
        let mut submitted = false;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(ui.bg()))
            .show(ui, |ui| {
                // Centre the lockup on its own at launch, then let the form
                // grow around it while the whole group stays optically centred.
                let hidden_height = 360.0 / crate::brand::LOCKUP_RATIO + 42.0;
                let form_height = if self.gate_reset {
                    490.0
                } else if self.initialized {
                    310.0
                } else {
                    410.0
                };
                let shown_height =
                    260.0 / crate::brand::LOCKUP_RATIO + 42.0 + 26.0 + form_height;
                let content_height =
                    hidden_height + (shown_height - hidden_height) * form_progress;
                let top = ((ui.available_height() - content_height) * 0.5).max(24.0);
                egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(top);
                ui.vertical_centered(|ui| {
                    let width = 360.0 - 100.0 * form_progress;
                    crate::brand::lockup(
                        ui,
                        glow_texture,
                        width * (0.94 + 0.06 * appeared),
                        0.16 * (1.0 - form_progress),
                        appeared,
                    );
                    ui.add_space(14.0);
                    ui.label(
                        egui::RichText::new("Knowledge that stays yours.")
                            .size(13.5)
                            .color(ui.muted().gamma_multiply(1.0 - 0.35 * form_progress)),
                    );

                    if form_progress > 0.01 {
                        ui.add_space(26.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(380.0, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_opacity(form_progress);
                                ui.label(
                                    egui::RichText::new(if self.gate_reset {
                                        "Reset password"
                                    } else if self.initialized {
                                        "Welcome back"
                                    } else {
                                        "Create your vault"
                                    })
                                    .size(25.0)
                                    .family(crate::brand::semibold())
                                    .color(ui.paper()),
                                );
                                ui.add_space(5.0);
                                ui.label(
                                    egui::RichText::new(if self.gate_reset {
                                        "Enter your recovery phrase and choose a new password."
                                    } else if self.initialized {
                                        "Unlock your vault to continue."
                                    } else {
                                        "A private place for everything you write."
                                    })
                                    .size(14.0)
                                    .color(ui.muted()),
                                );
                                ui.add_space(20.0);

                                let password_id = egui::Id::unique("gate-password");
                                let recovery_id = egui::Id::unique("gate-recovery");
                                if self.gate_reset {
                                    let recovery = crate::brand::field_hint(
                                        ui,
                                        recovery_id,
                                        "12-word recovery phrase",
                                        &mut self.recovery_input,
                                        true,
                                        "Enter your 12 words separated by spaces",
                                    );
                                    if recovery.changed() {
                                        self.error = None;
                                    }
                                }
                                let password = crate::brand::field(
                                    ui,
                                    password_id,
                                    if self.gate_reset {
                                        "New password"
                                    } else if self.initialized {
                                        "Password"
                                    } else {
                                        "Choose a password"
                                    },
                                    &mut self.password,
                                    true,
                                );
                                if password.changed() {
                                    self.error = None;
                                }
                                if self.gate_reset || !self.initialized {
                                    let confirm = crate::brand::field(
                                        ui,
                                        egui::Id::unique("gate-confirm"),
                                        if self.gate_reset {
                                            "Confirm new password"
                                        } else {
                                            "Confirm password"
                                        },
                                        &mut self.confirm,
                                        true,
                                    );
                                    if confirm.changed() {
                                        self.error = None;
                                    }
                                }

                                let mismatch = (self.gate_reset || !self.initialized)
                                    && !self.confirm.is_empty()
                                    && self.password != self.confirm;
                                let visible_error = if mismatch {
                                    Some("The passwords do not match.".to_owned())
                                } else {
                                    self.error.clone()
                                };
                                if let Some(error) = visible_error {
                                    ui.add_space(2.0);
                                    ui.label(
                                        egui::RichText::new(error)
                                            .size(12.5)
                                            .color(ui.error()),
                                    );
                                    ui.add_space(6.0);
                                }

                                let ready = self.gate_ready() && !mismatch;
                                let label = if self.busy {
                                    if self.gate_reset {
                                        "Resetting…"
                                    } else if self.initialized {
                                        "Unlocking…"
                                    } else {
                                        "Creating…"
                                    }
                                } else if self.gate_reset {
                                    "Reset password & unlock"
                                } else if self.initialized {
                                    "Unlock"
                                } else {
                                    "Create vault"
                                };
                                if crate::brand::primary_button(ui, label, ready, 380.0) {
                                    submitted = true;
                                }
                                if self.gate_reset {
                                    ui.add_space(10.0);
                                    if ui
                                        .add_enabled(
                                            !self.busy,
                                            egui::Button::new("Back to unlock").frame(false),
                                        )
                                        .clicked()
                                    {
                                        self.gate_reset = false;
                                        self.clear_secrets();
                                        self.error = None;
                                        self.gate_focus_pending = true;
                                    }
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(
                                            "Your recovery phrase unlocks this vault and replaces the forgotten password.",
                                        )
                                        .size(12.0)
                                        .color(ui.muted()),
                                    );
                                } else if self.initialized {
                                    ui.add_space(10.0);
                                    if ui
                                        .add_enabled(
                                            !self.busy,
                                            egui::Button::new(
                                                "Forgot password? Use recovery phrase",
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        self.gate_reset = true;
                                        self.clear_secrets();
                                        self.error = None;
                                        self.gate_focus_pending = true;
                                    }
                                } else {
                                    ui.add_space(12.0);
                                    ui.label(
                                        egui::RichText::new(
                                            "A 12-word recovery phrase comes next. Keep it offline — it is the only way back if you forget your password.",
                                        )
                                        .size(12.0)
                                        .color(ui.muted()),
                                    );
                                }
                                if self.gate_focus_pending {
                                    let first = if self.gate_reset {
                                        recovery_id
                                    } else {
                                        password_id
                                    };
                                    ui.memory_mut(|memory| memory.request_focus(first));
                                    self.gate_focus_pending = false;
                                }
                                if ui.input(|input| input.key_pressed(egui::Key::Enter)) && ready {
                                    submitted = true;
                                }
                            },
                        );
                    }
                });
                });
            });
        if submitted {
            self.submit_gate();
        }
    }

    fn mnemonic_ui(&mut self, ui: &mut egui::Ui, mnemonic: &str) -> bool {
        let mut acknowledged = false;
        let words: Vec<&str> = mnemonic.split_whitespace().collect();
        let reveal = ui.ctx().animate_bool_with_time_and_easing(
            egui::Id::unique("enclave-mnemonic-reveal"),
            true,
            0.35,
            egui::emath::easing::cubic_out,
        );
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(ui.bg()))
            .show(ui, |ui| {
                ui.set_opacity(reveal);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let top = (ui.available_height() * 0.10).clamp(24.0, 72.0);
                    ui.add_space(top);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new("Your recovery phrase")
                                .size(26.0)
                                .family(crate::brand::semibold())
                                .color(ui.paper()),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "Write these {} words down in order and keep them offline.",
                                words.len()
                            ))
                            .size(14.0)
                            .color(ui.muted()),
                        );
                        ui.add_space(22.0);
                        let width = ui.available_width().min(560.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(width, 0.0),
                            egui::Layout::top_down(egui::Align::Center),
                            |ui| {
                                let card_width = (width - 10.0) / 2.0;
                                for (row_index, row) in words.chunks(2).enumerate() {
                                    ui.horizontal(|ui| {
                                        for (column_index, word) in row.iter().enumerate() {
                                            let number = row_index * 2 + column_index + 1;
                                            egui::Frame::new()
                                                .fill(ui.surface_variant())
                                                .corner_radius(ui_corner(ui, 12))
                                                .inner_margin(egui::Margin::symmetric(14, 12))
                                                .show(ui, |ui| {
                                                    ui.set_min_size(egui::vec2(
                                                        card_width - 28.0,
                                                        22.0,
                                                    ));
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            egui::RichText::new(number.to_string())
                                                                .size(11.0)
                                                                .color(ui.muted()),
                                                        );
                                                        ui.add_space(4.0);
                                                        ui.label(
                                                            egui::RichText::new(*word)
                                                                .size(17.0)
                                                                .family(crate::brand::medium())
                                                                .color(ui.paper()),
                                                        );
                                                    });
                                                });
                                        }
                                    });
                                    ui.add_space(10.0);
                                }
                            },
                        );
                        ui.add_space(8.0);
                        if crate::brand::primary_button(
                            ui,
                            "I've saved my recovery phrase",
                            true,
                            width.min(520.0),
                        ) {
                            acknowledged = true;
                        }
                        ui.add_space(12.0);
                        ui.label(
                            egui::RichText::new(
                                "This phrase is shown once. Keep it somewhere offline.",
                            )
                            .size(12.0)
                            .color(ui.muted()),
                        );
                    });
                });
            });
        acknowledged
    }

    fn view_controls(&mut self, ui: &mut egui::Ui) {
        let mut layout = self.note_layout;
        egui::ComboBox::from_id_salt("note-layout")
            .width(88.0)
            .selected_text(layout.label())
            .show_ui(ui, |ui| {
                for option in [
                    NoteLayout::List,
                    NoteLayout::Cards,
                    NoteLayout::Gallery,
                    NoteLayout::Icons,
                ] {
                    ui.selectable_value(&mut layout, option, option.label());
                }
            });
        if layout != self.note_layout {
            self.note_layout = layout;
            self.worker
                .send(Command::SetLayout(layout.as_str().to_owned()));
        }
        let mut sort = self.note_sort;
        egui::ComboBox::from_id_salt("note-sort")
            .width(98.0)
            .selected_text(sort.label())
            .show_ui(ui, |ui| {
                for option in [NoteSort::Updated, NoteSort::Title, NoteSort::Created] {
                    ui.selectable_value(&mut sort, option, option.label());
                }
            });
        if sort != self.note_sort {
            self.note_sort = sort;
            self.worker.send(Command::SetSort(sort.as_str().to_owned()));
        }
    }

    fn editor_scale(&self) -> f32 {
        match self.editor_font.as_str() {
            "small" => 0.9,
            "large" => 1.15,
            "xlarge" => 1.3,
            _ => 1.0,
        }
    }

    fn graph_ui(&mut self, ui: &mut egui::Ui) {
        let mut reload = false;
        let mut open_note = None;
        let mut zoom_in = false;
        let mut zoom_out = false;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Graph")
                    .size(24.0)
                    .family(crate::brand::semibold()),
            );
            if self.graph_loaded {
                let page_word = if self.graph_nodes.len() == 1 {
                    "page"
                } else {
                    "pages"
                };
                let link_word = if self.graph_edges.len() == 1 {
                    "link"
                } else {
                    "links"
                };
                ui.label(
                    egui::RichText::new(format!(
                        "{} {page_word} · {} {link_word}",
                        self.graph_nodes.len(),
                        self.graph_edges.len()
                    ))
                    .size(11.5)
                    .color(ui.muted()),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button("Refresh")
                    .on_hover_text("Reload links from the vault")
                    .clicked()
                {
                    reload = true;
                }
                if ui.button("Fit").clicked() {
                    self.graph_fit_requested = true;
                }
                if ui.small_button("+").clicked() {
                    zoom_in = true;
                }
                ui.label(format!("{:.0}%", self.graph_zoom * 100.0));
                if ui.small_button("−").clicked() {
                    zoom_out = true;
                }
            });
        });
        if reload {
            self.graph_loaded = false;
            self.worker.send(Command::LoadGraph);
        }
        if zoom_in {
            self.graph_zoom = (self.graph_zoom * 1.15).clamp(0.35, 2.5);
        }
        if zoom_out {
            self.graph_zoom = (self.graph_zoom / 1.15).clamp(0.35, 2.5);
        }
        ui.add_space(6.0);
        ui.separator();
        if !self.graph_loaded {
            ui.add_space(24.0);
            ui.label(
                egui::RichText::new("Loading the link graph…")
                    .size(12.0)
                    .color(ui.muted()),
            );
            return;
        }
        if self.graph_nodes.is_empty() {
            ui.add_space(24.0);
            ui.label(
                egui::RichText::new("No pages to graph yet.")
                    .size(13.0)
                    .color(ui.muted()),
            );
            ui.label(
                egui::RichText::new("Write [[Page name]] in a page to connect two notes.")
                    .size(11.0)
                    .color(ui.faint()),
            );
            return;
        }
        let size = ui.available_size();
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Backlink graph"));
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0, ui.bg());
        if self.graph_fit_requested {
            self.graph_fit_requested = false;
            let min_x = self
                .graph_nodes
                .iter()
                .map(|node| node.x)
                .fold(f32::INFINITY, f32::min);
            let max_x = self
                .graph_nodes
                .iter()
                .map(|node| node.x)
                .fold(f32::NEG_INFINITY, f32::max);
            let min_y = self
                .graph_nodes
                .iter()
                .map(|node| node.y)
                .fold(f32::INFINITY, f32::min);
            let max_y = self
                .graph_nodes
                .iter()
                .map(|node| node.y)
                .fold(f32::NEG_INFINITY, f32::max);
            let width = (max_x - min_x + 160.0).max(140.0);
            let height = (max_y - min_y + 160.0).max(140.0);
            let zoom = ((rect.width() - 50.0) / width)
                .min((rect.height() - 50.0) / height)
                .clamp(0.35, 2.0);
            let center = egui::vec2((min_x + max_x) / 2.0, (min_y + max_y) / 2.0);
            self.graph_zoom = zoom;
            self.graph_pan =
                rect.center() - rect.min - egui::vec2(center.x * zoom, center.y * zoom);
        }
        let pointer = ui.input(|input| input.pointer.interact_pos());
        let zoom = self.graph_zoom;
        let pan = self.graph_pan;
        let to_screen = |x: f32, y: f32| rect.min + pan + egui::vec2(x * zoom, y * zoom);
        let hit = pointer.and_then(|point| {
            if !rect.contains(point) {
                return None;
            }
            self.graph_nodes
                .iter()
                .enumerate()
                .filter_map(|(index, node)| {
                    let pos = to_screen(node.x, node.y);
                    let radius =
                        ((9.0 + (node.degree as f32).sqrt() * 2.0) * zoom).clamp(6.0, 22.0);
                    let label = if node.title.trim().is_empty() {
                        "Untitled"
                    } else {
                        node.title.trim()
                    };
                    let label_width = if zoom >= 0.55 || node.degree > 1 {
                        clip_text(label, 26).chars().count() as f32 * 7.0 * zoom + 14.0
                    } else {
                        0.0
                    };
                    let on_node = pos.distance(point) <= radius + 6.0;
                    let on_label = label_width > 0.0
                        && point.y >= pos.y - 10.0 * zoom
                        && point.y <= pos.y + 10.0 * zoom
                        && point.x >= pos.x
                        && point.x <= pos.x + radius + 6.0 + label_width;
                    (on_node || on_label).then_some((index, pos.distance(point)))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(index, _)| index)
        });
        if response.drag_started() {
            self.graph_drag = pointer;
        }
        if response.dragged() {
            if let (Some(last), Some(point)) = (self.graph_drag, pointer) {
                self.graph_pan += point - last;
                self.graph_drag = Some(point);
            }
        }
        if response.drag_stopped() {
            self.graph_drag = None;
        }
        if response.clicked() {
            if let Some(index) = hit {
                open_note = Some(self.graph_nodes[index].id.clone());
            }
        }
        if response.hovered() {
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 && pointer.is_some() {
                let point = pointer.unwrap_or(rect.center());
                let old = self.graph_zoom;
                let next = (old * (1.0 + scroll * 0.0015)).clamp(0.35, 2.5);
                let before = (point - rect.min - self.graph_pan) / old;
                self.graph_pan = point - rect.min - before * next;
                self.graph_zoom = next;
            }
        }
        let zoom = self.graph_zoom;
        let pan = self.graph_pan;
        let to_screen = |x: f32, y: f32| rect.min + pan + egui::vec2(x * zoom, y * zoom);
        for &(source, target) in &self.graph_edges {
            let (Some(source_node), Some(target_node)) =
                (self.graph_nodes.get(source), self.graph_nodes.get(target))
            else {
                continue;
            };
            let start = to_screen(source_node.x, source_node.y);
            let end = to_screen(target_node.x, target_node.y);
            let highlighted = hit == Some(source) || hit == Some(target);
            painter.line_segment(
                [start, end],
                egui::Stroke::new(
                    if highlighted { 1.6 } else { 1.0 },
                    if highlighted {
                        ui.accent().gamma_multiply(0.7)
                    } else {
                        ui.outline_strong().gamma_multiply(0.8)
                    },
                ),
            );
        }
        for (index, node) in self.graph_nodes.iter().enumerate() {
            let pos = to_screen(node.x, node.y);
            let radius = ((9.0 + (node.degree as f32).sqrt() * 2.0) * zoom).clamp(6.0, 22.0);
            let hovered = hit == Some(index);
            painter.circle_filled(pos, radius + 2.0, ui.bg());
            painter.circle_filled(
                pos,
                radius,
                if hovered { ui.accent() } else { ui.surface() },
            );
            painter.circle_stroke(
                pos,
                radius,
                egui::Stroke::new(
                    if hovered { 2.0 } else { 1.4 },
                    if hovered {
                        ui.accent()
                    } else {
                        ui.outline_strong()
                    },
                ),
            );
            if zoom >= 0.55 || hovered || node.degree > 1 {
                let title = if node.title.trim().is_empty() {
                    "Untitled".to_owned()
                } else {
                    node.title.trim().to_owned()
                };
                let emoji = if crate::brand::is_monochrome(ui.ctx()) {
                    ""
                } else {
                    self.notes
                        .iter()
                        .find(|note| note.id == node.id)
                        .and_then(|note| note.emoji.as_deref())
                        .filter(|emoji| !is_custom_icon(emoji))
                        .unwrap_or("")
                };
                let label = if hovered {
                    format!("{emoji}{} · {} links", clip_text(&title, 24), node.degree)
                } else {
                    format!("{emoji}{}", clip_text(&title, 26))
                };
                painter.text(
                    pos + egui::vec2(radius + 6.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::new(
                        (12.0 * zoom).clamp(10.0, 16.0),
                        egui::FontFamily::Proportional,
                    ),
                    if hovered { ui.paper() } else { ui.muted() },
                );
            }
        }
        if let Some(index) = hit {
            if let Some(node) = self.graph_nodes.get(index) {
                let point = pointer.unwrap_or(rect.center());
                let label = if node.title.trim().is_empty() {
                    "Untitled".to_owned()
                } else {
                    node.title.clone()
                };
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                let text = format!("Open {label}");
                let galley = ui.painter().layout_no_wrap(
                    text,
                    egui::FontId::new(11.0, egui::FontFamily::Proportional),
                    ui.paper(),
                );
                let card = egui::Rect::from_min_size(
                    point + egui::vec2(14.0, 18.0),
                    galley.size() + egui::vec2(14.0, 8.0),
                );
                painter.rect_filled(card, 6, ui.surface());
                painter.rect_stroke(
                    card,
                    6,
                    egui::Stroke::new(1.0, ui.outline()),
                    egui::StrokeKind::Inside,
                );
                painter.galley(card.min + egui::vec2(7.0, 4.0), galley, ui.paper());
            }
        }
        if let Some(id) = open_note {
            self.graph_open = false;
            self.select_note(id);
        }
    }

    fn trash_undo_ui(&mut self, ctx: &egui::Context) {
        let Some((id, title, since)) = self.trash_undo.clone() else {
            return;
        };
        if since.elapsed() >= Duration::from_secs(6) {
            self.trash_undo = None;
            return;
        }
        let mut undo = false;
        let mut dismiss = false;
        let label = if title.trim().is_empty() {
            "Untitled".to_owned()
        } else {
            clip_text(title.trim(), 40)
        };
        egui::Area::new(egui::Id::unique("trash-undo-toast"))
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -18.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(ui.surface())
                    .stroke(egui::Stroke::new(1.0, ui.outline()))
                    .corner_radius(ui_corner(ui, 8))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!("“{label}” moved to trash"))
                                    .size(11.5)
                                    .color(ui.paper()),
                            );
                            if ui.button("Undo").clicked() {
                                undo = true;
                            }
                            if ui
                                .add(egui::Button::new("×").frame(false))
                                .on_hover_text("Dismiss")
                                .clicked()
                            {
                                dismiss = true;
                            }
                        });
                    });
            });
        ctx.request_repaint_after(Duration::from_millis(250));
        if undo {
            self.trash_undo = None;
            self.busy = true;
            self.worker.send(Command::RestoreNote(id));
        } else if dismiss {
            self.trash_undo = None;
        }
    }

    fn notice_ui(&mut self, ctx: &egui::Context) {
        let Some((message, since)) = self.notice.as_ref() else {
            return;
        };
        if since.elapsed() >= Duration::from_secs(5) {
            self.notice = None;
            return;
        }
        let message = message.clone();
        egui::Area::new(egui::Id::unique("notice-toast"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-18.0, -18.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(ui.surface())
                    .stroke(egui::Stroke::new(1.0, ui.outline()))
                    .corner_radius(ui_corner(ui, 8))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_max_width(430.0);
                        ui.label(egui::RichText::new(message).size(11.5).color(ui.paper()));
                    });
            });
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn import_dropped_files(&mut self, files: Vec<egui::DroppedFileHandle>) {
        for handle in files {
            let path = handle.path().to_path_buf();
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".to_owned());
            let extension = path
                .extension()
                .map(|ext| ext.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if is_image_extension(&extension) {
                if let Some(after) = self.insertion_index_for_current_page() {
                    self.insert_image(after, &path);
                } else {
                    self.notice = Some((
                        format!("Open a page to insert the image ({name})"),
                        Instant::now(),
                    ));
                }
                continue;
            }
            if !matches!(extension.as_str(), "md" | "markdown" | "txt") {
                // Anything else that is dropped becomes a file attachment on
                // the open page (PDFs, images in other formats, archives, …).
                if let Some(after) = self.insertion_index_for_current_page() {
                    self.insert_attachment(after, &path);
                } else {
                    self.notice = Some((
                        format!("Open a page to attach the file ({name})"),
                        Instant::now(),
                    ));
                }
                continue;
            }
            let metadata = match std::fs::metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) => {
                    self.notice = Some((format!("Could not read {name}: {error}"), Instant::now()));
                    continue;
                }
            };
            if !metadata.is_file() {
                self.notice = Some((format!("{name} is not a regular file"), Instant::now()));
                continue;
            }
            if metadata.len() > 2 * 1024 * 1024 {
                self.notice = Some((format!("{name} is larger than 2 MB"), Instant::now()));
                continue;
            }
            let bytes = match handle.bytes() {
                Ok(bytes) => bytes,
                Err(error) => {
                    self.notice = Some((format!("Could not read {name}: {error}"), Instant::now()));
                    continue;
                }
            };
            if bytes.len() > 2 * 1024 * 1024 {
                self.notice = Some((format!("{name} is larger than 2 MB"), Instant::now()));
                continue;
            }
            let text = match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(_) => {
                    self.notice = Some((format!("{name} is not UTF-8 text"), Instant::now()));
                    continue;
                }
            };
            let doc = crate::markdown::from_markdown(&text);
            let title = imported_note_title(&path);
            self.worker.send(Command::CreateNoteFromTemplate {
                title: title.clone(),
                json: doc.to_json_string(),
            });
            self.notice = Some((
                format!("Importing {name} as “{}”", clip_text(&title, 36)),
                Instant::now(),
            ));
        }
    }

    fn shortcuts_ui(&mut self, ctx: &egui::Context) {
        if !self.shortcuts_open {
            return;
        }
        let mut close = false;
        egui::Window::new("Keyboard shortcuts")
            .id(egui::Id::unique("shortcuts-window"))
            .collapsible(false)
            .resizable(false)
            .default_width(450.0)
            .show(ctx, |ui| {
                const GROUPS: [(&str, &[(&str, &str)]); 3] = [
                    (
                        "Navigation",
                        &[
                            ("Ctrl/Cmd+K", "Command palette and search"),
                            ("Ctrl/Cmd+N", "Create a page"),
                            ("Ctrl/Cmd+F", "Find and replace in the open page"),
                            ("Ctrl/Cmd+B", "Collapse or expand the sidebar"),
                        ],
                    ),
                    (
                        "Vault",
                        &[
                            ("Ctrl/Cmd+S", "Save the open page immediately"),
                            ("Ctrl/Cmd+L", "Save and lock the vault"),
                            ("Esc", "Close the active dialog, search or palette"),
                        ],
                    ),
                    (
                        "Editing",
                        &[
                            ("Ctrl/Cmd+Z", "Undo"),
                            ("Ctrl/Cmd+Shift+Z", "Redo (or Ctrl/Cmd+Y)"),
                            ("Enter", "Split block or start a new list item"),
                            ("Tab / Shift+Tab", "Table cell or list nesting"),
                            (
                                "Backspace at start",
                                "Merge a block or remove an empty list item",
                            ),
                        ],
                    ),
                ];
                for (title, rows) in GROUPS {
                    ui.label(
                        egui::RichText::new(title.to_uppercase())
                            .size(10.0)
                            .color(ui.faint()),
                    );
                    egui::Grid::new(title)
                        .num_columns(2)
                        .spacing([18.0, 4.0])
                        .show(ui, |ui| {
                            for (keys, action) in rows {
                                ui.label(
                                    egui::RichText::new(*keys)
                                        .monospace()
                                        .size(11.0)
                                        .color(ui.paper()),
                                );
                                ui.label(egui::RichText::new(*action).size(11.5).color(ui.muted()));
                                ui.end_row();
                            }
                        });
                    ui.add_space(8.0);
                }
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        if close || ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.shortcuts_open = false;
        }
    }

    fn open_find(&mut self) {
        if self.whiteboard_mode || self.editor.is_none() {
            return;
        }
        self.find_open = true;
        self.find_focus_pending = true;
        self.find_index = 0;
        self.focus_find_match();
    }

    fn find_matches(&self) -> Vec<FindMatch> {
        self.editor
            .as_ref()
            .map(|editor| editor.find_matches(&self.find_query, self.find_case_sensitive))
            .unwrap_or_default()
    }

    fn find_match_snippet(&self, found: &FindMatch) -> Option<String> {
        let editor = self.editor.as_ref()?;
        let node = editor.doc().node(&found.path)?;
        let chars: Vec<char> = node.inline_text().chars().collect();
        let start = found.start.min(chars.len());
        let end = found.end.min(chars.len());
        let from = start.saturating_sub(18);
        let to = (end + 24).min(chars.len());
        let mut snippet = String::new();
        if from > 0 {
            snippet.push('…');
        }
        snippet.extend(&chars[from..start]);
        snippet.push('[');
        snippet.extend(&chars[start..end]);
        snippet.push(']');
        snippet.extend(&chars[end..to]);
        if to < chars.len() {
            snippet.push('…');
        }
        Some(snippet)
    }

    fn focus_find_match(&mut self) {
        let matches = self.find_matches();
        if matches.is_empty() {
            return;
        }
        let index = self.find_index.min(matches.len() - 1);
        self.find_index = index;
        let found = matches[index].clone();
        if let Some(editor) = self.editor.as_mut() {
            editor.set_selection(Selection::range(found.path.clone(), found.start, found.end));
        }
        self.pending_focus = Some(found.path);
    }

    fn find_step(&mut self, forward: bool) {
        let count = self.find_matches().len();
        if count == 0 {
            self.find_index = 0;
            return;
        }
        self.find_index = if forward {
            (self.find_index + 1) % count
        } else {
            (self.find_index + count - 1) % count
        };
        self.focus_find_match();
    }

    fn replace_current_match(&mut self) {
        let matches = self.find_matches();
        if matches.is_empty() {
            return;
        }
        let index = self.find_index.min(matches.len() - 1);
        let found = matches[index].clone();
        let replacement = self.find_replace.clone();
        let changed = if let Some(editor) = self.editor.as_mut() {
            editor.set_selection(Selection::range(found.path.clone(), found.start, found.end));
            editor.replace_range(found.path.clone(), found.start, found.end, &replacement)
        } else {
            false
        };
        if changed {
            self.pending_focus = Some(found.path);
            self.mark_dirty();
            self.find_index = index;
            self.focus_find_match();
        }
    }

    fn replace_all_matches(&mut self) {
        let query = self.find_query.clone();
        let replacement = self.find_replace.clone();
        let case_sensitive = self.find_case_sensitive;
        let result = if let Some(editor) = self.editor.as_mut() {
            let count = editor.replace_all(&query, &replacement, case_sensitive);
            (count, editor.selection().path.clone())
        } else {
            return;
        };
        let (count, path) = result;
        if count > 0 {
            self.pending_focus = Some(path);
            self.mark_dirty();
            self.find_index = 0;
            self.focus_find_match();
            self.notice = Some((
                format!(
                    "Replaced {count} match{}",
                    if count == 1 { "" } else { "es" }
                ),
                Instant::now(),
            ));
        }
    }

    fn find_ui(&mut self, ctx: &egui::Context) {
        if !self.find_open {
            return;
        }
        if self.whiteboard_mode || self.editor.is_none() {
            self.find_open = false;
            return;
        }
        let matches = self.find_matches();
        if self.find_index >= matches.len() && !matches.is_empty() {
            self.find_index = 0;
        }
        let mut close = false;
        let mut next = false;
        let mut previous = false;
        let mut replace_one = false;
        let mut replace_all = false;
        let mut query_changed = false;
        egui::Window::new("Find & replace")
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 28.0))
            .collapsible(false)
            .resizable(false)
            .default_width(440.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Find");
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.find_query)
                            .hint_text("Find in page")
                            .desired_width(240.0),
                    );
                    if self.find_focus_pending {
                        response.request_focus();
                        self.find_focus_pending = false;
                    }
                    if response.changed() {
                        query_changed = true;
                    }
                    if response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        next = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Replace");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.find_replace)
                            .hint_text("Replace with")
                            .desired_width(240.0),
                    );
                });
                ui.horizontal(|ui| {
                    if ui
                        .checkbox(&mut self.find_case_sensitive, "Case sensitive")
                        .changed()
                    {
                        query_changed = true;
                    }
                    let status = if self.find_query.is_empty() {
                        "Type to search this page.".to_owned()
                    } else if matches.is_empty() {
                        "No matches".to_owned()
                    } else {
                        format!("{} of {} matches", self.find_index + 1, matches.len())
                    };
                    ui.label(egui::RichText::new(status).size(11.0).color(ui.muted()));
                });
                if let Some(found) = matches.get(self.find_index) {
                    if let Some(snippet) = self.find_match_snippet(found) {
                        ui.label(egui::RichText::new(snippet).size(10.5).color(ui.faint()));
                    }
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!matches.is_empty(), egui::Button::new("Previous"))
                        .clicked()
                    {
                        previous = true;
                    }
                    if ui
                        .add_enabled(!matches.is_empty(), egui::Button::new("Next"))
                        .clicked()
                    {
                        next = true;
                    }
                    ui.separator();
                    if ui
                        .add_enabled(!matches.is_empty(), egui::Button::new("Replace"))
                        .clicked()
                    {
                        replace_one = true;
                    }
                    if ui
                        .add_enabled(!matches.is_empty(), egui::Button::new("Replace all"))
                        .clicked()
                    {
                        replace_all = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
        if query_changed {
            self.find_index = 0;
            self.focus_find_match();
        }
        if previous {
            self.find_step(false);
        }
        if next {
            self.find_step(true);
        }
        if replace_one {
            self.replace_current_match();
        }
        if replace_all {
            self.replace_all_matches();
        }
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if close {
            self.find_open = false;
            self.find_focus_pending = false;
        }
    }

    fn save_template_ui(&mut self, ctx: &egui::Context) {
        if !self.save_template_open {
            return;
        }
        let mut save = false;
        let mut cancel = false;
        egui::Window::new("Save as template")
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.label("Template name");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.save_template_name)
                        .hint_text("Template name")
                        .char_limit(64)
                        .desired_width(f32::INFINITY),
                );
                if self.save_template_focus_pending {
                    response.request_focus();
                    self.save_template_focus_pending = false;
                }
                if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    save = true;
                }
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Saves this page's body as a reusable template in the New page dialog. \
                         Templates stay in this vault on this device.",
                    )
                    .size(11.0)
                    .color(ui.muted()),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ready = !self.save_template_name.trim().is_empty()
                        && self.save_template_json.is_some();
                    if ui
                        .add_enabled(ready, egui::Button::new("Save template"))
                        .clicked()
                    {
                        save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        if save && !self.save_template_name.trim().is_empty() {
            if let Some(json) = self.save_template_json.take() {
                let name = self.save_template_name.trim().to_owned();
                self.worker.send(Command::SaveTemplate { name, json });
            }
            self.save_template_open = false;
            self.save_template_name.clear();
            self.save_template_focus_pending = false;
        }
        if cancel {
            self.save_template_open = false;
            self.save_template_name.clear();
            self.save_template_json = None;
            self.save_template_focus_pending = false;
        }
    }

    fn sync_ui(&mut self, ctx: &egui::Context) {
        if !self.sync_open {
            return;
        }
        if self
            .sync_last_poll
            .is_none_or(|last| last.elapsed() >= Duration::from_secs(2))
        {
            self.sync_last_poll = Some(Instant::now());
            self.worker.send(Command::SyncStatus);
        }
        ctx.request_repaint_after(Duration::from_secs(2));

        let mut open = true;
        egui::Window::new("Sync")
            .open(&mut open)
            .resizable(false)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("LAN SYNC").size(10.0).color(ui.faint()));
                ui.label(
                    "Private, peer-to-peer sync on your local network. Devices with the \
                     same vault discover each other on the same Wi-Fi and exchange changes \
                     directly. There is no account and no relay.",
                );
                ui.add_space(8.0);
                let mut enabled = self.sync_armed;
                if ui
                    .checkbox(&mut enabled, "Enable sync on this device")
                    .changed()
                {
                    if enabled {
                        self.sync_armed = true;
                        self.worker.send(Command::SetSyncEnabled(true));
                        self.worker.send(Command::StartSync {
                            name: desktop_device_name(),
                        });
                        self.sync_last_poll = Some(Instant::now());
                    } else {
                        self.sync_armed = false;
                        self.worker.send(Command::SetSyncEnabled(false));
                        self.worker.send(Command::StopSync);
                    }
                }
                ui.add_space(4.0);
                if self.sync_running {
                    let host = if self.sync_local_host.is_empty() {
                        "this device".to_owned()
                    } else {
                        format!("{}:{}", self.sync_local_host, self.sync_port)
                    };
                    ui.label(
                        egui::RichText::new(format!("Listening as {host}"))
                            .size(12.0)
                            .color(ui.muted()),
                    );
                } else {
                    let message = if self.sync_armed {
                        "Starting the local network…"
                    } else {
                        "Sync is off. Nothing leaves this device."
                    };
                    ui.label(egui::RichText::new(message).size(12.0).color(ui.muted()));
                }
                ui.add_space(8.0);
                ui.label(egui::RichText::new("PEERS").size(10.0).color(ui.faint()));
                let peers = self.sync_peers.clone();
                if peers.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "No peers yet. Open Enclave on another device with this vault \
                             and enable sync there, or add its address below.",
                        )
                        .size(11.5)
                        .color(ui.muted()),
                    );
                } else {
                    for peer in peers {
                        ui.horizontal(|ui| {
                            let dot = if peer.connected {
                                ui.success()
                            } else {
                                ui.faint()
                            };
                            ui.label(egui::RichText::new("●").size(10.0).color(dot));
                            let name = if peer.name.trim().is_empty() {
                                "Unnamed device".to_owned()
                            } else {
                                peer.name.clone()
                            };
                            ui.label(egui::RichText::new(name).strong());
                            ui.label(
                                egui::RichText::new(format!("{}:{}", peer.host, peer.port))
                                    .size(11.5)
                                    .color(ui.muted()),
                            );
                            ui.label(
                                egui::RichText::new(if peer.connected {
                                    "Connected"
                                } else {
                                    "Waiting"
                                })
                                .size(11.0)
                                .color(if peer.connected {
                                    ui.success()
                                } else {
                                    ui.faint()
                                }),
                            );
                        });
                    }
                }
                ui.add_space(6.0);
                let last_sync = match self.sync_last_sync_at {
                    Some(ms) => format!("Last synced: {}", format_epoch_ms(ms)),
                    None => "Not synced yet.".to_owned(),
                };
                ui.label(egui::RichText::new(last_sync).size(11.5).color(ui.muted()));
                ui.add_space(8.0);
                ui.separator();
                ui.label(
                    egui::RichText::new("ADD A PEER BY ADDRESS")
                        .size(10.0)
                        .color(ui.faint()),
                );
                ui.label(
                    egui::RichText::new("For networks where automatic discovery is blocked.")
                        .size(11.0)
                        .color(ui.muted()),
                );
                let running = self.sync_running;
                ui.add_enabled_ui(running, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.sync_host_input)
                                .hint_text("192.168.1.20")
                                .desired_width(180.0),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.sync_port_input)
                                .hint_text("port")
                                .desired_width(70.0),
                        );
                        let port = self
                            .sync_port_input
                            .trim()
                            .parse::<u16>()
                            .ok()
                            .filter(|port| *port > 0);
                        let ready = !self.sync_host_input.trim().is_empty() && port.is_some();
                        if ui
                            .add_enabled(ready, egui::Button::new("Connect"))
                            .clicked()
                        {
                            if let Some(port) = port {
                                self.worker.send(Command::ConnectPeer {
                                    host: self.sync_host_input.trim().to_owned(),
                                    port,
                                });
                            }
                        }
                    });
                });
                if !running {
                    ui.label(
                        egui::RichText::new("Turn sync on to connect to a peer.")
                            .size(10.5)
                            .color(ui.faint()),
                    );
                }
                ui.add_space(6.0);
                if ui.button("Refresh").clicked() {
                    self.sync_last_poll = Some(Instant::now());
                    self.worker.send(Command::SyncStatus);
                }
            });
        if !open {
            self.sync_open = false;
        }
    }

    fn native_import_markdown(&mut self) {
        if let Some(path) = native_open_file(
            "Import a Markdown file",
            "Markdown",
            &["md", "markdown", "txt"],
        ) {
            self.import_markdown_path(&path);
        }
    }

    fn native_insert_image(&mut self) {
        let Some(after) = self.insertion_index_for_current_page() else {
            self.notice = Some(("Open a page to insert an image".to_owned(), Instant::now()));
            return;
        };
        if let Some(path) = native_open_file(
            "Insert an image",
            "Image",
            &["png", "jpg", "jpeg", "gif", "webp"],
        ) {
            self.insert_image(after, &path);
        }
    }

    fn native_attach_file(&mut self) {
        let Some(after) = self.insertion_index_for_current_page() else {
            self.notice = Some(("Open a page to attach a file".to_owned(), Instant::now()));
            return;
        };
        if let Some(path) = native_open_file("Attach a file", "All files", &[]) {
            self.insert_attachment(after, &path);
        }
    }

    fn native_restore_backup(&mut self) {
        if let Some(path) = native_open_file(
            "Choose a vault backup",
            "Enclave backup",
            &["enclave", "db", "sqlite", "sqlite3"],
        ) {
            self.restore_path = path.to_string_lossy().into_owned();
        }
    }

    fn open_file_picker(&mut self, purpose: FilePickerPurpose) {
        let mut dir = picker_start_dir();
        if purpose == FilePickerPurpose::RestoreBackup && !self.restore_path.trim().is_empty() {
            let candidate = PathBuf::from(self.restore_path.trim());
            if candidate.is_file() {
                if let Some(parent) = candidate.parent() {
                    if parent.is_dir() {
                        dir = parent.to_path_buf();
                    }
                }
            } else if candidate.is_dir() {
                dir = candidate;
            }
        }
        let mut picker = FilePickerState {
            purpose,
            dir,
            path_input: String::new(),
            entries: Vec::new(),
            selected: None,
            error: None,
        };
        fill_picker_entries(&mut picker);
        self.file_picker = Some(picker);
    }

    fn insertion_index_for_current_page(&self) -> Option<usize> {
        let editor = self.editor.as_ref()?;
        if editor.doc().content.is_empty() {
            return None;
        }
        Some(
            self.focused_block
                .as_ref()
                .and_then(|path| path.first().copied())
                .unwrap_or_else(|| editor.doc().content.len().saturating_sub(1)),
        )
    }

    fn insert_image_bytes(&mut self, after: usize, bytes: &[u8], alt: &str) {
        if bytes.len() > MAX_EMBEDDED_IMAGE_BYTES {
            self.notice = Some((
                "That image is larger than 2 MB and cannot be embedded.".to_owned(),
                Instant::now(),
            ));
            return;
        }
        let Some(mime) = detect_embedded_image_mime(bytes) else {
            self.notice = Some((
                "That file is not a PNG, JPEG, GIF or WebP image.".to_owned(),
                Instant::now(),
            ));
            return;
        };
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        let node = ProseMirrorNode {
            node_type: "image".to_owned(),
            attrs: Some(serde_json::json!({
                "src": format!("data:{mime};base64,{encoded}"),
                "alt": alt,
                "title": null
            })),
            content: None,
            marks: None,
            text: None,
        };
        let result = if let Some(editor) = self.editor.as_mut() {
            let inserted = editor.insert_block_after(after, node);
            (inserted, editor.selection().path.clone())
        } else {
            (false, Vec::new())
        };
        if result.0 {
            self.pending_focus = Some(result.1);
            self.mark_dirty();
            self.notice = Some((format!("Inserted image {alt}"), Instant::now()));
        } else {
            self.notice = Some((
                "The image could not be inserted at that position.".to_owned(),
                Instant::now(),
            ));
        }
    }

    fn paste_clipboard_image(&mut self, after: usize) {
        let mut clipboard = match arboard::Clipboard::new() {
            Ok(clipboard) => clipboard,
            Err(error) => {
                self.notice = Some((
                    format!("Could not open the clipboard: {error}"),
                    Instant::now(),
                ));
                return;
            }
        };
        let image = match clipboard.get_image() {
            Ok(image) => image,
            Err(_) => {
                self.notice = Some((
                    "The clipboard does not contain an image.".to_owned(),
                    Instant::now(),
                ));
                return;
            }
        };
        let png = match rgb_image_to_png(image.width, image.height, image.bytes.as_ref()) {
            Ok(png) => png,
            Err(error) => {
                self.notice = Some((
                    format!("Could not encode clipboard image: {error}"),
                    Instant::now(),
                ));
                return;
            }
        };
        self.insert_image_bytes(after, &png, "Pasted image");
    }

    fn paste_clipboard_rich_text(&mut self, after: usize) {
        let mut clipboard = match arboard::Clipboard::new() {
            Ok(clipboard) => clipboard,
            Err(error) => {
                self.notice = Some((
                    format!("Could not open the clipboard: {error}"),
                    Instant::now(),
                ));
                return;
            }
        };
        let html = match clipboard.get().html() {
            Ok(html) if !html.trim().is_empty() => html,
            _ => {
                self.notice = Some((
                    "The clipboard does not contain rich text.".to_owned(),
                    Instant::now(),
                ));
                return;
            }
        };
        if html.len() > 2 * 1024 * 1024 {
            self.notice = Some((
                "Clipboard rich text is larger than 2 MB and cannot be pasted.".to_owned(),
                Instant::now(),
            ));
            return;
        }
        let markdown = crate::markdown::html_to_markdown(&html);
        if markdown.trim().is_empty() {
            self.notice = Some((
                "The clipboard rich text has no supported content.".to_owned(),
                Instant::now(),
            ));
            return;
        }
        let doc = crate::markdown::from_markdown(&markdown);
        if doc.content.is_empty() {
            self.notice = Some((
                "The clipboard rich text has no supported content.".to_owned(),
                Instant::now(),
            ));
            return;
        }
        let result = if let Some(editor) = self.editor.as_mut() {
            let inserted = editor.insert_blocks_after(after, doc.content);
            (inserted, editor.selection().path.clone())
        } else {
            (false, Vec::new())
        };
        if result.0 {
            self.pending_focus = Some(result.1);
            self.mark_dirty();
            self.notice = Some(("Pasted rich text".to_owned(), Instant::now()));
        } else {
            self.notice = Some((
                "The rich text could not be pasted at that position.".to_owned(),
                Instant::now(),
            ));
        }
    }

    fn insert_image(&mut self, after: usize, path: &Path) {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "image.png".to_owned());
        let alt = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .filter(|stem| !stem.trim().is_empty())
            .unwrap_or_else(|| "image".to_owned());
        let metadata = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) => {
                self.notice = Some((format!("Could not read {name}: {error}"), Instant::now()));
                return;
            }
        };
        if !metadata.is_file() {
            self.notice = Some((format!("{name} is not a regular file"), Instant::now()));
            return;
        }
        if metadata.len() > MAX_EMBEDDED_IMAGE_BYTES as u64 {
            self.notice = Some((
                format!("{name} is larger than 2 MB and cannot be embedded"),
                Instant::now(),
            ));
            return;
        }
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.notice = Some((format!("Could not read {name}: {error}"), Instant::now()));
                return;
            }
        };
        self.insert_image_bytes(after, &bytes, &alt);
    }

    /// Copy a file into the vault's per-page attachments folder and register
    /// it as a block. The worker owns the file I/O and reports back with
    /// `AttachmentSaved`, which inserts the node at the same index.
    fn insert_attachment(&mut self, after: usize, path: &Path) {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".to_owned());
        let Some(document_id) = self.selected.clone() else {
            self.notice = Some((
                format!("Open a page to attach the file ({name})"),
                Instant::now(),
            ));
            return;
        };
        let metadata = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) => {
                self.notice = Some((format!("Could not read {name}: {error}"), Instant::now()));
                return;
            }
        };
        if !metadata.is_file() {
            self.notice = Some((format!("{name} is not a regular file"), Instant::now()));
            return;
        }
        if metadata.len() > MAX_ATTACHMENT_BYTES as u64 {
            self.notice = Some((
                format!("{name} is larger than 25 MB and cannot be attached"),
                Instant::now(),
            ));
            return;
        }
        let data = match std::fs::read(path) {
            Ok(data) => data,
            Err(error) => {
                self.notice = Some((format!("Could not read {name}: {error}"), Instant::now()));
                return;
            }
        };
        if data.len() > MAX_ATTACHMENT_BYTES {
            self.notice = Some((
                format!("{name} is larger than 25 MB and cannot be attached"),
                Instant::now(),
            ));
            return;
        }
        self.worker.send(Command::SaveAttachment {
            document_id,
            filename: name,
            data,
            after,
        });
    }

    fn insert_attachment_node(&mut self, after: usize, name: &str, path: &str) {
        let node = attachment_node(name, path);
        let result = if let Some(editor) = self.editor.as_mut() {
            let inserted = editor.insert_block_after(after, node);
            (inserted, editor.selection().path.clone())
        } else {
            (false, Vec::new())
        };
        if result.0 {
            self.pending_focus = Some(result.1);
            self.mark_dirty();
            self.notice = Some((format!("Attached {name}"), Instant::now()));
        } else {
            self.notice = Some((
                format!("Could not attach {name} on this page."),
                Instant::now(),
            ));
        }
    }

    fn import_markdown_path(&mut self, path: &Path) {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".to_owned());
        let extension = path
            .extension()
            .map(|ext| ext.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !matches!(extension.as_str(), "md" | "markdown" | "txt") {
            self.notice = Some((
                format!("Only Markdown files can be imported ({name})"),
                Instant::now(),
            ));
            return;
        }
        let metadata = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) => {
                self.notice = Some((format!("Could not read {name}: {error}"), Instant::now()));
                return;
            }
        };
        if !metadata.is_file() {
            self.notice = Some((format!("{name} is not a regular file"), Instant::now()));
            return;
        }
        if metadata.len() > 2 * 1024 * 1024 {
            self.notice = Some((format!("{name} is larger than 2 MB"), Instant::now()));
            return;
        }
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.notice = Some((format!("Could not read {name}: {error}"), Instant::now()));
                return;
            }
        };
        if bytes.len() > 2 * 1024 * 1024 {
            self.notice = Some((format!("{name} is larger than 2 MB"), Instant::now()));
            return;
        }
        let text = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(_) => {
                self.notice = Some((format!("{name} is not UTF-8 text"), Instant::now()));
                return;
            }
        };
        let doc = crate::markdown::from_markdown(&text);
        let title = imported_note_title(path);
        self.worker.send(Command::CreateNoteFromTemplate {
            title: title.clone(),
            json: doc.to_json_string(),
        });
        self.notice = Some((
            format!("Importing {name} as “{}”", clip_text(&title, 36)),
            Instant::now(),
        ));
    }

    fn file_picker_ui(&mut self, ctx: &egui::Context) {
        let Some(mut picker) = self.file_picker.take() else {
            return;
        };
        let mut close = false;
        let mut confirm: Option<PathBuf> = None;
        let mut navigate: Option<PathBuf> = None;
        let (title, action_label, hint) = match picker.purpose {
            FilePickerPurpose::RestoreBackup => (
                "Choose a vault backup",
                "Select backup",
                "Only .enclave / .db / .sqlite backups are shown.",
            ),
            FilePickerPurpose::ImportMarkdown => (
                "Import a Markdown file",
                "Import",
                "Only .md, .markdown and .txt files are shown (UTF-8, up to 2 MB).",
            ),
            FilePickerPurpose::InsertImage { .. } => (
                "Insert an image",
                "Insert image",
                "PNG, JPEG, GIF and WebP images up to 2 MB are embedded in the encrypted page and travel with it.",
            ),
            FilePickerPurpose::InsertAttachment { .. } => (
                "Attach a file",
                "Attach file",
                "Any file up to 25 MB is copied into this device's vault attachments folder.",
            ),
        };
        egui::Window::new(title)
            .id(egui::Id::unique("file-picker-window"))
            .collapsible(false)
            .resizable(true)
            .default_size([560.0, 430.0])
            .min_width(420.0)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new(hint).size(11.0).color(ui.muted()));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("Up").clicked() {
                        if let Some(parent) = picker.dir.parent() {
                            navigate = Some(parent.to_path_buf());
                        }
                    }
                    if ui.button("Home").clicked() {
                        navigate = Some(picker_start_dir());
                    }
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut picker.path_input)
                            .hint_text("Folder path")
                            .desired_width(f32::INFINITY),
                    );
                    if response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        let candidate = PathBuf::from(picker.path_input.trim());
                        if candidate.is_dir() {
                            navigate = Some(candidate);
                        } else if candidate.is_file() {
                            picker.selected = Some(candidate);
                        } else {
                            picker.error = Some("That path does not exist.".to_owned());
                        }
                    }
                });
                if let Some(error) = &picker.error {
                    ui.label(
                        egui::RichText::new(error)
                            .size(11.0)
                            .color(ui.visuals().error_fg_color),
                    );
                }
                ui.add_space(4.0);
                let entries = picker.entries.clone();
                egui::ScrollArea::vertical()
                    .id_salt("file-picker-list")
                    .max_height(270.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if entries.is_empty() {
                            ui.label(
                                egui::RichText::new("No matching files or folders here.")
                                    .size(11.5)
                                    .color(ui.faint()),
                            );
                        }
                        for entry in &entries {
                            let label = if entry.is_dir {
                                format!("{}/", entry.name)
                            } else {
                                entry.name.clone()
                            };
                            let selected = picker.selected.as_deref() == Some(entry.path.as_path());
                            let response = ui.selectable_label(selected, label);
                            if response.clicked() {
                                if entry.is_dir {
                                    navigate = Some(entry.path.clone());
                                } else {
                                    picker.selected = Some(entry.path.clone());
                                }
                            }
                            if response.double_clicked() {
                                if entry.is_dir {
                                    navigate = Some(entry.path.clone());
                                } else {
                                    confirm = Some(entry.path.clone());
                                }
                            }
                        }
                    });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if let Some(selected) = &picker.selected {
                        ui.label(
                            egui::RichText::new(clip_text(&selected.to_string_lossy(), 52))
                                .size(11.0)
                                .color(ui.muted()),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                        let can_confirm = picker
                            .selected
                            .as_deref()
                            .is_some_and(|path| path.is_file());
                        if ui
                            .add_enabled(can_confirm, egui::Button::new(action_label))
                            .clicked()
                        {
                            confirm = picker.selected.clone();
                        }
                    });
                });
            });
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if let Some(dir) = navigate {
            if dir != picker.dir && dir.is_dir() {
                picker.dir = dir;
                fill_picker_entries(&mut picker);
            }
        }
        if let Some(path) = confirm {
            if path.is_file() {
                match picker.purpose {
                    FilePickerPurpose::RestoreBackup => {
                        self.restore_path = path.to_string_lossy().into_owned();
                        self.restore_open = true;
                        self.restore_focus_pending = false;
                    }
                    FilePickerPurpose::ImportMarkdown => self.import_markdown_path(&path),
                    FilePickerPurpose::InsertImage { after } => self.insert_image(after, &path),
                    FilePickerPurpose::InsertAttachment { after } => {
                        self.insert_attachment(after, &path)
                    }
                }
                close = true;
            }
        }
        if close {
            self.file_picker = None;
        } else {
            self.file_picker = Some(picker);
        }
    }

    fn restore_ui(&mut self, ctx: &egui::Context) {
        if !self.restore_open {
            return;
        }
        let mut submit = false;
        let mut cancel = false;
        let mut browse = false;
        let mut browse_native = false;
        egui::Window::new("Restore from backup")
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .default_width(500.0)
            .show(ctx, |ui| {
                ui.label(
                    "Restoring replaces this vault with the backup and locks the app. \
                     A self-contained Enclave backup carries its password-protected key, so \
                     it restores on a fresh install with its password or recovery phrase. \
                     Legacy database-only backups need the recovery phrase unless this install \
                     already has the matching key file.",
                );
                ui.add_space(8.0);
                ui.label("Backup file");
                ui.horizontal(|ui| {
                    let path = ui.add(
                        egui::TextEdit::singleline(&mut self.restore_path)
                            .hint_text("/path/to/enclave-backup-YYYYMMDD-HHMMSS.enclave")
                            .desired_width((ui.available_width() - 190.0).max(120.0)),
                    );
                    if self.restore_focus_pending {
                        path.request_focus();
                        self.restore_focus_pending = false;
                    }
                    if ui
                        .add_sized([96.0, 22.0], egui::Button::new("Browse…"))
                        .on_hover_text("Choose a file with the system dialog")
                        .clicked()
                    {
                        browse_native = true;
                    }
                    if ui
                        .add_sized([84.0, 22.0], egui::Button::new("In-app…"))
                        .on_hover_text("Browse folders inside the app")
                        .clicked()
                    {
                        browse = true;
                    }
                });
                ui.add_space(6.0);
                ui.label("Password or 12-word recovery phrase");
                let secret = ui.add(
                    egui::TextEdit::singleline(&mut self.restore_secret)
                        .password(true)
                        .hint_text("Password or recovery phrase")
                        .desired_width(f32::INFINITY),
                );
                if secret.lost_focus()
                    && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    && self.restore_confirm
                {
                    submit = true;
                }
                ui.add_space(8.0);
                ui.checkbox(
                    &mut self.restore_confirm,
                    "I understand this replaces the current vault",
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ready = !self.restore_path.trim().is_empty()
                        && !self.restore_secret.trim().is_empty()
                        && self.restore_confirm;
                    if ui
                        .add_enabled(
                            ready,
                            egui::Button::new("Restore vault")
                                .fill(ui.accent().gamma_multiply(0.22)),
                        )
                        .clicked()
                    {
                        submit = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        if browse_native {
            self.native_restore_backup();
            return;
        }
        if browse {
            self.open_file_picker(FilePickerPurpose::RestoreBackup);
            return;
        }
        if submit && self.restore_confirm {
            let path = self.restore_path.trim().to_owned();
            let secret = std::mem::take(&mut self.restore_secret);
            self.restore_open = false;
            self.restore_path.clear();
            self.restore_confirm = false;
            self.error = None;
            self.busy = true;
            self.worker.send(Command::RestoreVault { path, secret });
        }
        if cancel {
            self.restore_open = false;
            self.restore_path.clear();
            self.restore_secret.zeroize();
            self.restore_secret.clear();
            self.restore_confirm = false;
        }
    }

    fn open_ai(&mut self) {
        self.ai_open = true;
        if !self.ai_loaded {
            self.worker.send(Command::LoadAiSettings);
        }
    }

    fn ai_ui(&mut self, ctx: &egui::Context) {
        if !self.ai_open {
            return;
        }
        let mut open = true;
        egui::Window::new("Ask AI")
            .id(egui::Id::unique("ai-panel"))
            .open(&mut open)
            .default_width(430.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("AI").size(10.0).color(ui.faint()));
                    if !self.ai_loaded {
                        ui.spinner();
                    } else if !self.ai_config.enabled {
                        ui.label(egui::RichText::new("off").size(10.0).color(ui.warning()));
                    }
                });
                if !self.ai_loaded {
                    ui.label("Loading AI settings…");
                    return;
                }
                if !self.ai_config.enabled {
                    ui.label(
                        "AI is off. It sends nothing until you enable it in AI settings and ask a question.",
                    );
                    ui.add_space(4.0);
                    if ui.button("AI settings…").clicked() {
                        self.ai_settings_open = true;
                    }
                    return;
                }
                let host = ai::url_host(&self.ai_config.provider_url).unwrap_or("provider");
                let remote = !ai::is_loopback_host(host);
                ui.horizontal(|ui| {
                    if ui.small_button("AI settings…").clicked() {
                        self.ai_settings_open = true;
                    }
                    let can_index = !self.ai_indexing && !self.ai_asking;
                    if ui
                        .add_enabled(can_index, egui::Button::new("Build index"))
                        .on_hover_text(
                            "Embed active pages into the encrypted vault for semantic retrieval.",
                        )
                        .clicked()
                    {
                        self.ai_answer.clear();
                        self.ai_sources.clear();
                        self.ai_status = Some("Starting index…".to_owned());
                        self.worker.send(Command::AiBuildIndex);
                    }
                    ui.label(
                        egui::RichText::new(format!(
                            "{} · {}{}",
                            self.ai_config.model,
                            host,
                            if remote { " (remote)" } else { "" }
                        ))
                        .size(10.0)
                        .color(ui.muted()),
                    );
                });
                ui.add_space(6.0);
                let input = ui.add(
                    egui::TextEdit::multiline(&mut self.ai_question)
                        .hint_text("Ask a question about your vault…")
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
                if self.ai_focus_pending {
                    input.request_focus();
                    self.ai_focus_pending = false;
                }
                let enter = input.has_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                ui.horizontal(|ui| {
                    let can_ask = !self.ai_asking
                        && !self.ai_indexing
                        && !self.ai_question.trim().is_empty();
                    let ask = ui
                        .add_enabled(can_ask, egui::Button::new("Ask"))
                        .clicked()
                        || (enter && can_ask);
                    if ask {
                        self.ai_answer.clear();
                        self.ai_sources.clear();
                        self.ai_status = Some("Retrieving vault context…".to_owned());
                        self.ai_asking = true;
                        self.worker.send(Command::AiAsk {
                            question: self.ai_question.trim().to_owned(),
                        });
                    }
                    if (self.ai_asking || self.ai_indexing)
                        && ui.button("Stop").clicked()
                    {
                        self.ai_status = Some("Stopping…".to_owned());
                        self.worker.send(Command::AiStop);
                    }
                    if self.ai_asking {
                        ui.spinner();
                    }
                });
                if let Some((done, total)) = self.ai_index_progress {
                    let fraction = if total == 0 {
                        0.0
                    } else {
                        done as f32 / total as f32
                    };
                    ui.add(
                        egui::ProgressBar::new(fraction)
                            .text(format!("{done} / {total} pages")),
                    );
                }
                if let Some(status) = self.ai_status.as_ref() {
                    if !status.is_empty() {
                        ui.label(
                            egui::RichText::new(status).size(11.0).color(ui.muted()),
                        );
                    }
                }
                if !self.ai_answer.is_empty() {
                    ui.separator();
                    ui.add(
                        egui::Label::new(egui::RichText::new(&self.ai_answer).size(13.0))
                            .wrap(),
                    );
                }
                if !self.ai_sources.is_empty() {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("SOURCES").size(10.0).color(ui.faint()));
                    let mut jump = None;
                    for (index, source) in self.ai_sources.iter().enumerate() {
                        if ui
                            .link(format!("[{}] {}", index + 1, clip_text(&source.title, 40)))
                            .on_hover_text(&source.snippet)
                            .clicked()
                        {
                            jump = Some(source.doc_id.clone());
                        }
                    }
                    if let Some(doc_id) = jump {
                        self.open_page_request = Some(doc_id);
                    }
                }
            });
        if !open {
            self.ai_open = false;
        }
    }

    fn ai_settings_ui(&mut self, ctx: &egui::Context) {
        if !self.ai_settings_open {
            return;
        }
        let mut open = true;
        let mut save = false;
        let mut close = false;
        let mut load_models = false;
        egui::Window::new("AI settings")
            .id(egui::Id::unique("ai-settings-window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(470.0)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("OPT-IN").size(10.0).color(ui.faint()));
                ui.checkbox(&mut self.ai_config.enabled, "Enable AI");
                ui.label(
                    egui::RichText::new(
                        "Off by default. Nothing leaves this device until you enable AI and ask a question.",
                    )
                    .size(11.0)
                    .color(ui.muted()),
                );
                ui.add_space(6.0);
                ui.label("Provider URL (OpenAI-compatible)");
                let url_changed = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.ai_config.provider_url)
                            .hint_text(ai::DEFAULT_URL)
                            .desired_width(f32::INFINITY),
                    )
                    .changed();
                if url_changed {
                    self.ai_models.clear();
                    self.ai_models_error = None;
                }
                ui.label(
                    egui::RichText::new(
                        "Local examples: Ollama http://127.0.0.1:11434/v1 · llama.cpp http://127.0.0.1:8080/v1 · LM Studio http://127.0.0.1:1234/v1",
                    )
                    .size(10.5)
                    .color(ui.faint()),
                );
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !self.ai_models_loading,
                            egui::Button::new("Load models"),
                        )
                        .on_hover_text(
                            "Ask the provider for its model list (uses the URL, enabled flag and consent above)",
                        )
                        .clicked()
                    {
                        load_models = true;
                    }
                    if self.ai_models_loading {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new("Loading models…")
                                .size(11.0)
                                .color(ui.muted()),
                        );
                    } else if !self.ai_models.is_empty() {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} model{} available",
                                self.ai_models.len(),
                                if self.ai_models.len() == 1 { "" } else { "s" }
                            ))
                            .size(11.0)
                            .color(ui.muted()),
                        );
                    }
                });
                if let Some(error) = &self.ai_models_error {
                    ui.label(
                        egui::RichText::new(error)
                            .size(11.0)
                            .color(ui.visuals().error_fg_color),
                    );
                }
                let models = self.ai_models.clone();
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label("Chat model");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.ai_config.model)
                                .hint_text(ai::DEFAULT_MODEL)
                                .desired_width(190.0),
                        );
                        if !models.is_empty() {
                            let current = if self.ai_config.model.trim().is_empty() {
                                "Pick a model".to_owned()
                            } else {
                                clip_text(self.ai_config.model.trim(), 28)
                            };
                            egui::ComboBox::from_id_salt("ai-chat-model-pick")
                                .width(190.0)
                                .selected_text(current)
                                .show_ui(ui, |ui| {
                                    for model in &models {
                                        ui.selectable_value(
                                            &mut self.ai_config.model,
                                            model.clone(),
                                            model,
                                        );
                                    }
                                });
                        }
                    });
                    ui.vertical(|ui| {
                        ui.label("Embedding model");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.ai_config.embedding_model)
                                .hint_text(ai::DEFAULT_EMBEDDING_MODEL)
                                .desired_width(190.0),
                        );
                        if !models.is_empty() {
                            let current = if self.ai_config.embedding_model.trim().is_empty() {
                                "Pick a model".to_owned()
                            } else {
                                clip_text(self.ai_config.embedding_model.trim(), 28)
                            };
                            egui::ComboBox::from_id_salt("ai-embedding-model-pick")
                                .width(190.0)
                                .selected_text(current)
                                .show_ui(ui, |ui| {
                                    for model in &models {
                                        ui.selectable_value(
                                            &mut self.ai_config.embedding_model,
                                            model.clone(),
                                            model,
                                        );
                                    }
                                });
                        }
                    });
                });
                ui.add_space(4.0);
                ui.label("API key (optional)");
                ui.add(
                    egui::TextEdit::singleline(&mut self.ai_config.api_key)
                        .password(true)
                        .desired_width(f32::INFINITY),
                );
                ui.label(
                    egui::RichText::new(
                        "Stored in this vault's encrypted settings and sent only as a Bearer token to the provider above.",
                    )
                    .size(10.5)
                    .color(ui.faint()),
                );
                ui.add_space(6.0);
                let remote_host = ai::url_host(&self.ai_config.provider_url)
                    .filter(|host| !ai::is_loopback_host(host))
                    .map(str::to_owned);
                if let Some(host) = remote_host {
                    ui.separator();
                    ui.label(
                        egui::RichText::new(format!("REMOTE PROVIDER · {host}"))
                            .size(10.0)
                            .color(ui.warning()),
                    );
                    ui.checkbox(
                        &mut self.ai_config.remote_consent,
                        "I consent to sending my questions, retrieved vault excerpts and page titles to this remote provider",
                    );
                    ui.label(
                        egui::RichText::new(
                            "Without this consent the app refuses to contact a non-loopback host.",
                        )
                        .size(10.5)
                        .color(ui.muted()),
                    );
                } else if !self.ai_config.provider_url.trim().is_empty() {
                    ui.label(
                        egui::RichText::new("Local provider (loopback only) — no remote consent needed.")
                            .size(10.5)
                            .color(ui.muted()),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
                ui.label(
                    egui::RichText::new(
                        "Questions, retrieved excerpts and page titles are sent only to this endpoint. Prompts and answers are never logged.",
                    )
                    .size(10.5)
                    .color(ui.faint()),
                );
            });
        if load_models {
            self.ai_models_loading = true;
            self.ai_models_error = None;
            self.worker.send(Command::AiListModels {
                config: self.ai_config.clone(),
            });
        }
        if save {
            self.worker.send(Command::SaveAiSettings {
                config: self.ai_config.clone(),
            });
            self.ai_status = Some("Saving AI settings…".to_owned());
            self.ai_settings_open = false;
        } else if close || !open {
            self.ai_settings_open = false;
        }
    }

    fn settings_ui(&mut self, ctx: &egui::Context) {
        let mut open = true;
        egui::Window::new("Settings")
            .open(&mut open)
            .resizable(false)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new("APPEARANCE")
                        .size(10.0)
                        .color(ui.faint()),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Theme");
                    for (id, label) in [
                        ("auto", "Auto"),
                        ("dark", "Dark"),
                        ("light", "Light"),
                        ("monochrome", "Mono"),
                    ] {
                        if ui.selectable_label(self.theme_mode == id, label).clicked() {
                            self.theme_mode = id.to_owned();
                            self.appearance_dirty = true;
                            self.worker.send(Command::SetAppearance {
                                key: "desktop_theme".to_owned(),
                                value: id.to_owned(),
                            });
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Typeface");
                    for (id, label) in crate::brand::TYPEFACES {
                        if ui.selectable_label(self.typeface == id, label).clicked() {
                            self.typeface = id.to_owned();
                            self.appearance_dirty = true;
                            self.worker.send(Command::SetAppearance {
                                key: "desktop_typeface".to_owned(),
                                value: id.to_owned(),
                            });
                        }
                    }
                });
                if self.theme_mode == "monochrome" {
                    ui.horizontal(|ui| {
                        ui.label("Accent");
                        ui.label(
                            egui::RichText::new("Grayscale only in Monochrome")
                                .size(10.5)
                                .color(ui.faint()),
                        );
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label("Accent");
                        for (id, label, color) in crate::brand::ACCENT_PRESETS {
                            let selected = self.accent == id;
                            let (rect, response) = ui
                                .allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
                            ui.painter().circle_filled(rect.center(), 9.0, color);
                            if selected {
                                ui.painter().circle_stroke(
                                    rect.center(),
                                    11.0,
                                    egui::Stroke::new(2.0, ui.paper()),
                                );
                            }
                            let response = response.on_hover_text(label);
                            if response.clicked() {
                                self.accent = id.to_owned();
                                self.accent_pending = None;
                                self.appearance_dirty = true;
                                self.worker.send(Command::SetAppearance {
                                    key: "desktop_accent".to_owned(),
                                    value: id.to_owned(),
                                });
                            }
                        }
                        ui.add_space(4.0);
                        let current = crate::brand::accent_color(&self.accent);
                        let mut rgb = [current.r(), current.g(), current.b()];
                        let response = ui
                            .scope(|ui| {
                                // The global compact style sets interact width to
                                // zero; a color well needs a real square.
                                ui.spacing_mut().interact_size = egui::vec2(24.0, 24.0);
                                egui::color_picker::color_edit_button_srgb(ui, &mut rgb)
                                    .on_hover_text("Custom accent")
                            })
                            .inner;
                        if response.changed() {
                            let value = crate::brand::accent_hex(egui::Color32::from_rgb(
                                rgb[0], rgb[1], rgb[2],
                            ));
                            self.accent = value.clone();
                            self.appearance_dirty = true;
                            self.accent_pending = Some(value);
                        }
                    });
                }
                if let Some(value) = self.accent_pending.clone() {
                    if ui.input(|input| !input.pointer.primary_down()) {
                        self.accent_pending = None;
                        self.worker.send(Command::SetAppearance {
                            key: "desktop_accent".to_owned(),
                            value,
                        });
                    } else {
                        ctx.request_repaint_after(Duration::from_millis(50));
                    }
                }
                ui.horizontal(|ui| {
                    ui.label("Background");
                    for (id, label) in [
                        ("matte", "Matte"),
                        ("soft", "Soft glow"),
                        ("glassy", "Glassy"),
                    ] {
                        if ui
                            .selectable_label(self.background_style == id, label)
                            .clicked()
                        {
                            self.background_style = id.to_owned();
                            self.appearance_dirty = true;
                            self.worker.send(Command::SetAppearance {
                                key: "desktop_background".to_owned(),
                                value: id.to_owned(),
                            });
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(self.theme_mode != "monochrome", |ui| {
                        if ui
                            .checkbox(&mut self.true_black, "True black (OLED)")
                            .on_hover_text("Pure black surfaces in dark mode")
                            .changed()
                        {
                            self.appearance_dirty = true;
                            self.worker.send(Command::SetAppearance {
                                key: "desktop_oled".to_owned(),
                                value: if self.true_black { "true" } else { "false" }.to_owned(),
                            });
                        }
                    });
                    ui.label(
                        egui::RichText::new(if self.theme_mode == "monochrome" {
                            "Fixed grayscale palette"
                        } else {
                            "Dark mode only"
                        })
                        .size(10.5)
                        .color(ui.faint()),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Corners");
                    for (id, label) in [
                        ("standard", "Standard"),
                        ("rounded", "Rounded"),
                        ("rounder", "Rounder"),
                    ] {
                        if ui
                            .selectable_label(self.corner_style == id, label)
                            .clicked()
                        {
                            self.corner_style = id.to_owned();
                            self.appearance_dirty = true;
                            self.worker.send(Command::SetAppearance {
                                key: "desktop_corners".to_owned(),
                                value: id.to_owned(),
                            });
                        }
                    }
                });
                ui.horizontal(|ui| {
                    if ui
                        .checkbox(&mut self.reduce_motion, "Reduce motion")
                        .on_hover_text("Disable interface animations")
                        .changed()
                    {
                        self.appearance_dirty = true;
                        self.worker.send(Command::SetAppearance {
                            key: "desktop_reduce_motion".to_owned(),
                            value: if self.reduce_motion { "true" } else { "false" }.to_owned(),
                        });
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Density");
                    let mut density = self.density.clone();
                    egui::ComboBox::from_id_salt("settings-density")
                        .width(110.0)
                        .selected_text(match density.as_str() {
                            "narrow" => "Narrow",
                            "wide" => "Wide",
                            _ => "Normal",
                        })
                        .show_ui(ui, |ui| {
                            for (id, label) in
                                [("narrow", "Narrow"), ("normal", "Normal"), ("wide", "Wide")]
                            {
                                ui.selectable_value(&mut density, id.to_owned(), label);
                            }
                        });
                    if density != self.density {
                        self.density = density.clone();
                        self.appearance_dirty = true;
                        self.worker.send(Command::SetAppearance {
                            key: "desktop_density".to_owned(),
                            value: density,
                        });
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Page width");
                    let mut width = self.page_width.clone();
                    egui::ComboBox::from_id_salt("settings-width")
                        .width(110.0)
                        .selected_text(match width.as_str() {
                            "compact" => "Compact",
                            "full" => "Full",
                            _ => "Wide",
                        })
                        .show_ui(ui, |ui| {
                            for (id, label) in
                                [("compact", "Compact"), ("wide", "Wide"), ("full", "Full")]
                            {
                                ui.selectable_value(&mut width, id.to_owned(), label);
                            }
                        });
                    if width != self.page_width {
                        self.page_width = width.clone();
                        self.appearance_dirty = true;
                        self.worker.send(Command::SetAppearance {
                            key: "desktop_page_width".to_owned(),
                            value: width,
                        });
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Editor font");
                    let mut font = self.editor_font.clone();
                    egui::ComboBox::from_id_salt("settings-editor-font")
                        .width(110.0)
                        .selected_text(match font.as_str() {
                            "small" => "Small",
                            "large" => "Large",
                            "xlarge" => "Extra large",
                            _ => "Default",
                        })
                        .show_ui(ui, |ui| {
                            for (id, label) in [
                                ("small", "Small"),
                                ("normal", "Default"),
                                ("large", "Large"),
                                ("xlarge", "Extra large"),
                            ] {
                                ui.selectable_value(&mut font, id.to_owned(), label);
                            }
                        });
                    if font != self.editor_font {
                        self.editor_font = font.clone();
                        self.worker.send(Command::SetAppearance {
                            key: "desktop_editor_font".to_owned(),
                            value: font,
                        });
                    }
                });
                ui.add_space(10.0);
                ui.separator();
                ui.label(egui::RichText::new("VAULT").size(10.0).color(ui.faint()));
                ui.horizontal(|ui| {
                    if ui
                        .button("Back up vault")
                        .on_hover_text("Write an encrypted snapshot to the exports folder")
                        .clicked()
                    {
                        self.worker.send(Command::BackupVault);
                    }
                    if ui
                        .button("Restore from backup…")
                        .on_hover_text("Replace this vault with a backup of the same vault")
                        .clicked()
                    {
                        self.settings_open = false;
                        self.open_restore();
                    }
                });
                ui.add_space(10.0);
                ui.separator();
                ui.label(egui::RichText::new("ABOUT").size(10.0).color(ui.faint()));
                ui.label("Enclave desktop · local-first · encrypted at rest");
                ui.label(
                    egui::RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION")))
                        .size(11.0)
                        .color(ui.muted()),
                );
                ui.horizontal(|ui| {
                    ui.label("Update channel");
                    for (id, label) in [("stable", "Stable"), ("beta", "Beta (pre-releases)")] {
                        if ui
                            .selectable_label(self.update_channel == id, label)
                            .clicked()
                        {
                            self.update_channel = id.to_owned();
                            self.update_status = None;
                            self.update_path = None;
                            self.worker.send(Command::SetUpdateChannel(id.to_owned()));
                        }
                    }
                });
                ui.horizontal(|ui| {
                    let update_label = if self.update_checking {
                        "Checking…"
                    } else {
                        "Check for updates"
                    };
                    if ui
                        .add_enabled(
                            !self.update_checking && !self.update_downloading,
                            egui::Button::new(update_label),
                        )
                        .clicked()
                    {
                        self.update_checking = true;
                        self.update_status = None;
                        self.update_path = None;
                        self.error = None;
                        self.worker.send(Command::CheckUpdate);
                    }
                    if let Some(status) = &self.update_status {
                        let message = if status.update_available {
                            format!(
                                "{} → {}",
                                status.current_version, status.latest_version
                            )
                        } else {
                            format!("Up to date ({})", status.current_version)
                        };
                        ui.label(egui::RichText::new(message).size(11.0).color(ui.muted()));
                    }
                });
                if let Some(status) = self.update_status.clone() {
                    if status.update_available {
                        let asset = status.asset_name.as_deref().unwrap_or("installer");
                        let size = status
                            .asset_size
                            .map(|bytes| format!(" · {:.1} MB", bytes as f64 / 1_048_576.0))
                            .unwrap_or_default();
                        ui.label(
                            egui::RichText::new(format!("{asset}{size}"))
                                .size(10.5)
                                .color(ui.faint()),
                        );
                        ui.horizontal(|ui| {
                            let label = if self.update_downloading {
                                "Downloading…"
                            } else {
                                "Download update"
                            };
                            if ui
                                .add_enabled(
                                    !self.update_downloading,
                                    egui::Button::new(label),
                                )
                                .on_hover_text("Verified against SHA-256 and the release signature before saving")
                                .clicked()
                            {
                                self.update_downloading = true;
                                self.update_path = None;
                                self.error = None;
                                self.worker.send(Command::DownloadUpdate);
                            }
                            if let Some(path) = &self.update_path {
                                ui.label(
                                    egui::RichText::new(format!("Saved to {path}"))
                                        .size(10.5)
                                        .color(ui.muted()),
                                );
                            }
                        });
                        if !status.notes.trim().is_empty() {
                            egui::ScrollArea::vertical()
                                .id_salt("update-notes")
                                .max_height(120.0)
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(status.notes.trim())
                                            .size(10.5)
                                            .color(ui.muted()),
                                    );
                                });
                        }
                    }
                }
                ui.add_space(8.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("AI").size(10.0).color(ui.faint()));
                    if ui.button("AI settings…").clicked() {
                        self.ai_settings_open = true;
                    }
                    ui.label(
                        egui::RichText::new(if self.ai_config.enabled {
                            "Enabled (opt-in)"
                        } else {
                            "Off (opt-in)"
                        })
                        .size(10.5)
                        .color(ui.muted()),
                    );
                });
                if ui.button("Keyboard shortcuts…").clicked() {
                    self.settings_open = false;
                    self.shortcuts_open = true;
                }
            });
        if !open {
            self.settings_open = false;
            if let Some(value) = self.accent_pending.take() {
                self.worker.send(Command::SetAppearance {
                    key: "desktop_accent".to_owned(),
                    value,
                });
            }
        }
    }

    fn sidebar_ui(&mut self, ui: &mut egui::Ui) {
        let sidebar_width = match self.density.as_str() {
            "narrow" => 232.0,
            "wide" => 300.0,
            _ => 260.0,
        };
        egui::Panel::left("sidebar")
            .resizable(false)
            .default_size(sidebar_width)
            .frame(
                egui::Frame::new()
                    .fill(ui.surface())
                    .inner_margin(egui::Margin::symmetric(10, 10)),
            )
            .show(ui, |ui| {
                let mut intents = Vec::new();
                ui.horizontal(|ui| {
                    crate::brand::mark(ui, 22.0);
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new("Enclave")
                            .size(17.0)
                            .family(crate::brand::semibold()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new("‹").frame(false))
                            .on_hover_text("Collapse sidebar (Ctrl/Cmd+B)")
                            .clicked()
                        {
                            self.sidebar_open = false;
                        }
                    });
                });
                ui.add_space(10.0);
                let home_active = !self.show_archive
                    && !self.graph_open
                    && self.selected.is_none()
                    && self.active_folder.is_none()
                    && self.active_tag.is_none();
                if nav_row(ui, "Home", home_active).clicked() {
                    intents.push(HomeIntent::Home);
                }
                if nav_row(ui, "Search", false).clicked() {
                    intents.push(HomeIntent::Search);
                }
                if nav_row(ui, "Graph", self.graph_open).clicked() {
                    intents.push(HomeIntent::Graph);
                }
                if nav_row(ui, "Sync", self.sync_open).clicked() {
                    intents.push(HomeIntent::Sync);
                }
                if nav_row(ui, "AI", self.ai_open).clicked() {
                    intents.push(HomeIntent::Ai);
                }
                ui.add_space(6.0);
                ui.separator();

                let footer_height = 108.0;
                let scroll_height = (ui.available_height() - footer_height).max(140.0);
                egui::ScrollArea::vertical()
                    .id_salt("sidebar-scroll")
                    .max_height(scroll_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let visible = self.visible_notes();
                        let favorites: Vec<&NoteSummary> =
                            self.notes.iter().filter(|note| note.is_favorite).collect();
                        let pages: Vec<&NoteSummary> =
                            if self.active_folder.is_some() || self.active_tag.is_some() {
                                visible.clone()
                            } else {
                                visible
                                    .iter()
                                    .copied()
                                    .filter(|note| note.folder_id.is_none())
                                    .collect()
                            };

                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("PAGES").size(10.0).color(ui.faint()));
                            ui.label(
                                egui::RichText::new(self.notes.len().to_string())
                                    .size(10.0)
                                    .color(ui.faint()),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(egui::Button::new("+").frame(false))
                                        .on_hover_text("New folder")
                                        .clicked()
                                    {
                                        intents.push(HomeIntent::NewFolder);
                                    }
                                },
                            );
                        });
                        ui.add_space(2.0);
                        if !favorites.is_empty() {
                            ui.label(
                                egui::RichText::new("Favorites")
                                    .size(10.5)
                                    .color(ui.faint()),
                            );
                            for note in favorites {
                                let selected = self.selected.as_deref() == Some(note.id.as_str());
                                if let Some(intent) = sidebar_note_row(
                                    ui,
                                    note,
                                    &self.folders,
                                    selected,
                                    "favorites-list",
                                ) {
                                    intents.push(intent);
                                }
                            }
                            ui.add_space(4.0);
                        }

                        if self.active_folder.is_none() {
                            let tree = folder_tree_order(&self.folders);
                            for (folder_index, depth) in tree {
                                let folder = &self.folders[folder_index];
                                let count = self
                                    .notes
                                    .iter()
                                    .filter(|note| {
                                        note.folder_id.as_deref() == Some(folder.id.as_str())
                                    })
                                    .count();
                                let active =
                                    self.active_folder.as_deref() == Some(folder.id.as_str());
                                let response = sidebar_folder_row(ui, folder, count, active, depth);
                                if response.clicked() {
                                    intents.push(HomeIntent::SelectFolder(Some(folder.id.clone())));
                                }
                                response.context_menu(|ui| {
                                    if ui.button("New subfolder…").clicked() {
                                        intents.push(HomeIntent::NewSubfolder(folder.id.clone()));
                                    }
                                    ui.menu_button("Move to", |ui| {
                                        if folder.parent_id.is_some()
                                            && ui.button("Top level").clicked()
                                        {
                                            intents.push(HomeIntent::MoveFolder {
                                                id: folder.id.clone(),
                                                parent_id: None,
                                            });
                                        }
                                        let blocked = folder_descendants(&self.folders, &folder.id);
                                        for (candidate_index, candidate_depth) in
                                            folder_tree_order(&self.folders)
                                        {
                                            let candidate = &self.folders[candidate_index];
                                            if candidate.id == folder.id
                                                || blocked.contains(&candidate.id)
                                                || folder.parent_id.as_deref()
                                                    == Some(candidate.id.as_str())
                                            {
                                                continue;
                                            }
                                            let label = format!(
                                                "{}{}",
                                                "  ".repeat(candidate_depth),
                                                candidate.name
                                            );
                                            if ui.button(label).clicked() {
                                                intents.push(HomeIntent::MoveFolder {
                                                    id: folder.id.clone(),
                                                    parent_id: Some(candidate.id.clone()),
                                                });
                                            }
                                        }
                                    });
                                    if ui.button("Rename…").clicked() {
                                        intents.push(HomeIntent::RenameFolderStart {
                                            id: folder.id.clone(),
                                            name: folder.name.clone(),
                                        });
                                    }
                                    if ui.button("Delete").clicked() {
                                        intents.push(HomeIntent::DeleteFolder(folder.id.clone()));
                                    }
                                });
                            }
                        } else if let Some(folder_id) = &self.active_folder {
                            let name = self
                                .folders
                                .iter()
                                .find(|folder| &folder.id == folder_id)
                                .map(|folder| folder.name.clone())
                                .unwrap_or_else(|| "Folder".to_owned());
                            section_label(ui, &name, Some(pages.len()));
                        }

                        if self.active_folder.is_none() {
                            section_label(ui, "Notes", Some(pages.len()));
                        }
                        if pages.is_empty() {
                            ui.label(
                                egui::RichText::new("No pages here yet.")
                                    .size(11.5)
                                    .color(ui.faint()),
                            );
                        }
                        for note in &pages {
                            let selected = self.selected.as_deref() == Some(note.id.as_str());
                            if let Some(intent) =
                                sidebar_note_row(ui, note, &self.folders, selected, "pages")
                            {
                                intents.push(intent);
                            }
                        }

                        ui.add_space(8.0);
                        section_label(ui, "Tags", Some(self.tags.len()));
                        if self.tags.is_empty() {
                            ui.label(
                                egui::RichText::new("Right-click a page to add tags.")
                                    .size(10.5)
                                    .color(ui.faint()),
                            );
                        }
                        for tag in &self.tags {
                            let active = self.active_tag.as_deref() == Some(tag.name.as_str());
                            if tag_row(ui, &tag.name, tag.count, active).clicked() {
                                let next = if active { None } else { Some(tag.name.clone()) };
                                intents.push(HomeIntent::SelectTag(next));
                            }
                        }

                        ui.add_space(8.0);
                        ui.separator();
                        let trash_label = format!("Trash · {}", self.archived.len());
                        if nav_row(ui, &trash_label, self.show_archive).clicked() {
                            intents.push(HomeIntent::Trash);
                        }
                        if nav_row(ui, "Settings", self.settings_open).clicked() {
                            intents.push(HomeIntent::Settings);
                        }
                    });

                ui.separator();
                let width = ui.available_width();
                if ui
                    .add_sized(
                        [width, 34.0],
                        egui::Button::new(
                            egui::RichText::new("+  New page")
                                .size(13.5)
                                .color(ui.paper()),
                        )
                        .fill(ui.accent().gamma_multiply(0.16))
                        .stroke(egui::Stroke::NONE)
                        .corner_radius(ui_corner(ui, 8)),
                    )
                    .clicked()
                {
                    intents.push(HomeIntent::NewNote);
                }
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_sized([64.0, 26.0], egui::Button::new("Command").small())
                        .on_hover_text("Command palette (Ctrl/Cmd+K)")
                        .clicked()
                    {
                        intents.push(HomeIntent::Search);
                    }
                    let mut minutes = self.auto_lock_minutes;
                    egui::ComboBox::from_id_salt("auto-lock")
                        .width(74.0)
                        .selected_text(auto_lock_label(minutes))
                        .show_ui(ui, |ui| {
                            for value in [0, 1, 5, 15, 30] {
                                ui.selectable_value(&mut minutes, value, auto_lock_label(value));
                            }
                        });
                    if minutes != self.auto_lock_minutes {
                        self.auto_lock_minutes = minutes;
                        self.last_activity = Instant::now();
                        self.worker.send(Command::SetAutoLock(minutes));
                    }
                    if ui
                        .add_sized([46.0, 26.0], egui::Button::new("Lock"))
                        .clicked()
                    {
                        self.lock_now();
                    }
                });

                for intent in intents {
                    self.apply_home_intent(intent);
                }
            });
    }

    fn central_ui(&mut self, ui: &mut egui::Ui) {
        let left = if self.sidebar_open { 30 } else { 58 };
        let central_fill = if self.background_style == "matte" {
            ui.bg()
        } else {
            egui::Color32::TRANSPARENT
        };
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(central_fill)
                    .inner_margin(egui::Margin {
                        left,
                        right: 30,
                        top: 18,
                        bottom: 18,
                    }),
            )
            .show(ui, |ui| {
                if self.show_archive {
                    self.archive_ui(ui);
                    return;
                }
                if self.graph_open {
                    self.graph_ui(ui);
                    return;
                }
                let note = self
                    .selected
                    .as_ref()
                    .and_then(|id| self.notes.iter().find(|note| &note.id == id))
                    .cloned();
                match note {
                    Some(note) if self.editor.is_some() => self.editor_ui(ui, &note),
                    Some(note) => {
                        ui.add_space(16.0);
                        ui.heading(&note.title);
                        ui.label(egui::RichText::new("Loading the page through the core…").weak());
                    }
                    None => self.home_ui(ui),
                }
            });
        if let Some(doc_id) = self.open_page_request.take() {
            if self.notes.iter().any(|note| note.id == doc_id) {
                self.select_note(doc_id);
            }
        }
    }

    fn home_ui(&mut self, ui: &mut egui::Ui) {
        let mut intents = Vec::new();
        let hour = jiff::Timestamp::now()
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .hour();
        let greeting = match hour {
            0..=11 => "Good morning",
            12..=17 => "Good afternoon",
            _ => "Good evening",
        };
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new(greeting)
                        .size(26.0)
                        .family(crate::brand::semibold()),
                );
                ui.label(
                    egui::RichText::new(
                        "Your encrypted workspace — everything stays on this device.",
                    )
                    .size(13.0)
                    .color(ui.muted()),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.view_controls(ui);
            });
        });
        ui.add_space(18.0);

        let width = ui.available_width();
        if width >= 820.0 {
            ui.horizontal_top(|ui| {
                let main_width = (ui.available_width() - 322.0).max(360.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(main_width, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        let visible = self.visible_notes();
                        home_main_ui(
                            ui,
                            &visible,
                            &self.folders,
                            self.note_layout,
                            self.selected.as_deref(),
                            self.show_all_home,
                            self.active_folder.as_ref(),
                            self.active_tag.as_ref(),
                            &mut intents,
                        );
                    },
                );
                ui.add_space(22.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(300.0, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        let favorites: Vec<&NoteSummary> =
                            self.notes.iter().filter(|note| note.is_favorite).collect();
                        home_rail_ui(ui, &favorites, &self.folders, &mut intents);
                    },
                );
            });
        } else {
            home_actions_row(ui, &mut intents);
            ui.add_space(14.0);
            let visible = self.visible_notes();
            home_main_ui(
                ui,
                &visible,
                &self.folders,
                self.note_layout,
                self.selected.as_deref(),
                self.show_all_home,
                self.active_folder.as_ref(),
                self.active_tag.as_ref(),
                &mut intents,
            );
            let favorites: Vec<&NoteSummary> =
                self.notes.iter().filter(|note| note.is_favorite).collect();
            if !favorites.is_empty() {
                ui.add_space(16.0);
                home_rail_ui(ui, &favorites, &self.folders, &mut intents);
            }
        }

        for intent in intents {
            self.apply_home_intent(intent);
        }
    }

    fn archive_ui(&mut self, ui: &mut egui::Ui) {
        ui.label(
            egui::RichText::new("Trash")
                .size(26.0)
                .family(crate::brand::semibold()),
        );
        ui.label(
            egui::RichText::new(
                "Archived pages stay encrypted in the vault. Restore them or delete permanently.",
            )
            .size(13.0)
            .color(ui.muted()),
        );
        ui.add_space(16.0);
        let archived = self.archived.clone();
        if archived.is_empty() {
            ui.label(egui::RichText::new("The trash is empty.").color(ui.faint()));
            return;
        }
        egui::Frame::new()
            .fill(ui.surface())
            .stroke(egui::Stroke::new(1.0, ui.outline()))
            .corner_radius(ui_corner(ui, 10))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                for note in archived {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("▤").size(12.0).color(ui.faint()));
                        ui.label(
                            egui::RichText::new(&note.title)
                                .size(13.5)
                                .color(ui.paper()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Delete permanently").clicked() {
                                self.pending_delete = Some(note.id.clone());
                            }
                            if ui.button("Restore").clicked() {
                                self.worker.send(Command::RestoreNote(note.id.clone()));
                            }
                        });
                    });
                    ui.separator();
                }
            });
    }

    fn apply_block_action(&mut self, action: BlockAction) {
        let Some(path) = self.focused_block.clone() else {
            return;
        };
        let offset = self.focused_range.map(|(start, _)| start).unwrap_or(0);
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        editor.set_selection(Selection::caret(path, offset));
        match action {
            BlockAction::MoveUp => {
                editor.move_block(true);
            }
            BlockAction::MoveDown => {
                editor.move_block(false);
            }
            BlockAction::Duplicate => {
                editor.duplicate_block();
            }
            BlockAction::Delete => {
                editor.delete_block();
            }
            BlockAction::Paragraph => {
                editor.set_block_type("paragraph");
            }
            BlockAction::Heading(level) => {
                editor.set_heading_level(level);
            }
            BlockAction::List(list) => {
                editor.set_list_type(list);
            }
            BlockAction::Code => {
                editor.set_block_type("codeBlock");
            }
        }
        self.pending_focus = Some(editor.selection().path.clone());
        self.mark_dirty();
    }

    fn apply_mark(&mut self, mark: &str) {
        let (Some(path), Some((start, end))) = (self.focused_block.clone(), self.focused_range)
        else {
            return;
        };
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        editor.set_selection(Selection::range(path.clone(), start, end));
        editor.toggle_mark(ProseMirrorMark::new(mark));
        self.pending_focus = Some(path);
        self.mark_dirty();
    }

    fn mark_bubble_ui(&mut self, ctx: &egui::Context) {
        if self.whiteboard_mode
            || self.graph_open
            || self.markdown_open
            || self.bookmark_modal.is_some()
            || self.video_modal.is_some()
            || self.database_options_modal.is_some()
            || self.database_relation_modal.is_some()
            || self.page_embed_modal.is_some()
            || self.block_insert.is_some()
            || self.slash.is_some()
            || self.meta_open
            || self.settings_open
            || self.palette_open
            || self.editor.is_none()
        {
            return;
        }
        let (Some(_path), Some((start, end)), Some(rect)) = (
            self.focused_block.as_ref(),
            self.focused_range,
            self.focused_rect,
        ) else {
            return;
        };
        if start >= end {
            return;
        }
        let x = (rect.center().x - 86.0).clamp(8.0, 1100.0);
        let y = (rect.top() - 42.0).max(8.0);
        let mut chosen = None;
        egui::Area::new(egui::Id::unique("mark-bubble"))
            .fixed_pos(egui::pos2(x, y))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(ui.surface())
                    .stroke(egui::Stroke::new(1.0, ui.outline()))
                    .corner_radius(ui_corner(ui, 8))
                    .inner_margin(egui::Margin::symmetric(4, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (label, mark) in [
                                ("B", "bold"),
                                ("I", "italic"),
                                ("S", "strike"),
                                ("</>", "code"),
                            ] {
                                let text = match label {
                                    "B" => egui::RichText::new(label).strong(),
                                    "I" => egui::RichText::new(label).italics(),
                                    "S" => egui::RichText::new(label).strikethrough(),
                                    _ => egui::RichText::new(label).monospace(),
                                };
                                if ui
                                    .add(egui::Button::new(text).frame(false))
                                    .on_hover_text(match mark {
                                        "bold" => "Bold",
                                        "italic" => "Italic",
                                        "strike" => "Strikethrough",
                                        _ => "Inline code",
                                    })
                                    .clicked()
                                {
                                    chosen = Some(mark);
                                }
                            }
                        });
                    });
            });
        if let Some(mark) = chosen {
            self.apply_mark(mark);
        }
    }

    fn apply_slash_command(&mut self, command: SlashCommand) {
        let Some(state) = self.slash.take() else {
            return;
        };
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let len = editor
            .doc()
            .node(&state.path)
            .map(|node| node.inline_text().chars().count())
            .unwrap_or(0);
        editor.set_selection(Selection::caret(state.path.clone(), len));
        editor.replace_range(state.path.clone(), 0, len, "");
        editor.set_selection(Selection::caret(state.path.clone(), 0));
        let bookmark_after = (command == SlashCommand::Bookmark)
            .then(|| state.path.first().copied())
            .flatten();
        let page_embed_after = (command == SlashCommand::PageEmbed)
            .then(|| state.path.first().copied())
            .flatten();
        let video_after = (command == SlashCommand::Video)
            .then(|| state.path.first().copied())
            .flatten();
        let page_link_path = (command == SlashCommand::PageLink).then(|| state.path.clone());
        let image_after = (command == SlashCommand::Image)
            .then(|| state.path.first().copied())
            .flatten();
        let file_after = (command == SlashCommand::File)
            .then(|| state.path.first().copied())
            .flatten();
        let focus = match command {
            SlashCommand::Paragraph => {
                editor.set_block_type("paragraph");
                Some(state.path.clone())
            }
            SlashCommand::Heading1 => {
                editor.set_heading_level(1);
                Some(state.path.clone())
            }
            SlashCommand::Heading2 => {
                editor.set_heading_level(2);
                Some(state.path.clone())
            }
            SlashCommand::Heading3 => {
                editor.set_heading_level(3);
                Some(state.path.clone())
            }
            SlashCommand::BulletList => {
                editor.set_list_type("bulletList");
                Some(editor.selection().path.clone())
            }
            SlashCommand::OrderedList => {
                editor.set_list_type("orderedList");
                Some(editor.selection().path.clone())
            }
            SlashCommand::TaskList => {
                editor.set_list_type("taskList");
                Some(editor.selection().path.clone())
            }
            SlashCommand::CodeBlock => {
                editor.set_block_type("codeBlock");
                Some(state.path.clone())
            }
            SlashCommand::Callout => {
                editor.set_callout("info");
                Some(editor.selection().path.clone())
            }
            SlashCommand::Bookmark => None,
            SlashCommand::Video => None,
            SlashCommand::PageEmbed => None,
            SlashCommand::PageLink => Some(state.path.clone()),
            SlashCommand::Image => None,
            SlashCommand::File => None,
            SlashCommand::Database => {
                let data = crate::database::default_json();
                editor.set_database(&data);
                Some(editor.selection().path.clone())
            }
            SlashCommand::ToggleBlock => {
                editor.set_toggle_block();
                Some(editor.selection().path.clone())
            }
            SlashCommand::Table => {
                editor.insert_table(2, 2);
                Some(editor.selection().path.clone())
            }
        };
        self.pending_focus = focus;
        self.mark_dirty();
        if let Some(after) = bookmark_after {
            self.open_bookmark_new(after);
        }
        if let Some(after) = video_after {
            self.open_video_new(after);
        }
        if let Some(after) = page_embed_after {
            self.open_page_embed_new(after);
        }
        if let Some(path) = page_link_path {
            self.open_page_link(path);
        }
        if let Some(after) = image_after {
            self.open_file_picker(FilePickerPurpose::InsertImage { after });
        }
        if let Some(after) = file_after {
            self.open_file_picker(FilePickerPurpose::InsertAttachment { after });
        }
    }

    fn update_page_link(&mut self, trigger: Option<(NodePath, usize, usize, String)>) {
        let Some((path, start, end, query)) = trigger else {
            self.page_link = None;
            return;
        };
        let same = self
            .page_link
            .as_ref()
            .is_some_and(|link| link.path == path && link.start == start);
        if same {
            let link = self.page_link.as_mut().expect("checked above");
            if link.query != query {
                link.query = query;
                link.selection = 0;
            }
            link.end = end;
        } else {
            self.page_link = Some(PageLinkState {
                path,
                start,
                end,
                query,
                selection: 0,
            });
        }
    }

    /// Handle keyboard input for the page-link menu before the editor renders,
    /// so arrows do not also move the text caret and Enter inserts the link
    /// instead of splitting the block.
    fn page_link_keyboard(&mut self, ctx: &egui::Context) {
        let Some(mut link) = self.page_link.take() else {
            return;
        };
        let matches = page_link_matches(&self.notes, &link.query);
        if matches.is_empty() {
            self.page_link = Some(link);
            return;
        }
        link.selection = link.selection.min(matches.len() - 1);
        let down =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
        let up =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
        if down {
            link.selection = (link.selection + 1).min(matches.len() - 1);
        }
        if up {
            link.selection = link.selection.saturating_sub(1);
        }
        let confirm =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        if confirm {
            let title = page_link_display_title(matches[link.selection]).to_owned();
            self.apply_page_link(ctx, &link, &title);
            return;
        }
        self.page_link = Some(link);
    }

    fn apply_page_link(&mut self, ctx: &egui::Context, link: &PageLinkState, title: &str) {
        let replacement = format!("[[{title}]] ");
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        if editor.replace_range(link.path.clone(), link.start, link.end, &replacement) {
            let path = editor.selection().path.clone();
            let caret = editor.selection().head;
            ctx.data_mut(|data| {
                data.insert_temp(egui::Id::unique(("pending-caret", path.clone())), caret)
            });
            self.pending_focus = Some(path);
            self.mark_dirty();
        }
    }

    fn page_link_ui(&mut self, ctx: &egui::Context) {
        let Some(mut link) = self.page_link.take() else {
            return;
        };
        if self.focused_block.as_deref() != Some(link.path.as_slice()) {
            return;
        }
        let matches: Vec<String> = page_link_matches(&self.notes, &link.query)
            .into_iter()
            .map(|note| page_link_display_title(note).to_owned())
            .collect();
        link.selection = link.selection.min(matches.len().saturating_sub(1));
        let mut chosen: Option<String> = None;
        let pos = self
            .focused_rect
            .map(|rect| egui::pos2(rect.left(), rect.bottom() + 4.0))
            .unwrap_or_else(|| ctx.content_rect().center_top() + egui::vec2(0.0, 140.0));
        egui::Window::new("page-link-menu")
            .id(egui::Id::unique("page-link-menu"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                ui.set_min_width(240.0);
                ui.label(
                    egui::RichText::new("LINK TO PAGE")
                        .size(10.0)
                        .color(ui.faint()),
                );
                if matches.is_empty() {
                    ui.weak("No matching pages.");
                }
                for (index, title) in matches.iter().enumerate() {
                    if ui
                        .selectable_label(index == link.selection, format!("[[{title}]]"))
                        .clicked()
                    {
                        chosen = Some(title.clone());
                    }
                }
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("↑↓ choose · Enter insert · Esc close")
                        .size(10.0)
                        .color(ui.faint()),
                );
            });
        if let Some(title) = chosen {
            self.apply_page_link(ctx, &link, &title);
            return;
        }
        if ctx.input(|input| input.pointer.any_click()) {
            return;
        }
        self.page_link = Some(link);
    }

    fn slash_ui(&mut self, ctx: &egui::Context) {
        let Some(state) = self.slash.clone() else {
            return;
        };
        let matches: Vec<SlashCommand> = SlashCommand::ALL
            .iter()
            .copied()
            .filter(|command| command.label().to_lowercase().contains(&state.query))
            .collect();
        let mut run = None;
        let mut close = false;
        let selected = state.selection.min(matches.len().saturating_sub(1));
        egui::Window::new("slash-menu")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 132.0))
            .default_width(330.0)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("BLOCKS").size(10.0).color(ui.faint()));
                if matches.is_empty() {
                    ui.weak("No matching blocks.");
                }
                for (index, command) in matches.iter().enumerate() {
                    if ui
                        .selectable_label(index == selected, command.label())
                        .clicked()
                    {
                        run = Some(*command);
                    }
                }
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("↑↓ move · Enter insert · Esc close")
                        .size(10.5)
                        .color(ui.faint()),
                );
                if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
                if ui.input(|input| input.key_pressed(egui::Key::ArrowDown)) && !matches.is_empty()
                {
                    if let Some(state) = &mut self.slash {
                        state.selection = (selected + 1) % matches.len();
                    }
                }
                if ui.input(|input| input.key_pressed(egui::Key::ArrowUp)) && !matches.is_empty() {
                    if let Some(state) = &mut self.slash {
                        state.selection = (selected + matches.len() - 1) % matches.len();
                    }
                }
                if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    if let Some(command) = matches.get(selected) {
                        run = Some(*command);
                    }
                }
            });
        if let Some(command) = run {
            self.apply_slash_command(command);
        }
        if close {
            self.slash = None;
            self.page_link = None;
        }
    }

    fn set_page_meta(&mut self, id: &str, icon: Option<String>, cover: Option<String>) {
        self.page_icon = icon.clone().unwrap_or_default();
        self.page_cover = cover.clone().unwrap_or_default();
        self.icon_error = None;
        self.busy = true;
        self.worker.send(Command::SetPageMeta {
            id: id.to_owned(),
            icon,
            cover,
        });
    }

    fn choose_icon_image(&mut self, id: &str) {
        let Some(path) = native_open_file(
            "Choose a page icon",
            "Image",
            &["png", "jpg", "jpeg", "gif", "webp"],
        ) else {
            return;
        };
        match read_page_icon_file(&path) {
            Ok(uri) => {
                let cover = if self.page_cover.is_empty() {
                    None
                } else {
                    Some(self.page_cover.clone())
                };
                self.set_page_meta(id, Some(uri), cover);
            }
            Err(error) => self.icon_error = Some(error),
        }
    }

    fn page_meta_ui(&mut self, ctx: &egui::Context, id: String) {
        let mut open = true;
        let mut upload_icon = false;
        egui::Window::new("Page icon & cover")
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .default_width(430.0)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("ICON").size(10.0).color(ui.faint()));
                if crate::brand::is_monochrome(ui.ctx()) {
                    ui.label(
                        egui::RichText::new(
                            "Page icons are hidden in Monochrome; covers render in grayscale.",
                        )
                        .size(11.0)
                        .color(ui.muted()),
                    );
                } else {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Search").size(11.0).color(ui.muted()));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.icon_search)
                                .hint_text("work, idea, check, travel…")
                                .desired_width(210.0),
                        );
                        if !self.icon_search.is_empty() && ui.small_button("Clear").clicked() {
                            self.icon_search.clear();
                        }
                    });
                    let matches = filter_emojis(&self.icon_search, 80);
                    egui::ScrollArea::vertical()
                        .id_salt("emoji-results")
                        .max_height(150.0)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                if matches.is_empty() {
                                    ui.label(
                                        egui::RichText::new("No emoji matches.")
                                            .size(11.0)
                                            .color(ui.muted()),
                                    );
                                }
                                for icon in matches {
                                    if ui
                                        .selectable_label(
                                            self.page_icon == icon,
                                            egui::RichText::new(icon).size(18.0),
                                        )
                                        .clicked()
                                    {
                                        let cover = if self.page_cover.is_empty() {
                                            None
                                        } else {
                                            Some(self.page_cover.clone())
                                        };
                                        self.set_page_meta(&id, Some(icon.to_owned()), cover);
                                    }
                                }
                            });
                        });
                }
                if !crate::brand::is_monochrome(ui.ctx()) {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui
                            .button("Upload image…")
                            .on_hover_text("Use a PNG, JPEG, GIF or WebP image up to 512 KB")
                            .clicked()
                        {
                            upload_icon = true;
                        }
                        if is_custom_icon(&self.page_icon) {
                            if let Some(image) = page_icon_image(&self.page_icon, 24.0) {
                                ui.add(image);
                            }
                            ui.label(
                                egui::RichText::new("Custom icon")
                                    .size(11.0)
                                    .color(ui.muted()),
                            );
                        }
                    });
                    if let Some(error) = &self.icon_error {
                        ui.label(
                            egui::RichText::new(error)
                                .size(11.0)
                                .color(ui.visuals().error_fg_color),
                        );
                    }
                }
                if !self.page_icon.is_empty() && ui.small_button("Remove icon").clicked() {
                    let cover = if self.page_cover.is_empty() {
                        None
                    } else {
                        Some(self.page_cover.clone())
                    };
                    self.set_page_meta(&id, None, cover);
                }
                ui.add_space(8.0);
                ui.label(egui::RichText::new("COVER").size(10.0).color(ui.faint()));
                ui.horizontal(|ui| {
                    for (cover, start, end) in COVERS {
                        let selected = self.page_cover == cover;
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(54.0, 32.0), egui::Sense::click());
                        paint_gradient(
                            ui.painter(),
                            rect,
                            mono_color(ui, start),
                            mono_color(ui, end),
                        );
                        ui.painter().rect_stroke(
                            rect,
                            egui::CornerRadius::ZERO,
                            egui::Stroke::new(
                                if selected { 2.0 } else { 1.0 },
                                if selected { ui.paper() } else { ui.outline() },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        if response.clicked() {
                            let icon = if self.page_icon.is_empty() {
                                None
                            } else {
                                Some(self.page_icon.clone())
                            };
                            self.set_page_meta(&id, icon, Some(cover.to_owned()));
                        }
                    }
                });
                if !self.page_cover.is_empty() && ui.small_button("Remove cover").clicked() {
                    let icon = if self.page_icon.is_empty() {
                        None
                    } else {
                        Some(self.page_icon.clone())
                    };
                    self.set_page_meta(&id, icon, None);
                }
            });
        if upload_icon && open {
            self.choose_icon_image(&id);
        }
        if !open {
            self.meta_open = false;
            self.icon_error = None;
        }
    }

    fn add_mindmap_child(&mut self, parent_id: &str) {
        let parent = self
            .whiteboard
            .iter()
            .find(|element| element.id == parent_id && element.kind == "mm-node")
            .cloned();
        let Some(parent) = parent else {
            return;
        };
        let siblings: Vec<&WhiteboardElement> = self
            .whiteboard
            .iter()
            .filter(|element| {
                element.kind == "mm-node"
                    && element
                        .extra
                        .get("parentId")
                        .and_then(serde_json::Value::as_str)
                        == Some(parent.id.as_str())
            })
            .collect();
        let (x, y) = mindmap_child_position(&parent, &siblings);
        let mut extra = serde_json::Map::new();
        extra.insert(
            "parentId".to_owned(),
            serde_json::Value::String(parent.id.clone()),
        );
        let element = WhiteboardElement {
            id: whiteboard_id(),
            kind: "mm-node".to_owned(),
            x,
            y,
            w: 140.0,
            h: 44.0,
            text: "Idea".to_owned(),
            extra,
        };
        let id = element.id.clone();
        self.whiteboard.push(element);
        self.whiteboard_selected = Some(id.clone());
        self.whiteboard_edit = Some(WhiteboardEdit {
            id,
            text: "Idea".to_owned(),
        });
        self.whiteboard_edit_focus = true;
        self.whiteboard_dirty = true;
        self.whiteboard_last_edit = Some(Instant::now());
    }

    fn finish_whiteboard_create(&mut self, id: &str, kind: &str, start: egui::Pos2) {
        let mut edit_text = None;
        let mut picker = false;
        let mut defaulted = false;
        if let Some(element) = self.whiteboard.iter_mut().find(|element| element.id == id) {
            let tiny = if kind == "arrow" {
                element.w.abs() < 4.0 && element.h.abs() < 4.0
            } else {
                element.w < 4.0 || element.h < 4.0
            };
            if tiny {
                let (width, height, text) = whiteboard_default_element(kind);
                element.x = start.x;
                element.y = start.y;
                element.w = width;
                element.h = height;
                element.text = text.to_owned();
                defaulted = true;
            }
            if defaulted && matches!(kind, "sticky" | "text" | "mm-node") {
                edit_text = Some(element.text.clone());
            }
            if kind == "embed" {
                picker = true;
            }
        }
        self.whiteboard_tool = "select".to_owned();
        self.whiteboard_dirty = true;
        self.whiteboard_last_edit = Some(Instant::now());
        if picker {
            self.whiteboard_embed_picker = Some((id.to_owned(), String::new()));
        } else if let Some(text) = edit_text {
            self.whiteboard_edit = Some(WhiteboardEdit {
                id: id.to_owned(),
                text,
            });
            self.whiteboard_edit_focus = true;
        }
    }

    fn whiteboard_presentation_input(&mut self, ctx: &egui::Context) {
        let Some(mut index) = self.whiteboard_presenting else {
            return;
        };
        let frames = whiteboard_frame_order(&self.whiteboard);
        if frames.is_empty() {
            self.whiteboard_presenting = None;
            return;
        }
        index = index.min(frames.len() - 1);
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.whiteboard_presenting = None;
            return;
        }
        let forward = ctx
            .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight))
            || ctx
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown))
            || ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Space));
        let back = ctx
            .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft))
            || ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
        if forward {
            index = (index + 1) % frames.len();
        } else if back {
            index = (index + frames.len() - 1) % frames.len();
        }
        self.whiteboard_presenting = Some(index);
    }

    fn whiteboard_presentation_ui(&mut self, ctx: &egui::Context) {
        let Some(mut index) = self.whiteboard_presenting else {
            return;
        };
        let frames = whiteboard_frame_order(&self.whiteboard);
        if frames.is_empty() {
            self.whiteboard_presenting = None;
            return;
        }
        index = index.min(frames.len() - 1);
        self.whiteboard_presenting = Some(index);
        let frame_id = self.whiteboard[frames[index]].id.clone();
        let frame_title = {
            let title = self.whiteboard[frames[index]].text.trim();
            if title.is_empty() {
                "Frame".to_owned()
            } else {
                clip_text(title, 64)
            }
        };
        let frame_count = frames.len();
        let screen = ctx.content_rect();
        let mut nav = 0_i32;
        let mut exit = false;
        egui::Area::new(egui::Id::unique("whiteboard-presentation"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, 0, ui.bg());
                let Some(frame) = self
                    .whiteboard
                    .iter()
                    .find(|element| element.id == frame_id)
                else {
                    return;
                };
                let (pan, zoom) = fit_frame_camera(frame, rect);
                paint_whiteboard_grid(&painter, rect, pan, zoom, ui.outline().gamma_multiply(0.45));
                let frame_view = whiteboard_rect(frame, rect.min, pan, zoom).expand(8.0);
                let clip = frame_view.intersect(rect);
                let clip_painter = painter.with_clip_rect(clip);
                paint_whiteboard_scene(
                    ui,
                    &clip_painter,
                    &self.whiteboard,
                    rect.min,
                    pan,
                    zoom,
                    None,
                );
                painter.text(
                    egui::pos2(rect.center().x, rect.top() + 20.0),
                    egui::Align2::CENTER_TOP,
                    frame_title.clone(),
                    egui::FontId::new(14.0, crate::brand::semibold()),
                    ui.paper().gamma_multiply(0.8),
                );
                painter.text(
                    egui::pos2(rect.center().x, rect.bottom() - 34.0),
                    egui::Align2::CENTER_CENTER,
                    format!("{} / {}", index + 1, frame_count),
                    egui::FontId::new(12.0, crate::brand::medium()),
                    ui.muted(),
                );
                let prev_rect = egui::Rect::from_center_size(
                    egui::pos2(rect.right() - 88.0, rect.bottom() - 34.0),
                    egui::vec2(36.0, 32.0),
                );
                if ui.put(prev_rect, egui::Button::new("←")).clicked() {
                    nav -= 1;
                }
                let next_rect = egui::Rect::from_center_size(
                    egui::pos2(rect.right() - 46.0, rect.bottom() - 34.0),
                    egui::vec2(36.0, 32.0),
                );
                if ui.put(next_rect, egui::Button::new("→")).clicked() {
                    nav += 1;
                }
                let exit_rect = egui::Rect::from_min_size(
                    egui::pos2(rect.right() - 118.0, rect.top() + 14.0),
                    egui::vec2(102.0, 30.0),
                );
                if ui.put(exit_rect, egui::Button::new("Exit (Esc)")).clicked() {
                    exit = true;
                }
            });
        if exit {
            self.whiteboard_presenting = None;
        } else if nav != 0 {
            let next = (index as i32 + nav).rem_euclid(frame_count as i32) as usize;
            self.whiteboard_presenting = Some(next);
        }
    }

    fn whiteboard_export_ui(&mut self, ctx: &egui::Context) {
        let Some(mut export) = self.whiteboard_export.take() else {
            return;
        };
        let Some(bounds) = whiteboard_bounds(&self.whiteboard) else {
            self.whiteboard_export = None;
            return;
        };
        let screen = ctx.content_rect();
        let view_world = bounds.expand(48.0);
        let (pan, zoom) = fit_whiteboard_view(view_world, screen);
        let view_screen = whiteboard_view_screen(view_world, screen, pan, zoom).intersect(screen);
        if export.crop.is_none() {
            export.crop = Some(view_screen);
        }
        if export.requested && export.ticks >= 180 {
            self.whiteboard_export = None;
            self.whiteboard_export_rx = None;
            self.notice = Some((
                "PNG export failed: screenshot timed out".to_owned(),
                Instant::now(),
            ));
            return;
        }
        let request_now = export.ticks >= 3 && !export.requested;
        if request_now {
            export.requested = true;
        }
        let crop = export.crop.unwrap_or(screen);
        egui::Area::new(egui::Id::unique("whiteboard-export-overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, _) =
                    ui.allocate_exact_size(screen.size(), egui::Sense::click_and_drag());
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, 0, ui.bg());
                paint_whiteboard_grid(&painter, rect, pan, zoom, ui.outline().gamma_multiply(0.45));
                paint_whiteboard_scene(ui, &painter, &self.whiteboard, rect.min, pan, zoom, None);
            });
        if export.ticks < 180 {
            export.ticks += 1;
            ctx.request_repaint();
        }
        if request_now {
            let pixels_per_point = ctx.pixels_per_point();
            let repaint_ctx = ctx.clone();
            let (sender, receiver) = std::sync::mpsc::channel();
            self.whiteboard_export_rx = Some(receiver);
            ctx.request_screenshot(move |image| {
                let result = encode_whiteboard_png(&image, crop, pixels_per_point);
                let _ = sender.send(result);
                repaint_ctx.request_repaint();
            });
        }
        self.whiteboard_export = Some(export);
    }

    fn poll_whiteboard_export(&mut self) {
        let Some(receiver) = self.whiteboard_export_rx.take() else {
            return;
        };
        match receiver.try_recv() {
            Ok(Ok(data)) => {
                let filename = self
                    .whiteboard_export
                    .take()
                    .map(|export| export.filename)
                    .unwrap_or_else(|| "whiteboard.png".to_owned());
                self.worker.send(Command::ExportFile { filename, data });
            }
            Ok(Err(error)) => {
                self.whiteboard_export = None;
                self.notice = Some((format!("PNG export failed: {error}"), Instant::now()));
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.whiteboard_export_rx = Some(receiver);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.whiteboard_export = None;
                self.notice = Some((
                    "PNG export failed: renderer disconnected".to_owned(),
                    Instant::now(),
                ));
            }
        }
    }

    fn whiteboard_ui(&mut self, ui: &mut egui::Ui) {
        let mut add: Option<&str> = None;
        let mut delete = false;
        let mut edit_selected = false;
        let mut fit = false;
        let mut zoom_in = false;
        let mut zoom_out = false;
        let mut present = false;
        let mut export_png = false;
        let mut tidy_mindmap = false;
        let frame_count = whiteboard_frame_order(&self.whiteboard).len();
        let has_elements = !self.whiteboard.is_empty();
        ui.horizontal_wrapped(|ui| {
            for (label, kind) in [
                ("+ Sticky", "sticky"),
                ("+ Rect", "rect"),
                ("+ Ellipse", "ellipse"),
                ("+ Arrow", "arrow"),
                ("+ Text", "text"),
                ("+ Frame", "frame"),
                ("+ Page", "embed"),
                ("+ Mindmap", "mm-node"),
            ] {
                if ui.button(label).clicked() {
                    add = Some(kind);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            let previous_tool = self.whiteboard_tool.clone();
            egui::ComboBox::from_id_salt("whiteboard-tool")
                .width(104.0)
                .height(340.0)
                .selected_text(whiteboard_tool_label(&self.whiteboard_tool))
                .show_ui(ui, |ui| {
                    for (id, label) in WHITEBOARD_TOOLS {
                        ui.selectable_value(&mut self.whiteboard_tool, id.to_owned(), label);
                    }
                });
            if self.whiteboard_tool != previous_tool {
                self.whiteboard_selected = None;
                self.whiteboard_drag = None;
            }
            ui.separator();
            if ui.button("Fit").clicked() {
                fit = true;
            }
            if ui.small_button("−").clicked() {
                zoom_out = true;
            }
            ui.label(format!("{:.0}%", self.whiteboard_zoom * 100.0));
            if ui.small_button("+").clicked() {
                zoom_in = true;
            }
            ui.separator();
            if ui
                .add_enabled(frame_count > 0, egui::Button::new("Present"))
                .on_hover_text("Present frames full screen")
                .clicked()
            {
                present = true;
            }
            if ui
                .add_enabled(has_elements, egui::Button::new("Export PNG"))
                .on_hover_text("Save the whiteboard as a PNG in the exports folder")
                .clicked()
            {
                export_png = true;
            }
            if ui
                .add_enabled(
                    self.whiteboard
                        .iter()
                        .any(|element| element.kind == "mm-node"),
                    egui::Button::new("Tidy"),
                )
                .on_hover_text("Align mind-map children")
                .clicked()
            {
                tidy_mindmap = true;
            }
            ui.separator();
            if ui
                .add_enabled(
                    self.whiteboard_selected.is_some(),
                    egui::Button::new("Edit"),
                )
                .clicked()
            {
                edit_selected = true;
            }
            if ui
                .add_enabled(
                    self.whiteboard_selected.is_some(),
                    egui::Button::new("Delete"),
                )
                .clicked()
            {
                delete = true;
            }
        });

        if zoom_in {
            self.whiteboard_zoom = (self.whiteboard_zoom * 1.15).clamp(0.35, 2.5);
        }
        if zoom_out {
            self.whiteboard_zoom = (self.whiteboard_zoom / 1.15).clamp(0.35, 2.5);
        }
        if present {
            self.notice = None;
            self.whiteboard_export = None;
            self.whiteboard_export_rx = None;
            self.whiteboard_presenting = Some(0);
        }
        if export_png {
            self.notice = None;
            self.whiteboard_presenting = None;
            self.whiteboard_export_rx = None;
            self.whiteboard_export = Some(WhiteboardExport {
                ticks: 0,
                requested: false,
                filename: whiteboard_export_filename(self.title_edit.trim()),
                crop: None,
            });
        }

        let size = ui.available_size();
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0, ui.bg());

        let zoom = self.whiteboard_zoom;
        let pan = self.whiteboard_pan;
        let spacing = (40.0 * zoom).max(12.0);
        let grid = egui::Stroke::new(1.0, ui.outline().gamma_multiply(0.45));
        let mut x = rect.left() + pan.x.rem_euclid(spacing);
        while x < rect.right() {
            painter.vline(x, rect.y_range(), grid);
            x += spacing;
        }
        let mut y = rect.top() + pan.y.rem_euclid(spacing);
        while y < rect.bottom() {
            painter.hline(rect.x_range(), y, grid);
            y += spacing;
        }

        if fit || self.whiteboard_fit_requested {
            self.whiteboard_fit_requested = false;
            if let Some(bounds) = whiteboard_bounds(&self.whiteboard) {
                let width = (bounds.width()).max(120.0);
                let height = (bounds.height()).max(120.0);
                let next = ((rect.width() - 80.0) / width)
                    .min((rect.height() - 80.0) / height)
                    .clamp(0.35, 2.0);
                self.whiteboard_zoom = next;
                let center = bounds.center();
                self.whiteboard_pan =
                    rect.center() - rect.min - egui::vec2(center.x * next, center.y * next);
            } else {
                self.whiteboard_zoom = 1.0;
                self.whiteboard_pan = egui::Vec2::ZERO;
            }
        }

        let pointer = ui.input(|input| input.pointer.interact_pos());
        let creating_tool = self.whiteboard_tool != "select";
        let hit = pointer.and_then(|point| {
            if !rect.contains(point) {
                return None;
            }
            self.whiteboard
                .iter()
                .rev()
                .find(|element| {
                    whiteboard_hit(
                        element,
                        point,
                        rect.min,
                        self.whiteboard_pan,
                        self.whiteboard_zoom,
                    )
                })
                .map(|element| element.id.clone())
        });

        let handle_at = |point: egui::Pos2| -> Option<ResizeHandle> {
            if !rect.contains(point) {
                return None;
            }
            let selected_id = self.whiteboard_selected.as_deref()?;
            let element = self
                .whiteboard
                .iter()
                .find(|element| element.id == selected_id)?;
            whiteboard_handle_at(
                element,
                point,
                rect.min,
                self.whiteboard_pan,
                self.whiteboard_zoom,
            )
        };
        let handle_hit = if creating_tool {
            None
        } else {
            pointer.and_then(handle_at)
        };
        let press_origin = ui.input(|input| input.pointer.press_origin());
        let drag_handle_hit = if creating_tool {
            None
        } else {
            press_origin.or(pointer).and_then(handle_at)
        };
        if creating_tool && pointer.is_some_and(|point| rect.contains(point)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        } else if let Some(handle) = handle_hit {
            ui.ctx().set_cursor_icon(handle.cursor());
        }

        if response.clicked() || response.drag_started() {
            response.request_focus();
        }
        if response.drag_started() {
            if creating_tool {
                if let Some(point) = press_origin
                    .or(pointer)
                    .filter(|point| rect.contains(*point))
                {
                    let world = (point - rect.min - self.whiteboard_pan) / self.whiteboard_zoom;
                    let world = egui::pos2(world.x, world.y);
                    let kind = self.whiteboard_tool.clone();
                    let id = whiteboard_id();
                    self.whiteboard.push(WhiteboardElement {
                        id: id.clone(),
                        kind: kind.clone(),
                        x: world.x,
                        y: world.y,
                        w: 0.0,
                        h: 0.0,
                        text: String::new(),
                        extra: serde_json::Map::new(),
                    });
                    self.whiteboard_selected = Some(id.clone());
                    if kind == "embed" {
                        self.finish_whiteboard_create(&id, &kind, world);
                    } else {
                        self.whiteboard_drag = Some(WhiteboardDrag::Create {
                            id,
                            kind,
                            start: world,
                        });
                    }
                }
            } else if let Some(point) = pointer {
                let resize_target = drag_handle_hit.and_then(|handle| {
                    let id = self.whiteboard_selected.clone()?;
                    let origin = self
                        .whiteboard
                        .iter()
                        .find(|element| element.id == id)?
                        .clone();
                    Some((id, handle, origin))
                });
                if let Some((id, handle, origin)) = resize_target {
                    self.whiteboard_drag = Some(WhiteboardDrag::Resize { id, handle, origin });
                } else if let Some(id) = hit.clone() {
                    self.whiteboard_selected = Some(id.clone());
                    let captured = if let Some(frame) = self
                        .whiteboard
                        .iter()
                        .find(|element| element.id == id && element.kind == "frame")
                    {
                        self.whiteboard
                            .iter()
                            .filter(|other| {
                                other.id != frame.id
                                    && other.kind != "frame"
                                    && whiteboard_center_inside(other, frame)
                            })
                            .map(|other| (other.id.clone(), other.x - frame.x, other.y - frame.y))
                            .collect()
                    } else if let Some(node) = self
                        .whiteboard
                        .iter()
                        .find(|element| element.id == id && element.kind == "mm-node")
                    {
                        mindmap_descendant_ids(&self.whiteboard, &node.id)
                            .into_iter()
                            .filter_map(|child_id| {
                                let child = self
                                    .whiteboard
                                    .iter()
                                    .find(|element| element.id == child_id)?;
                                Some((child_id, child.x - node.x, child.y - node.y))
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    self.whiteboard_drag = Some(WhiteboardDrag::Element {
                        id,
                        last: point,
                        captured,
                    });
                } else {
                    self.whiteboard_selected = None;
                    self.whiteboard_drag = Some(WhiteboardDrag::Pan { last: point });
                }
            }
        }
        if response.dragged() {
            if let Some(point) = ui.input(|input| input.pointer.interact_pos()) {
                if let Some(drag) = &mut self.whiteboard_drag {
                    match drag {
                        WhiteboardDrag::Pan { last } => {
                            self.whiteboard_pan += point - *last;
                            *last = point;
                        }
                        WhiteboardDrag::Element { id, last, captured } => {
                            let delta = (point - *last) / self.whiteboard_zoom;
                            let mut anchor_position = None;
                            if let Some(element) =
                                self.whiteboard.iter_mut().find(|element| &element.id == id)
                            {
                                element.x += delta.x;
                                element.y += delta.y;
                                if !captured.is_empty() {
                                    anchor_position = Some((element.x, element.y));
                                }
                            }
                            if let Some((anchor_x, anchor_y)) = anchor_position {
                                for (child_id, offset_x, offset_y) in captured.clone() {
                                    if let Some(child) = self
                                        .whiteboard
                                        .iter_mut()
                                        .find(|element| element.id == child_id)
                                    {
                                        child.x = anchor_x + offset_x;
                                        child.y = anchor_y + offset_y;
                                    }
                                }
                            }
                            *last = point;
                            self.whiteboard_dirty = true;
                            self.whiteboard_last_edit = Some(Instant::now());
                        }
                        WhiteboardDrag::Resize { id, handle, origin } => {
                            let world =
                                (point - rect.min - self.whiteboard_pan) / self.whiteboard_zoom;
                            let world = egui::pos2(world.x, world.y);
                            let (x, y, w, h) = apply_whiteboard_resize(origin, *handle, world);
                            if let Some(element) =
                                self.whiteboard.iter_mut().find(|element| &element.id == id)
                            {
                                if (element.x - x).abs() > f32::EPSILON
                                    || (element.y - y).abs() > f32::EPSILON
                                    || (element.w - w).abs() > f32::EPSILON
                                    || (element.h - h).abs() > f32::EPSILON
                                {
                                    element.x = x;
                                    element.y = y;
                                    element.w = w;
                                    element.h = h;
                                    self.whiteboard_dirty = true;
                                    self.whiteboard_last_edit = Some(Instant::now());
                                }
                            }
                        }
                        WhiteboardDrag::Create { id, kind, start } => {
                            let current;
                            {
                                let pan = self.whiteboard_pan;
                                let zoom = self.whiteboard_zoom;
                                let relative = (point - rect.min - pan) / zoom;
                                current = egui::pos2(relative.x, relative.y);
                            }
                            let (x, y, w, h) = apply_whiteboard_create(kind, *start, current);
                            if let Some(element) =
                                self.whiteboard.iter_mut().find(|element| &element.id == id)
                            {
                                if (element.x - x).abs() > f32::EPSILON
                                    || (element.y - y).abs() > f32::EPSILON
                                    || (element.w - w).abs() > f32::EPSILON
                                    || (element.h - h).abs() > f32::EPSILON
                                {
                                    element.x = x;
                                    element.y = y;
                                    element.w = w;
                                    element.h = h;
                                    self.whiteboard_dirty = true;
                                    self.whiteboard_last_edit = Some(Instant::now());
                                }
                            }
                        }
                    }
                }
            }
        }
        if response.drag_stopped() {
            if let Some(WhiteboardDrag::Create { id, kind, start }) = self.whiteboard_drag.take() {
                self.finish_whiteboard_create(&id, &kind, start);
            } else {
                self.whiteboard_drag = None;
            }
        }
        let double_clicked = response.double_clicked()
            || ui.input(|input| {
                input
                    .pointer
                    .button_double_clicked(egui::PointerButton::Primary)
            });
        if creating_tool && response.clicked() {
            if let Some(point) = pointer.filter(|point| rect.contains(*point)) {
                let world = (point - rect.min - self.whiteboard_pan) / self.whiteboard_zoom;
                let world = egui::pos2(world.x, world.y);
                let kind = self.whiteboard_tool.clone();
                let id = whiteboard_id();
                self.whiteboard.push(WhiteboardElement {
                    id: id.clone(),
                    kind: kind.clone(),
                    x: world.x,
                    y: world.y,
                    w: 0.0,
                    h: 0.0,
                    text: String::new(),
                    extra: serde_json::Map::new(),
                });
                self.whiteboard_selected = Some(id.clone());
                self.finish_whiteboard_create(&id, &kind, world);
            }
        } else if double_clicked && handle_hit.is_none() && !creating_tool {
            if let Some(point) = pointer.filter(|point| rect.contains(*point)) {
                if let Some(id) = hit.clone() {
                    if let Some(element) = self.whiteboard.iter().find(|element| element.id == id) {
                        let kind = element.kind.clone();
                        let text = element.text.clone();
                        let doc_id = element
                            .extra
                            .get("docId")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        self.whiteboard_selected = Some(id.clone());
                        match kind.as_str() {
                            "embed" => {
                                if doc_id.is_empty() {
                                    self.whiteboard_embed_picker = Some((id, String::new()));
                                } else {
                                    self.open_page_request = Some(doc_id);
                                }
                            }
                            "arrow" => {}
                            _ => {
                                self.whiteboard_edit = Some(WhiteboardEdit { id, text });
                                self.whiteboard_edit_focus = true;
                            }
                        }
                    }
                } else {
                    let world = (point - rect.min - self.whiteboard_pan) / self.whiteboard_zoom;
                    let element = WhiteboardElement {
                        id: whiteboard_id(),
                        kind: "sticky".to_owned(),
                        x: world.x - 90.0,
                        y: world.y - 60.0,
                        w: 180.0,
                        h: 120.0,
                        text: "New note".to_owned(),
                        extra: serde_json::Map::new(),
                    };
                    let id = element.id.clone();
                    self.whiteboard.push(element);
                    self.whiteboard_selected = Some(id.clone());
                    self.whiteboard_edit = Some(WhiteboardEdit {
                        id,
                        text: "New note".to_owned(),
                    });
                    self.whiteboard_edit_focus = true;
                    self.whiteboard_dirty = true;
                    self.whiteboard_last_edit = Some(Instant::now());
                }
            }
        } else if response.clicked() && handle_hit.is_none() && !creating_tool {
            self.whiteboard_selected = hit.clone();
        }
        if response.hovered() {
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let old = self.whiteboard_zoom;
                let next = (old * (1.0 + scroll * 0.0015)).clamp(0.35, 2.5);
                if let Some(point) = pointer {
                    let before = (point - rect.min - self.whiteboard_pan) / old;
                    self.whiteboard_pan = point - rect.min - before * next;
                }
                self.whiteboard_zoom = next;
            }
        }
        let mut add_child: Option<String> = None;
        response.context_menu(|ui| {
            if let Some(id) = hit.clone().or_else(|| self.whiteboard_selected.clone()) {
                self.whiteboard_selected = Some(id.clone());
                let kind = self
                    .whiteboard
                    .iter()
                    .find(|element| element.id == id)
                    .map(|element| element.kind.clone())
                    .unwrap_or_default();
                if kind == "embed" {
                    if ui.button("Choose page…").clicked() {
                        self.whiteboard_embed_picker = Some((id.clone(), String::new()));
                        ui.close();
                    }
                } else if kind != "arrow" && ui.button("Edit text").clicked() {
                    if let Some(element) = self.whiteboard.iter().find(|element| element.id == id) {
                        self.whiteboard_edit = Some(WhiteboardEdit {
                            id: id.clone(),
                            text: element.text.clone(),
                        });
                        self.whiteboard_edit_focus = true;
                    }
                    ui.close();
                }
                if kind == "mm-node" {
                    if ui.button("Add child").clicked() {
                        add_child = Some(id.clone());
                        ui.close();
                    }
                    if ui.button("Tidy mind map").clicked() {
                        tidy_mindmap = true;
                        ui.close();
                    }
                }
                if ui.button("Delete element").clicked() {
                    remove_whiteboard_element(&mut self.whiteboard, &id);
                    self.whiteboard_selected = None;
                    self.whiteboard_dirty = true;
                    self.whiteboard_last_edit = Some(Instant::now());
                    ui.close();
                }
            }
        });
        if let Some(parent_id) = add_child {
            self.add_mindmap_child(&parent_id);
        }

        let canvas_focused = ui
            .ctx()
            .memory(|memory| memory.focused() == Some(response.id));
        if self.whiteboard_edit.is_none()
            && self.whiteboard_embed_picker.is_none()
            && self.whiteboard_tool == "select"
            && !ui.ctx().egui_wants_keyboard_input()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Tab))
        {
            if let Some(parent_id) = self.whiteboard_selected.clone() {
                let is_mindmap = self
                    .whiteboard
                    .iter()
                    .any(|element| element.id == parent_id && element.kind == "mm-node");
                if is_mindmap {
                    self.add_mindmap_child(&parent_id);
                }
            }
        }
        if canvas_focused
            && self.whiteboard_edit.is_none()
            && ui.input(|input| {
                input.key_pressed(egui::Key::Delete) || input.key_pressed(egui::Key::Backspace)
            })
        {
            delete = true;
        }
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            if self.whiteboard_tool != "select" {
                self.whiteboard_tool = "select".to_owned();
            } else {
                self.whiteboard_selected = None;
            }
        }
        if edit_selected {
            if let Some(id) = self.whiteboard_selected.clone() {
                if let Some(element) = self.whiteboard.iter().find(|element| element.id == id) {
                    self.whiteboard_edit = Some(WhiteboardEdit {
                        id,
                        text: element.text.clone(),
                    });
                    self.whiteboard_edit_focus = true;
                }
            }
        }
        if delete {
            if let Some(id) = self.whiteboard_selected.take() {
                remove_whiteboard_element(&mut self.whiteboard, &id);
                self.whiteboard_dirty = true;
                self.whiteboard_last_edit = Some(Instant::now());
            }
        }
        if let Some(kind) = add {
            self.whiteboard_tool = "select".to_owned();
            let cascade = (self.whiteboard.len() % 8) as f32 * 24.0;
            let center = (rect.center() - rect.min - self.whiteboard_pan) / self.whiteboard_zoom
                + egui::vec2(cascade, cascade);
            let (w, h, default_text) = whiteboard_default_element(kind);
            let text = default_text.to_owned();
            let element = WhiteboardElement {
                id: whiteboard_id(),
                kind: kind.to_owned(),
                x: center.x - w / 2.0,
                y: center.y - h / 2.0,
                w,
                h,
                text: text.clone(),
                extra: serde_json::Map::new(),
            };
            let id = element.id.clone();
            self.whiteboard.push(element);
            self.whiteboard_selected = Some(id.clone());
            if kind == "embed" {
                self.whiteboard_embed_picker = Some((id, String::new()));
            } else if matches!(kind, "sticky" | "text" | "mm-node") {
                self.whiteboard_edit = Some(WhiteboardEdit { id, text });
                self.whiteboard_edit_focus = true;
            }
            self.whiteboard_dirty = true;
            self.whiteboard_last_edit = Some(Instant::now());
        }
        if tidy_mindmap && align_mindmap(&mut self.whiteboard, self.whiteboard_selected.as_deref())
        {
            self.whiteboard_dirty = true;
            self.whiteboard_last_edit = Some(Instant::now());
        }

        let paint_pan = self.whiteboard_pan;
        let paint_zoom = self.whiteboard_zoom;
        paint_whiteboard_scene(
            ui,
            &painter,
            &self.whiteboard,
            rect.min,
            paint_pan,
            paint_zoom,
            self.whiteboard_selected.as_deref(),
        );
        if self.whiteboard_tool == "select"
            && !matches!(self.whiteboard_drag, Some(WhiteboardDrag::Create { .. }))
        {
            if let Some(selected_id) = self.whiteboard_selected.as_deref() {
                if let Some(element) = self
                    .whiteboard
                    .iter()
                    .find(|element| element.id == selected_id)
                {
                    paint_whiteboard_handles(
                        ui, &painter, element, rect.min, paint_pan, paint_zoom,
                    );
                }
            }
        }

        if self.whiteboard.is_empty() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Double-click to add a sticky note",
                egui::FontId::new(13.0, crate::brand::medium()),
                ui.faint(),
            );
        }

        if let Some(mut edit) = self.whiteboard_edit.take() {
            let mut save = false;
            let mut cancel = false;
            let focus_edit = std::mem::take(&mut self.whiteboard_edit_focus);
            egui::Window::new("Edit whiteboard note")
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .collapsible(false)
                .resizable(false)
                .default_width(360.0)
                .show(ui.ctx(), |ui| {
                    let response = ui.add(
                        egui::TextEdit::multiline(&mut edit.text)
                            .id(egui::Id::unique("whiteboard-edit-text"))
                            .desired_rows(4)
                            .desired_width(f32::INFINITY),
                    );
                    if focus_edit {
                        response.request_focus();
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            save = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if save {
                if let Some(element) = self
                    .whiteboard
                    .iter_mut()
                    .find(|element| element.id == edit.id)
                {
                    element.text = edit.text;
                    if element.kind == "mm-node" && !element.text.trim().is_empty() {
                        element.w =
                            ((element.text.chars().count() as f32 / 1.2) * 8.0 + 28.0).max(140.0);
                    }
                }
                self.whiteboard_dirty = true;
                self.whiteboard_last_edit = Some(Instant::now());
            } else if !cancel {
                self.whiteboard_edit = Some(edit);
            }
        }

        if let Some((element_id, mut query)) = self.whiteboard_embed_picker.take() {
            let needle = query.trim().to_lowercase();
            let pages: Vec<(String, String)> = self
                .notes
                .iter()
                .filter(|note| needle.is_empty() || note.title.to_lowercase().contains(&needle))
                .map(|note| {
                    (
                        note.id.clone(),
                        if note.title.trim().is_empty() {
                            "Untitled".to_owned()
                        } else {
                            note.title.clone()
                        },
                    )
                })
                .collect();
            let mut chosen = None;
            let mut cancel = false;
            egui::Window::new("Embed a page")
                .id(egui::Id::unique("whiteboard-embed-picker"))
                .collapsible(false)
                .resizable(false)
                .default_width(320.0)
                .show(ui.ctx(), |ui| {
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut query)
                            .id(egui::Id::unique("whiteboard-embed-search"))
                            .desired_width(f32::INFINITY)
                            .hint_text("Search pages…"),
                    );
                    if ui.memory(|memory| memory.focused().is_none()) {
                        search.request_focus();
                    }
                    if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                        if let Some((id, title)) = pages.first() {
                            chosen = Some((id.clone(), title.clone()));
                        }
                    }
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .max_height(220.0)
                        .show(ui, |ui| {
                            if pages.is_empty() {
                                ui.label(
                                    egui::RichText::new("No matching pages.")
                                        .size(11.5)
                                        .color(ui.muted()),
                                );
                            }
                            for (id, title) in &pages {
                                if ui
                                    .selectable_label(false, clip_text(title, 40))
                                    .on_hover_text(title)
                                    .clicked()
                                {
                                    chosen = Some((id.clone(), title.clone()));
                                }
                            }
                        });
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if let Some((doc_id, title)) = chosen {
                if let Some(element) = self
                    .whiteboard
                    .iter_mut()
                    .find(|element| element.id == element_id)
                {
                    element.text = title;
                    element
                        .extra
                        .insert("docId".to_owned(), serde_json::Value::String(doc_id));
                    self.whiteboard_dirty = true;
                    self.whiteboard_last_edit = Some(Instant::now());
                }
            } else if !cancel {
                self.whiteboard_embed_picker = Some((element_id, query));
            }
        }
    }

    fn outline_entries(&self) -> Vec<OutlineEntry> {
        let Some(editor) = &self.editor else {
            return Vec::new();
        };
        editor
            .doc()
            .content
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                if node.node_type != "heading" {
                    return None;
                }
                let text = node.inline_text().trim().to_owned();
                if text.is_empty() {
                    return None;
                }
                Some(OutlineEntry {
                    level: attr_i64(node, "level").unwrap_or(1).clamp(1, 6) as u8,
                    text,
                    path: vec![index],
                })
            })
            .collect()
    }

    fn outline_ui(&mut self, ui: &mut egui::Ui) {
        let entries = self.outline_entries();
        let backlinks = self.backlinks.clone();
        let mut focus = None;
        let mut open_link = None;
        egui::Panel::right("outline")
            .resizable(false)
            .default_size(230.0)
            .frame(
                egui::Frame::new()
                    .fill(ui.surface())
                    .inner_margin(egui::Margin::symmetric(14, 12)),
            )
            .show(ui, |ui| {
                section_label(ui, "On this page", Some(entries.len()));
                if entries.is_empty() {
                    ui.label(
                        egui::RichText::new("Add a heading to build an outline.")
                            .size(11.0)
                            .color(ui.faint()),
                    );
                }
                for entry in &entries {
                    ui.horizontal(|ui| {
                        ui.add_space((entry.level.saturating_sub(1) as f32) * 10.0);
                        if ui
                            .selectable_label(false, clip_text(&entry.text, 26))
                            .clicked()
                        {
                            focus = Some(entry.path.clone());
                        }
                    });
                }
                ui.add_space(14.0);
                section_label(ui, "Backlinks", Some(backlinks.len()));
                if backlinks.is_empty() {
                    ui.label(
                        egui::RichText::new("Pages that link here with [[title]] appear here.")
                            .size(10.5)
                            .color(ui.faint()),
                    );
                }
                for link in &backlinks {
                    if ui.selectable_label(false, &link.title).clicked() {
                        open_link = Some(link.id.clone());
                    }
                    if !link.snippet.is_empty() {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&link.snippet)
                                    .size(10.5)
                                    .color(ui.muted()),
                            )
                            .truncate(),
                        );
                    }
                    ui.add_space(3.0);
                }
            });
        if let Some(path) = focus {
            self.pending_focus = Some(path);
        }
        if let Some(id) = open_link {
            self.select_note(id);
        }
    }

    fn editor_ui(&mut self, ui: &mut egui::Ui, note: &NoteSummary) {
        if self.split_open {
            self.split_view_ui(ui, note);
        } else {
            self.single_editor_ui(ui, note);
        }
    }

    fn split_view_ui(&mut self, ui: &mut egui::Ui, note: &NoteSummary) {
        let total_width = ui.available_width().max(360.0);
        let height = ui.available_height();
        let divider = 8.0;
        let usable = (total_width - divider).max(200.0);
        let left_width = (usable * self.split_ratio.clamp(0.32, 0.68)).clamp(150.0, usable - 150.0);
        let mut next_ratio = None;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(left_width, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_width(left_width);
                    ui.set_max_width(left_width);
                    ui.set_min_height(height);
                    self.single_editor_ui(ui, note);
                },
            );
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(divider, height), egui::Sense::click_and_drag());
            let active = response.hovered() || response.dragged();
            if active {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            let line = egui::Rect::from_center_size(rect.center(), egui::vec2(2.0, height));
            ui.painter().rect_filled(
                line,
                0,
                if active {
                    ui.accent().gamma_multiply(0.5)
                } else {
                    ui.outline().gamma_multiply(0.35)
                },
            );
            let pill = egui::Rect::from_center_size(rect.center(), egui::vec2(4.0, 36.0));
            ui.painter().rect_filled(
                pill,
                2,
                if active {
                    ui.accent()
                } else {
                    ui.outline_strong()
                },
            );
            if response.dragged() {
                let delta = response.drag_delta().x;
                next_ratio = Some(((left_width + delta) / usable).clamp(0.32, 0.68));
            }
            let right_width = (usable - left_width).max(180.0);
            ui.allocate_ui_with_layout(
                egui::vec2(right_width, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_width(right_width);
                    ui.set_max_width(right_width);
                    ui.set_min_height(height);
                    self.split_pane_ui(ui);
                },
            );
        });
        if let Some(ratio) = next_ratio {
            self.split_ratio = ratio;
        }
    }

    fn split_pane_ui(&mut self, ui: &mut egui::Ui) {
        let mut chosen = None;
        let mut close = false;
        ui.horizontal(|ui| {
            let title = self
                .split_note_id
                .as_ref()
                .and_then(|id| self.notes.iter().find(|note| &note.id == id))
                .map(|note| {
                    if note.title.trim().is_empty() {
                        "Untitled".to_owned()
                    } else {
                        note.title.clone()
                    }
                })
                .unwrap_or_else(|| "Choose a page".to_owned());
            ui.menu_button(format!("{}  ▾", clip_text(&title, 22)), |ui| {
                for note in &self.notes {
                    if self.selected.as_deref() == Some(note.id.as_str()) {
                        continue;
                    }
                    let active = self.split_note_id.as_deref() == Some(note.id.as_str());
                    let mono = crate::brand::is_monochrome(ui.ctx());
                    let custom_icon = !mono && note.emoji.as_deref().is_some_and(is_custom_icon);
                    let clicked = if custom_icon {
                        if let Some(image) = note
                            .emoji
                            .as_deref()
                            .and_then(|icon| page_icon_image(icon, 15.0))
                        {
                            ui.horizontal(|ui| {
                                ui.add(image);
                                ui.selectable_label(active, clip_text(&note.title, 38))
                            })
                            .inner
                            .clicked()
                        } else {
                            ui.selectable_label(
                                active,
                                format!("▤  {}", clip_text(&note.title, 38)),
                            )
                            .clicked()
                        }
                    } else {
                        let icon = if mono {
                            "▤".to_owned()
                        } else {
                            note.emoji.clone().unwrap_or_else(|| "▤".to_owned())
                        };
                        ui.selectable_label(
                            active,
                            format!("{icon}  {}", clip_text(&note.title, 38)),
                        )
                        .clicked()
                    };
                    if clicked {
                        chosen = Some(note.id.clone());
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("Choose the page in this pane");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("×")
                    .on_hover_text("Close split view")
                    .clicked()
                {
                    close = true;
                }
                if self.split_saving {
                    ui.label(egui::RichText::new("Saving…").size(10.5).color(ui.muted()));
                } else if self.split_dirty {
                    ui.label(
                        egui::RichText::new("● Unsaved")
                            .size(10.5)
                            .color(ui.warning()),
                    );
                } else if self.split_editor.is_some() {
                    ui.label(
                        egui::RichText::new("● Saved")
                            .size(10.5)
                            .color(ui.success()),
                    );
                }
            });
        });
        ui.add_space(4.0);
        ui.separator();
        if let Some(error) = &self.split_error {
            ui.label(
                egui::RichText::new(error)
                    .size(11.0)
                    .color(ui.visuals().error_fg_color),
            );
        }
        if self.split_loading.is_some() {
            ui.add_space(12.0);
            ui.label(
                egui::RichText::new("Loading the page through the core…")
                    .size(11.5)
                    .color(ui.muted()),
            );
        } else if self.split_editor.is_none() {
            ui.add_space(12.0);
            ui.label(
                egui::RichText::new(
                    "Choose a page from the menu above to edit it alongside this one.",
                )
                .size(11.5)
                .color(ui.muted()),
            );
        } else {
            let ime_active = ui.input(|input| {
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Ime(_)))
            });
            let view_input = ViewInput {
                enter: !ime_active
                    && ui.input(|input| {
                        input.key_pressed(egui::Key::Enter) && input.modifiers.is_none()
                    }),
                backspace: !ime_active
                    && ui.input(|input| {
                        input.key_pressed(egui::Key::Backspace) && input.modifiers.is_none()
                    }),
                indent: !ime_active
                    && ui
                        .input(|input| input.key_pressed(egui::Key::Tab) && !input.modifiers.shift),
                outdent: !ime_active
                    && ui.input(|input| input.key_pressed(egui::Key::Tab) && input.modifiers.shift),
                font_scale: self.editor_scale(),
            };
            let mut actions = Vec::new();
            let mut focus = ViewFocus::default();
            let mut focus_request = self.split_pending_focus.take();
            ui.push_id("split-pane-body", |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("split-scroll")
                    .show(ui, |ui| {
                        if let Some(editor) = self.split_editor.as_ref() {
                            let mut path = Vec::new();
                            for (index, node) in editor.doc().content.iter().enumerate() {
                                path.push(index);
                                render_block(
                                    ui,
                                    node,
                                    0,
                                    &mut path,
                                    &mut actions,
                                    &view_input,
                                    &mut focus,
                                    &mut focus_request,
                                );
                                path.pop();
                            }
                        }
                    });
            });
            self.apply_split_actions(actions);
            let ViewFocus {
                path, range, rect, ..
            } = focus;
            self.split_focused_block = path;
            self.split_focused_range = range;
            self.split_focused_rect = rect;
        }
        if let Some(id) = chosen {
            self.load_split_note(id);
        } else if close {
            self.close_split();
        }
    }

    fn apply_split_actions(&mut self, actions: Vec<EditorAction>) {
        let Some(editor) = self.split_editor.as_mut() else {
            return;
        };
        let mut changed = false;
        let mut edit_bookmark = None;
        let mut edit_embed = None;
        let mut edit_options = None;
        let mut edit_relation = None;
        for action in actions {
            changed |= match action {
                EditorAction::Replace { path, text } => {
                    let changed = replace_text_or_markdown_paste(editor, &path, &text);
                    if changed
                        && editor.doc().node(&path).is_some_and(|node| {
                            matches!(
                                node.node_type.as_str(),
                                "bulletList" | "orderedList" | "taskList"
                            )
                        })
                    {
                        self.split_pending_focus = Some(editor.selection().path.clone());
                    }
                    changed
                }
                EditorAction::Split { path, offset } => {
                    editor.set_selection(Selection::caret(path, offset));
                    let changed = editor.split_block();
                    if changed {
                        self.split_pending_focus = Some(editor.selection().path.clone());
                    }
                    changed
                }
                EditorAction::MergeBackward { path } => {
                    editor.set_selection(Selection::caret(path, 0));
                    let changed = editor.delete_backward();
                    if changed {
                        self.split_pending_focus = Some(editor.selection().path.clone());
                    }
                    changed
                }
                EditorAction::ToggleTask { path } => {
                    editor.set_selection(Selection::caret(path, 0));
                    editor.toggle_task()
                }
                EditorAction::CycleCallout(path) => editor.cycle_callout(&path),
                EditorAction::ToggleToggle(path) => editor.toggle_toggle_block(&path),
                EditorAction::OpenPageEmbed(doc_id) => {
                    self.open_page_request = Some(doc_id);
                    false
                }
                EditorAction::SetCodeLanguage { path, language } => {
                    editor.set_selection(Selection::caret(path, 0));
                    let next = if language == "plaintext" {
                        None
                    } else {
                        Some(language.as_str())
                    };
                    editor.set_code_language(next)
                }
                EditorAction::EditBookmark(path) => {
                    if let Some(node) = editor.doc().node(&path) {
                        edit_bookmark = Some((
                            path,
                            attr_str(node, "url").unwrap_or("").to_owned(),
                            attr_str(node, "title").unwrap_or("").to_owned(),
                        ));
                    }
                    false
                }
                EditorAction::EditPageEmbed(path) => {
                    edit_embed = Some(path);
                    false
                }
                EditorAction::UpdateDatabase { path, data } => editor.update_database(&path, &data),
                EditorAction::EditDatabaseOptions { path, column_id } => {
                    let database = editor
                        .doc()
                        .node(&path)
                        .and_then(|node| attr_str(node, "data"))
                        .and_then(crate::database::parse);
                    if let Some(column) = database.as_ref().and_then(|database| {
                        database
                            .columns
                            .iter()
                            .find(|column| column.id == column_id)
                    }) {
                        edit_options = Some((
                            path,
                            column_id,
                            column.name.clone(),
                            column.options.clone().unwrap_or_default(),
                            true,
                        ));
                    }
                    false
                }
                EditorAction::EditDatabaseRelation {
                    path,
                    row_index,
                    column_id,
                } => {
                    edit_relation = Some((path, row_index, column_id, true));
                    false
                }
                EditorAction::CreateLinkedDatabase { path } => {
                    let source = path.first().copied().and_then(|index| {
                        let node = editor.doc().content.get(index)?;
                        if attr_str(node, "sourceId").is_some_and(|id| !id.trim().is_empty()) {
                            return None;
                        }
                        let data = attr_str(node, "data")?.to_owned();
                        let database = crate::database::parse(&data)?;
                        Some((index, database.id?, data))
                    });
                    if let Some((index, source_id, data)) = source {
                        let changed = editor.insert_linked_database_after(index, &source_id, &data);
                        if changed {
                            self.split_pending_focus = Some(editor.selection().path.clone());
                        }
                        changed
                    } else {
                        false
                    }
                }
                EditorAction::Tab { path, backwards } => {
                    editor.set_selection(Selection::caret(path, 0));
                    if editor.move_table_cell(backwards) {
                        self.split_pending_focus = Some(editor.selection().path.clone());
                        false
                    } else {
                        let changed = if backwards {
                            editor.outdent_list_item()
                        } else {
                            editor.indent_list_item()
                        };
                        if changed {
                            self.split_pending_focus = Some(editor.selection().path.clone());
                        }
                        changed
                    }
                }
            };
        }
        if changed {
            self.split_dirty = true;
            self.split_last_edit = Some(Instant::now());
        }
        if let Some((path, url, title)) = edit_bookmark {
            self.open_bookmark_edit_split(path, url, title);
        }
        if let Some(path) = edit_embed {
            self.open_page_embed_edit_split(path);
        }
        if let Some((path, column_id, name, options, split)) = edit_options {
            self.open_database_options(path, column_id, name, options, split);
        }
        if let Some((path, row_index, column_id, split)) = edit_relation {
            self.open_database_relation(path, row_index, column_id, split);
        }
    }

    fn single_editor_ui(&mut self, ui: &mut egui::Ui, note: &NoteSummary) {
        let max_width = match self.page_width.as_str() {
            "compact" => 720.0,
            "full" => f32::INFINITY,
            _ => 1000.0,
        };
        let width = ui.available_width();
        let height = ui.available_height();
        let target = width.min(max_width);
        let offset = ((width - target) / 2.0).max(0.0);
        ui.horizontal_top(|ui| {
            ui.add_space(offset);
            ui.allocate_ui_with_layout(
                egui::vec2(target, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| self.editor_content(ui, note),
            );
        });
    }

    fn editor_content(&mut self, ui: &mut egui::Ui, note: &NoteSummary) {
        if let Some((start, end)) = cover_colors(&self.page_cover) {
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), 120.0),
                egui::Sense::hover(),
            );
            paint_gradient(
                ui.painter(),
                rect,
                mono_color(ui, start),
                mono_color(ui, end),
            );
            ui.add_space(10.0);
        } else {
            ui.add_space(6.0);
        }
        let mut title = self.title_edit.clone();
        ui.horizontal(|ui| {
            let mono = crate::brand::is_monochrome(ui.ctx());
            let icon_clicked = if !mono && is_custom_icon(&self.page_icon) {
                if let Some(image) = page_icon_image(&self.page_icon, 20.0) {
                    ui.add(egui::Button::image(image).frame(false))
                        .on_hover_text("Page icon & cover")
                        .clicked()
                } else {
                    ui.add(egui::Button::new(egui::RichText::new("▤").size(20.0)).frame(false))
                        .on_hover_text("Page icon & cover")
                        .clicked()
                }
            } else {
                let icon = if self.page_icon.is_empty() || mono {
                    "▤".to_owned()
                } else {
                    self.page_icon.clone()
                };
                ui.add(egui::Button::new(egui::RichText::new(icon).size(20.0)).frame(false))
                    .on_hover_text("Page icon & cover")
                    .clicked()
            };
            if icon_clicked {
                if !self.meta_open {
                    self.icon_search.clear();
                    self.icon_error = None;
                }
                self.meta_open = !self.meta_open;
            }
            let title_width = (ui.available_width() - 160.0).max(60.0);
            let title_response = ui
                .add_sized(
                    [title_width, 36.0],
                    egui::TextEdit::singleline(&mut title)
                        .font(egui::FontId::new(27.0, crate::brand::semibold()))
                        .frame(egui::Frame::NONE)
                        .hint_text("Untitled"),
                )
                .accessible_name("Page title");
            if title_response.changed() {
                self.title_edit = title;
                self.title_dirty = true;
                self.title_last_edit = Some(Instant::now());
            }
            if title_response.lost_focus() {
                self.flush_title();
            }
            if ui
                .add(egui::Button::new("≡").frame(false))
                .on_hover_text("On this page & backlinks")
                .clicked()
            {
                self.outline_open = !self.outline_open;
            }
            let star = if note.is_favorite { "★" } else { "☆" };
            if ui
                .add(egui::Button::new(egui::RichText::new(star).size(16.0)).frame(false))
                .on_hover_text(if note.is_favorite {
                    "Remove from favorites"
                } else {
                    "Add to favorites"
                })
                .clicked()
            {
                self.worker.send(Command::ToggleFavorite(note.id.clone()));
            }
            let words = self
                .editor
                .as_ref()
                .map(|editor| editor.doc().plain_text().split_whitespace().count())
                .unwrap_or(0);
            let mut block_action = None;
            let mut toggle_split = false;
            ui.menu_button("⋯", |ui| {
                if ui.button("Tags…").clicked() {
                    self.tag_input = note.tags.join(", ");
                    self.tag_editor_note = Some(note.id.clone());
                    self.tag_editor_focus_pending = true;
                    ui.close();
                }
                if ui.button("Duplicate page").clicked() {
                    self.busy = true;
                    self.worker.send(Command::DuplicateNote(note.id.clone()));
                    ui.close();
                }
                if ui
                    .add_enabled(
                        !self.whiteboard_mode,
                        egui::Button::new("Save as template…"),
                    )
                    .clicked()
                {
                    if let Some(editor) = self.editor.as_ref() {
                        self.save_template_json = Some(editor.to_json_string());
                        self.save_template_name = note.title.clone();
                        self.save_template_open = true;
                        self.save_template_focus_pending = true;
                    }
                    ui.close();
                }
                if ui.button("Markdown source…").clicked() {
                    if let Some(editor) = self.editor.as_ref() {
                        self.markdown_text = crate::markdown::to_markdown(editor.doc());
                    }
                    self.markdown_error = None;
                    self.markdown_copied = false;
                    self.markdown_open = true;
                    self.markdown_focus = true;
                    ui.close();
                }
                if ui
                    .add_enabled(!self.whiteboard_mode, egui::Button::new("Find & replace…"))
                    .clicked()
                {
                    self.open_find();
                    ui.close();
                }
                if ui
                    .button("Import Markdown file…")
                    .on_hover_text("Choose a file with the system dialog")
                    .clicked()
                {
                    self.native_import_markdown();
                    ui.close();
                }
                if ui
                    .button("Import Markdown (in-app picker)…")
                    .on_hover_text("Browse folders inside the app")
                    .clicked()
                {
                    self.open_file_picker(FilePickerPurpose::ImportMarkdown);
                    ui.close();
                }
                if ui
                    .add_enabled(
                        !self.whiteboard_mode && self.editor.is_some(),
                        egui::Button::new("Insert image…"),
                    )
                    .on_hover_text("Choose a PNG, JPEG, GIF or WebP with the system dialog")
                    .clicked()
                {
                    self.native_insert_image();
                    ui.close();
                }
                if ui
                    .add_enabled(
                        !self.whiteboard_mode && self.editor.is_some(),
                        egui::Button::new("Insert image (in-app picker)…"),
                    )
                    .on_hover_text("Browse folders inside the app")
                    .clicked()
                {
                    if let Some(after) = self.insertion_index_for_current_page() {
                        self.open_file_picker(FilePickerPurpose::InsertImage { after });
                    }
                    ui.close();
                }
                if ui
                    .add_enabled(
                        !self.whiteboard_mode && self.editor.is_some(),
                        egui::Button::new("Attach file…"),
                    )
                    .on_hover_text("Choose any file with the system dialog")
                    .clicked()
                {
                    self.native_attach_file();
                    ui.close();
                }
                if ui
                    .add_enabled(
                        !self.whiteboard_mode && self.editor.is_some(),
                        egui::Button::new("Attach file (in-app picker)…"),
                    )
                    .on_hover_text("Browse folders inside the app")
                    .clicked()
                {
                    if let Some(after) = self.insertion_index_for_current_page() {
                        self.open_file_picker(FilePickerPurpose::InsertAttachment { after });
                    }
                    ui.close();
                }
                if ui
                    .add_enabled(
                        !self.whiteboard_mode && self.editor.is_some(),
                        egui::Button::new("Insert video…"),
                    )
                    .on_hover_text("Insert a YouTube/Vimeo/generic video link card")
                    .clicked()
                {
                    if let Some(after) = self.insertion_index_for_current_page() {
                        self.open_video_new(after);
                    }
                    ui.close();
                }
                if ui
                    .add_enabled(
                        !self.whiteboard_mode && self.editor.is_some(),
                        egui::Button::new("Paste image from clipboard"),
                    )
                    .clicked()
                {
                    if let Some(after) = self.insertion_index_for_current_page() {
                        self.paste_clipboard_image(after);
                    }
                    ui.close();
                }
                if ui
                    .add_enabled(
                        !self.whiteboard_mode && self.editor.is_some(),
                        egui::Button::new("Paste rich text from clipboard"),
                    )
                    .on_hover_text("Convert clipboard HTML into sanitized blocks")
                    .clicked()
                {
                    if let Some(after) = self.insertion_index_for_current_page() {
                        self.paste_clipboard_rich_text(after);
                    }
                    ui.close();
                }
                if ui
                    .button(if self.split_open {
                        "Close split view"
                    } else {
                        "Open split view"
                    })
                    .clicked()
                {
                    toggle_split = true;
                    ui.close();
                }
                ui.separator();
                ui.add_enabled_ui(
                    self.focused_block.is_some() && !self.whiteboard_mode,
                    |ui| {
                        ui.label(egui::RichText::new("BLOCK").size(10.0).color(ui.faint()));
                        if ui.button("Move block up").clicked() {
                            block_action = Some(BlockAction::MoveUp);
                            ui.close();
                        }
                        if ui.button("Move block down").clicked() {
                            block_action = Some(BlockAction::MoveDown);
                            ui.close();
                        }
                        if ui.button("Duplicate block").clicked() {
                            block_action = Some(BlockAction::Duplicate);
                            ui.close();
                        }
                        if ui.button("Delete block").clicked() {
                            block_action = Some(BlockAction::Delete);
                            ui.close();
                        }
                        ui.menu_button("Turn into", |ui| {
                            if ui.button("Paragraph").clicked() {
                                block_action = Some(BlockAction::Paragraph);
                                ui.close();
                            }
                            for (label, level) in
                                [("Heading 1", 1), ("Heading 2", 2), ("Heading 3", 3)]
                            {
                                if ui.button(label).clicked() {
                                    block_action = Some(BlockAction::Heading(level));
                                    ui.close();
                                }
                            }
                            for (label, list) in [
                                ("Bullet list", "bulletList"),
                                ("Numbered list", "orderedList"),
                                ("Task list", "taskList"),
                            ] {
                                if ui.button(label).clicked() {
                                    block_action = Some(BlockAction::List(list));
                                    ui.close();
                                }
                            }
                            if ui.button("Code block").clicked() {
                                block_action = Some(BlockAction::Code);
                                ui.close();
                            }
                        });
                    },
                );
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("{words} words"))
                        .size(11.0)
                        .color(ui.muted()),
                );
                ui.label(
                    egui::RichText::new(format!("Updated {}", time_ago(&note.updated_at)))
                        .size(11.0)
                        .color(ui.faint()),
                );
                ui.separator();
                if ui.button("Move to trash").clicked() {
                    self.apply_home_intent(HomeIntent::Archive(note.id.clone()));
                    ui.close();
                }
            });
            if let Some(action) = block_action {
                self.apply_block_action(action);
            }
            if toggle_split {
                self.toggle_split_view();
            }
        });
        let saving_now = self.saving || (self.whiteboard_mode && self.whiteboard_saving);
        let dirty_now =
            self.dirty || self.title_dirty || (self.whiteboard_mode && self.whiteboard_dirty);
        ui.horizontal(|ui| {
            if saving_now {
                ui.label(egui::RichText::new("Saving…").size(11.5).color(ui.muted()));
            } else if dirty_now {
                ui.label(
                    egui::RichText::new("● Unsaved")
                        .size(11.5)
                        .color(ui.warning()),
                );
            } else {
                ui.label(
                    egui::RichText::new("● Saved")
                        .size(11.5)
                        .color(ui.success()),
                );
            }
        });
        self.tag_strip(ui, note);
        ui.horizontal(|ui| {
            for (label, mode) in [("Paper", false), ("Whiteboard", true)] {
                if ui
                    .selectable_label(self.whiteboard_mode == mode, label)
                    .clicked()
                {
                    self.whiteboard_mode = mode;
                    if !mode {
                        self.whiteboard_tool = "select".to_owned();
                        self.whiteboard_presenting = None;
                        self.whiteboard_export = None;
                    }
                    ui.ctx().request_repaint();
                }
            }
        });
        ui.add_space(4.0);
        ui.separator();
        if self.whiteboard_mode {
            self.whiteboard_ui(ui);
            return;
        }
        let ime_active = ui.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Ime(_)))
        });
        let view_input = ViewInput {
            enter: !ime_active
                && self.slash.is_none()
                && self.page_link.is_none()
                && ui.input(|input| {
                    input.key_pressed(egui::Key::Enter) && input.modifiers.is_none()
                }),
            backspace: !ime_active
                && ui.input(|input| {
                    input.key_pressed(egui::Key::Backspace) && input.modifiers.is_none()
                }),
            indent: !ime_active
                && ui.input(|input| input.key_pressed(egui::Key::Tab) && !input.modifiers.shift),
            outdent: !ime_active
                && ui.input(|input| input.key_pressed(egui::Key::Tab) && input.modifiers.shift),
            font_scale: self.editor_scale(),
        };
        let mut actions = Vec::new();
        let mut focus = ViewFocus::default();
        let mut focus_request = self.pending_focus.take();
        if let Some(editor) = &self.editor {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let mut path = Vec::new();
                for (index, node) in editor.doc().content.iter().enumerate() {
                    path.push(index);
                    let response = ui
                        .scope(|ui| {
                            render_block(
                                ui,
                                node,
                                0,
                                &mut path,
                                &mut actions,
                                &view_input,
                                &mut focus,
                                &mut focus_request,
                            );
                        })
                        .response;
                    focus.blocks.push((path.clone(), response.rect));
                    path.pop();
                }
            });
        }
        self.pending_focus = None;
        self.apply_actions(actions);
        let ViewFocus {
            path,
            range,
            rect,
            blocks,
        } = focus;
        self.focused_block = path;
        self.focused_range = range;
        self.focused_rect = rect;
        self.block_rects = blocks;
        self.block_handles_ui(ui);
    }

    fn block_handles_ui(&mut self, ui: &mut egui::Ui) {
        if self.whiteboard_mode
            || self.editor.is_none()
            || self.block_rects.is_empty()
            || self.slash.is_some()
            || self.palette_open
            || self.settings_open
            || self.meta_open
            || self.tag_editor_note.is_some()
            || self.block_insert.is_some()
            || self.markdown_open
            || self.bookmark_modal.is_some()
            || self.video_modal.is_some()
            || self.database_options_modal.is_some()
            || self.database_relation_modal.is_some()
            || self.page_embed_modal.is_some()
        {
            return;
        }
        let pointer = ui.input(|input| input.pointer.hover_pos());
        let focused_root = self
            .focused_block
            .as_ref()
            .and_then(|path| path.first().copied());
        let mut start = None;
        let mut insert_at = None;
        for (path, rect) in &self.block_rects {
            if path.len() != 1 {
                continue;
            }
            let index = path[0];
            let left = (rect.left() - 20.0).max(ui.clip_rect().left() + 2.0);
            let handle = egui::Rect::from_min_size(
                egui::pos2(left, rect.top() + 2.0),
                egui::vec2(18.0, 20.0),
            );
            let response = ui.interact(
                handle,
                egui::Id::unique(("block-handle", index)),
                egui::Sense::click_and_drag(),
            );
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Move block"));
            let dragging = self
                .block_drag
                .as_ref()
                .is_some_and(|drag| drag.source == index);
            let active = dragging
                || (self.block_drag.is_none()
                    && (response.hovered()
                        || focused_root == Some(index)
                        || pointer.is_some_and(|point| {
                            egui::Rect::from_min_max(
                                egui::pos2(rect.left() - 22.0, rect.top()),
                                egui::pos2(rect.right(), rect.bottom()),
                            )
                            .contains(point)
                        })));
            if active {
                let fill = if response.hovered() || dragging {
                    ui.surface()
                } else {
                    egui::Color32::TRANSPARENT
                };
                ui.painter().rect_filled(handle, 4, fill);
                ui.painter().text(
                    handle.center(),
                    egui::Align2::CENTER_CENTER,
                    "⠿",
                    egui::FontId::new(14.0, egui::FontFamily::Proportional),
                    if response.hovered() || dragging {
                        ui.paper()
                    } else {
                        ui.faint()
                    },
                );
            }
            if response.hovered() || dragging {
                ui.ctx().set_cursor_icon(if dragging {
                    egui::CursorIcon::Grabbing
                } else {
                    egui::CursorIcon::Grab
                });
            }
            if response.clicked() {
                insert_at = Some((
                    index,
                    response.interact_pointer_pos().unwrap_or(handle.center()),
                ));
            }
            if response.drag_started() {
                start = Some(index);
            }
        }
        if let Some((index, pos)) = insert_at {
            self.block_insert = Some(BlockInsertMenu {
                index,
                pos,
                opened: Instant::now(),
            });
        }
        if let Some(source) = start {
            self.block_drag = Some(BlockDrag {
                source,
                target: source,
            });
        }
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.block_drag = None;
        }
        let Some(mut drag) = self.block_drag else {
            return;
        };
        let mut others: Vec<egui::Rect> = self
            .block_rects
            .iter()
            .filter_map(|(path, rect)| (path.len() == 1 && path[0] != drag.source).then_some(*rect))
            .collect();
        others.sort_by(|a, b| a.top().total_cmp(&b.top()));
        if let Some(point) = pointer {
            drag.target = others
                .iter()
                .filter(|rect| rect.center().y < point.y)
                .count();
        }
        if let Some(first) = self.block_rects.first().map(|(_, rect)| *rect) {
            let y = if drag.target < others.len() {
                others[drag.target].top() - 2.0
            } else if let Some(last) = others.last() {
                last.bottom() + 2.0
            } else {
                first.top()
            };
            let left = first.left().max(ui.clip_rect().left());
            let right = self
                .block_rects
                .iter()
                .map(|(_, rect)| rect.right())
                .fold(left, f32::max);
            ui.painter()
                .hline(left..=right, y, egui::Stroke::new(2.0, ui.accent()));
        }
        if let Some(point) = pointer {
            let preview = self
                .editor
                .as_ref()
                .and_then(|editor| editor.doc().content.get(drag.source))
                .map(block_drag_preview);
            if let Some((label, snippet)) = preview {
                let painter = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::unique("block-drag-ghost"),
                ));
                let screen = ui.ctx().content_rect();
                let size = egui::vec2(250.0, 54.0);
                let mut pos = point + egui::vec2(18.0, 16.0);
                if pos.x + size.x > screen.right() - 8.0 {
                    pos.x = point.x - size.x - 18.0;
                }
                if pos.y + size.y > screen.bottom() - 8.0 {
                    pos.y = point.y - size.y - 18.0;
                }
                let rect = egui::Rect::from_min_size(pos, size);
                painter.rect_filled(
                    rect.translate(egui::vec2(0.0, 3.0)),
                    8,
                    egui::Color32::from_black_alpha(45),
                );
                painter.rect_filled(rect, 8, ui.surface());
                painter.rect_stroke(
                    rect,
                    8,
                    egui::Stroke::new(1.0, ui.accent()),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    rect.min + egui::vec2(10.0, 8.0),
                    egui::Align2::LEFT_TOP,
                    label.to_uppercase(),
                    egui::FontId::new(10.0, crate::brand::semibold()),
                    ui.accent(),
                );
                paint_whiteboard_text(
                    ui,
                    &painter,
                    &snippet,
                    egui::Rect::from_min_size(
                        rect.min + egui::vec2(10.0, 25.0),
                        egui::vec2(230.0, 26.0),
                    ),
                    12.0,
                    ui.paper(),
                );
            }
        }
        if ui.input(|input| input.pointer.any_released()) {
            if let Some(editor) = self.editor.as_mut() {
                if editor.move_block_to(drag.target) {
                    self.pending_focus = Some(editor.selection().path.clone());
                    self.mark_dirty();
                }
            }
            self.block_drag = None;
        } else {
            self.block_drag = Some(drag);
        }
    }

    fn insert_block_after(&mut self, index: usize, command: SlashCommand) {
        if command == SlashCommand::Image {
            self.open_file_picker(FilePickerPurpose::InsertImage { after: index });
            return;
        }
        if command == SlashCommand::File {
            self.open_file_picker(FilePickerPurpose::InsertAttachment { after: index });
            return;
        }
        if command == SlashCommand::Database {
            let data = crate::database::default_json();
            let Some(editor) = self.editor.as_mut() else {
                return;
            };
            if editor.insert_database_after(index, &data) {
                let path = editor.selection().path.clone();
                self.pending_focus = Some(path);
                self.mark_dirty();
            }
            return;
        }
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        if index >= editor.doc().content.len() {
            return;
        }
        let inserted = if command == SlashCommand::Table {
            editor.set_selection(Selection::caret(vec![index], 0));
            editor.insert_table(2, 2)
        } else {
            let Some(node) = empty_block_node(command) else {
                return;
            };
            editor.insert_block_after(index, node)
        };
        if inserted {
            let path = editor.selection().path.clone();
            self.pending_focus = Some(path.clone());
            self.mark_dirty();
            if command == SlashCommand::PageLink {
                self.open_page_link(path);
            }
        }
    }

    fn open_database_relation(
        &mut self,
        path: NodePath,
        row_index: usize,
        column_id: String,
        split: bool,
    ) {
        self.database_relation_modal = Some(DatabaseRelationModal {
            path,
            row_index,
            column_id,
            query: String::new(),
            split,
            error: None,
        });
    }

    fn database_relation_ui(&mut self, ctx: &egui::Context) {
        let Some(mut modal) = self.database_relation_modal.take() else {
            return;
        };
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            return;
        }
        let query = modal.query.trim().to_lowercase();
        let pages: Vec<(String, String)> = self
            .notes
            .iter()
            .filter(|note| query.is_empty() || note.title.to_lowercase().contains(&query))
            .map(|note| {
                (
                    note.id.clone(),
                    if note.title.trim().is_empty() {
                        "Untitled".to_owned()
                    } else {
                        note.title.clone()
                    },
                )
            })
            .collect();
        let mut chosen = None;
        let mut cancel = false;
        egui::Window::new("Link a page")
            .id(egui::Id::unique("database-relation-modal"))
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .show(ctx, |ui| {
                let search = ui.add(
                    egui::TextEdit::singleline(&mut modal.query)
                        .id(egui::Id::unique("database-relation-search"))
                        .desired_width(f32::INFINITY)
                        .hint_text("Search pages…"),
                );
                if ui.memory(|memory| memory.focused().is_none()) {
                    search.request_focus();
                }
                if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    if let Some((id, title)) = pages.first() {
                        chosen = Some((id.clone(), title.clone()));
                    }
                }
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .show(ui, |ui| {
                        if pages.is_empty() {
                            ui.label(
                                egui::RichText::new("No matching pages.")
                                    .size(11.5)
                                    .color(ui.muted()),
                            );
                        }
                        for (id, title) in &pages {
                            if ui
                                .selectable_label(false, clip_text(title, 44))
                                .on_hover_text(title)
                                .clicked()
                            {
                                chosen = Some((id.clone(), title.clone()));
                            }
                        }
                    });
                if let Some(error) = &modal.error {
                    ui.label(
                        egui::RichText::new(error)
                            .size(11.0)
                            .color(ui.visuals().error_fg_color),
                    );
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            return;
        }
        let Some((doc_id, _)) = chosen else {
            self.database_relation_modal = Some(modal);
            return;
        };
        let replaced = if modal.split {
            let Some(editor) = self.split_editor.as_mut() else {
                return;
            };
            let data = editor
                .doc()
                .node(&modal.path)
                .and_then(|node| attr_str(node, "data"))
                .map(str::to_owned);
            let Some(data) = data else {
                return;
            };
            let Some(json) = crate::database::with_relation_cell(
                &data,
                modal.row_index,
                &modal.column_id,
                &doc_id,
            ) else {
                modal.error = Some("That relation could not be saved.".to_owned());
                self.database_relation_modal = Some(modal);
                return;
            };
            let replaced = editor.update_database(&modal.path, &json);
            if replaced {
                self.split_dirty = true;
                self.split_last_edit = Some(Instant::now());
            }
            replaced
        } else {
            let Some(editor) = self.editor.as_mut() else {
                return;
            };
            let data = editor
                .doc()
                .node(&modal.path)
                .and_then(|node| attr_str(node, "data"))
                .map(str::to_owned);
            let Some(data) = data else {
                return;
            };
            let Some(json) = crate::database::with_relation_cell(
                &data,
                modal.row_index,
                &modal.column_id,
                &doc_id,
            ) else {
                modal.error = Some("That relation could not be saved.".to_owned());
                self.database_relation_modal = Some(modal);
                return;
            };
            let replaced = editor.update_database(&modal.path, &json);
            if replaced {
                self.mark_dirty();
            }
            replaced
        };
        if replaced {
            self.database_relation_modal = None;
        } else {
            modal.error = Some("That relation could not be saved.".to_owned());
            self.database_relation_modal = Some(modal);
        }
    }

    fn open_database_options(
        &mut self,
        path: NodePath,
        column_id: String,
        column_name: String,
        options: Vec<String>,
        split: bool,
    ) {
        self.database_options_modal = Some(DatabaseOptionsModal {
            path,
            column_id,
            column_name,
            options,
            new_option: String::new(),
            split,
            error: None,
        });
    }

    fn database_options_ui(&mut self, ctx: &egui::Context) {
        let Some(mut modal) = self.database_options_modal.take() else {
            return;
        };
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            return;
        }
        let mut save = false;
        let mut cancel = false;
        egui::Window::new("Column options")
            .id(egui::Id::unique("database-options-modal"))
            .collapsible(false)
            .resizable(false)
            .default_width(340.0)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "Options for {}",
                        if modal.column_name.trim().is_empty() {
                            "column"
                        } else {
                            modal.column_name.as_str()
                        }
                    ))
                    .size(11.5)
                    .color(ui.muted()),
                );
                ui.add_space(4.0);
                let mut remove = None;
                if modal.options.is_empty() {
                    ui.label(
                        egui::RichText::new("No options yet.")
                            .size(11.0)
                            .color(ui.faint()),
                    );
                }
                for (index, option) in modal.options.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(option).size(12.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button("×")
                                .on_hover_text("Remove option")
                                .clicked()
                            {
                                remove = Some(index);
                            }
                        });
                    });
                }
                if let Some(index) = remove {
                    modal.options.remove(index);
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut modal.new_option)
                            .desired_width(180.0)
                            .hint_text("New option…"),
                    );
                    let enter = response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    if ui.button("Add").clicked() || enter {
                        let option = modal.new_option.trim().to_owned();
                        if !option.is_empty() && !modal.options.contains(&option) {
                            modal.options.push(option);
                            modal.new_option.clear();
                            modal.error = None;
                        }
                        response.request_focus();
                    }
                });
                if let Some(error) = &modal.error {
                    ui.label(
                        egui::RichText::new(error)
                            .size(11.0)
                            .color(ui.visuals().error_fg_color),
                    );
                }
                ui.label(
                    egui::RichText::new(
                        "Click a cell to pick an option; Save records one undo step.",
                    )
                    .size(10.0)
                    .color(ui.faint()),
                );
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            return;
        }
        if !save {
            self.database_options_modal = Some(modal);
            return;
        }
        let replaced = if modal.split {
            let Some(editor) = self.split_editor.as_mut() else {
                return;
            };
            let data = editor
                .doc()
                .node(&modal.path)
                .and_then(|node| attr_str(node, "data"))
                .map(str::to_owned);
            let Some(data) = data else {
                modal.error = Some("That database could not be found.".to_owned());
                self.database_options_modal = Some(modal);
                return;
            };
            let Some(json) = crate::database::with_column_options(
                &data,
                &modal.column_id,
                modal.options.clone(),
            ) else {
                modal.error = Some("Those options could not be applied.".to_owned());
                self.database_options_modal = Some(modal);
                return;
            };
            let replaced = editor.update_database(&modal.path, &json);
            if replaced {
                self.split_dirty = true;
                self.split_last_edit = Some(Instant::now());
            }
            replaced
        } else {
            let Some(editor) = self.editor.as_mut() else {
                return;
            };
            let data = editor
                .doc()
                .node(&modal.path)
                .and_then(|node| attr_str(node, "data"))
                .map(str::to_owned);
            let Some(data) = data else {
                modal.error = Some("That database could not be found.".to_owned());
                self.database_options_modal = Some(modal);
                return;
            };
            let Some(json) = crate::database::with_column_options(
                &data,
                &modal.column_id,
                modal.options.clone(),
            ) else {
                modal.error = Some("Those options could not be applied.".to_owned());
                self.database_options_modal = Some(modal);
                return;
            };
            let replaced = editor.update_database(&modal.path, &json);
            if replaced {
                self.mark_dirty();
            }
            replaced
        };
        if !replaced {
            modal.error = Some("Those options could not be applied.".to_owned());
            self.database_options_modal = Some(modal);
        }
    }

    fn open_page_embed_new(&mut self, after: usize) {
        self.page_embed_modal = Some(PageEmbedModal {
            target: PageEmbedTarget::New { after },
            query: String::new(),
            focus: true,
        });
    }

    fn open_page_embed_edit(&mut self, path: NodePath) {
        self.page_embed_modal = Some(PageEmbedModal {
            target: PageEmbedTarget::Edit { path },
            query: String::new(),
            focus: true,
        });
    }

    fn open_page_embed_edit_split(&mut self, path: NodePath) {
        self.page_embed_modal = Some(PageEmbedModal {
            target: PageEmbedTarget::Split { path },
            query: String::new(),
            focus: true,
        });
    }

    fn open_page_link(&mut self, path: NodePath) {
        self.page_embed_modal = Some(PageEmbedModal {
            target: PageEmbedTarget::Link { path },
            query: String::new(),
            focus: true,
        });
    }

    fn page_embed_modal_ui(&mut self, ctx: &egui::Context) {
        let Some(mut modal) = self.page_embed_modal.take() else {
            return;
        };
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            return;
        }
        let query = modal.query.trim().to_lowercase();
        let pages: Vec<(String, String, String)> = self
            .notes
            .iter()
            .filter(|note| query.is_empty() || note.title.to_lowercase().contains(&query))
            .map(|note| {
                (
                    note.id.clone(),
                    if note.title.trim().is_empty() {
                        "Untitled".to_owned()
                    } else {
                        note.title.clone()
                    },
                    if crate::brand::is_monochrome(ctx) {
                        "▤".to_owned()
                    } else {
                        note.emoji.clone().unwrap_or_else(|| "📄".to_owned())
                    },
                )
            })
            .collect();
        let mut chosen = None;
        let mut cancel = false;
        let linking = matches!(modal.target, PageEmbedTarget::Link { .. });
        egui::Window::new(if linking {
            "Link to a page"
        } else {
            "Embed a page"
        })
        .id(egui::Id::unique("page-embed-modal"))
        .collapsible(false)
        .resizable(false)
        .default_width(380.0)
        .show(ctx, |ui| {
            let search = ui.add(
                egui::TextEdit::singleline(&mut modal.query)
                    .id(egui::Id::unique("page-embed-search"))
                    .desired_width(f32::INFINITY)
                    .hint_text("Search pages…"),
            );
            if std::mem::take(&mut modal.focus) {
                search.request_focus();
            }
            if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                if let Some((id, title, _)) = pages.first() {
                    chosen = Some((id.clone(), title.clone()));
                }
            }
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .show(ui, |ui| {
                    if pages.is_empty() {
                        ui.label(
                            egui::RichText::new("No matching pages.")
                                .size(11.5)
                                .color(ui.muted()),
                        );
                    }
                    let mono = crate::brand::is_monochrome(ui.ctx());
                    for (id, title, icon) in &pages {
                        let custom_icon = !mono && is_custom_icon(icon);
                        let clicked = if custom_icon {
                            if let Some(image) = page_icon_image(icon, 16.0) {
                                ui.horizontal(|ui| {
                                    ui.add(image);
                                    ui.selectable_label(false, clip_text(title, 44))
                                        .on_hover_text(title)
                                })
                                .inner
                                .clicked()
                            } else {
                                ui.selectable_label(false, format!("▤  {}", clip_text(title, 44)))
                                    .on_hover_text(title)
                                    .clicked()
                            }
                        } else {
                            let label = format!("{icon}  {}", clip_text(title, 44));
                            ui.selectable_label(false, label)
                                .on_hover_text(title)
                                .clicked()
                        };
                        if clicked {
                            chosen = Some((id.clone(), title.clone()));
                        }
                    }
                });
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if cancel {
            return;
        }
        let Some((doc_id, title)) = chosen else {
            self.page_embed_modal = Some(modal);
            return;
        };
        let stored_title = if title == "Untitled" {
            String::new()
        } else {
            title
        };
        match modal.target.clone() {
            PageEmbedTarget::New { after } => {
                let focus = self.editor.as_mut().and_then(|editor| {
                    editor
                        .insert_page_embed(after, &doc_id, &stored_title)
                        .then(|| editor.selection().path.clone())
                });
                if let Some(path) = focus {
                    self.pending_focus = Some(path);
                    self.mark_dirty();
                }
            }
            PageEmbedTarget::Edit { path } => {
                let replaced = self
                    .editor
                    .as_mut()
                    .is_some_and(|editor| editor.update_page_embed(&path, &doc_id, &stored_title));
                if replaced {
                    self.mark_dirty();
                }
            }
            PageEmbedTarget::Split { path } => {
                let replaced = self
                    .split_editor
                    .as_mut()
                    .is_some_and(|editor| editor.update_page_embed(&path, &doc_id, &stored_title));
                if replaced {
                    self.split_dirty = true;
                    self.split_last_edit = Some(Instant::now());
                }
            }
            PageEmbedTarget::Link { path } => {
                let target = if stored_title.trim().is_empty() {
                    "Untitled".to_owned()
                } else {
                    stored_title.trim().to_owned()
                };
                let inserted = self.editor.as_mut().is_some_and(|editor| {
                    editor.set_selection(Selection::caret(path.clone(), 0));
                    editor.insert_text(&format!("[[{target}]]"))
                });
                if inserted {
                    self.pending_focus = Some(path);
                    self.mark_dirty();
                }
            }
        }
    }

    fn open_bookmark_new(&mut self, after: usize) {
        self.bookmark_modal = Some(BookmarkModal {
            target: BookmarkTarget::New { after },
            url: "https://".to_owned(),
            title: String::new(),
            error: None,
            focus: true,
        });
    }

    fn open_bookmark_edit(&mut self, path: NodePath, url: String, title: String) {
        self.bookmark_modal = Some(BookmarkModal {
            target: BookmarkTarget::Edit { path },
            url,
            title,
            error: None,
            focus: true,
        });
    }

    fn open_bookmark_edit_split(&mut self, path: NodePath, url: String, title: String) {
        self.bookmark_modal = Some(BookmarkModal {
            target: BookmarkTarget::Split { path },
            url,
            title,
            error: None,
            focus: true,
        });
    }

    fn open_video_new(&mut self, after: usize) {
        self.video_modal = Some(VideoModal {
            after,
            url: "https://".to_owned(),
            title: String::new(),
            error: None,
            focus: true,
        });
    }

    fn video_modal_ui(&mut self, ctx: &egui::Context) {
        let Some(mut modal) = self.video_modal.take() else {
            return;
        };
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            return;
        }
        let mut save = false;
        let mut cancel = false;
        egui::Window::new("Insert video")
            .id(egui::Id::unique("video-modal"))
            .collapsible(false)
            .resizable(false)
            .default_width(430.0)
            .show(ctx, |ui| {
                ui.label("Video URL (YouTube, Vimeo or any http/https link)");
                let url_response = ui.add(
                    egui::TextEdit::singleline(&mut modal.url)
                        .id(egui::Id::unique("video-url"))
                        .desired_width(f32::INFINITY)
                        .hint_text("https://youtube.com/watch?v=…"),
                );
                if std::mem::take(&mut modal.focus) {
                    url_response.request_focus();
                }
                ui.label("Title (optional)");
                ui.add(
                    egui::TextEdit::singleline(&mut modal.title)
                        .id(egui::Id::unique("video-title"))
                        .desired_width(f32::INFINITY)
                        .hint_text("Shown on the video card"),
                );
                ui.label(
                    egui::RichText::new(
                        "The desktop opens the link in your browser; it does not embed a web player.",
                    )
                    .size(10.5)
                    .color(ui.faint()),
                );
                if let Some(error) = &modal.error {
                    ui.label(
                        egui::RichText::new(error)
                            .size(11.0)
                            .color(ui.visuals().error_fg_color),
                    );
                }
                if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    save = true;
                }
                ui.horizontal(|ui| {
                    if ui.button("Insert video").clicked() {
                        save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            return;
        }
        if !save {
            self.video_modal = Some(modal);
            return;
        }
        let url = match normalize_bookmark_url(&modal.url) {
            Ok(url) => url,
            Err(error) => {
                modal.error = Some(error);
                self.video_modal = Some(modal);
                return;
            }
        };
        let title = modal.title.trim().to_owned();
        let focus = self.editor.as_mut().and_then(|editor| {
            editor
                .insert_video(modal.after, &url, &title)
                .then(|| editor.selection().path.clone())
        });
        if let Some(path) = focus {
            self.pending_focus = Some(path);
            self.mark_dirty();
        } else {
            modal.error = Some("That video could not be saved.".to_owned());
            self.video_modal = Some(modal);
        }
    }

    fn bookmark_modal_ui(&mut self, ctx: &egui::Context) {
        let Some(mut modal) = self.bookmark_modal.take() else {
            return;
        };
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            return;
        }
        let editing = matches!(
            modal.target,
            BookmarkTarget::Edit { .. } | BookmarkTarget::Split { .. }
        );
        let mut save = false;
        let mut cancel = false;
        egui::Window::new(if editing {
            "Edit bookmark"
        } else {
            "Add bookmark"
        })
        .id(egui::Id::unique("bookmark-modal"))
        .collapsible(false)
        .resizable(false)
        .default_width(430.0)
        .show(ctx, |ui| {
            ui.label("URL");
            let url_response = ui.add(
                egui::TextEdit::singleline(&mut modal.url)
                    .id(egui::Id::unique("bookmark-url"))
                    .desired_width(f32::INFINITY)
                    .hint_text("https://example.com"),
            );
            if std::mem::take(&mut modal.focus) {
                url_response.request_focus();
            }
            ui.label("Title (optional)");
            ui.add(
                egui::TextEdit::singleline(&mut modal.title)
                    .id(egui::Id::unique("bookmark-title"))
                    .desired_width(f32::INFINITY)
                    .hint_text("Taken from the link when left empty"),
            );
            if let Some(error) = &modal.error {
                ui.label(
                    egui::RichText::new(error)
                        .size(11.0)
                        .color(ui.visuals().error_fg_color),
                );
            }
            if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                save = true;
            }
            ui.horizontal(|ui| {
                if ui
                    .button(if editing { "Save" } else { "Add bookmark" })
                    .clicked()
                {
                    save = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if cancel {
            return;
        }
        if !save {
            self.bookmark_modal = Some(modal);
            return;
        }
        let url = match normalize_bookmark_url(&modal.url) {
            Ok(url) => url,
            Err(error) => {
                modal.error = Some(error);
                self.bookmark_modal = Some(modal);
                return;
            }
        };
        let title = modal.title.trim().to_owned();
        match modal.target.clone() {
            BookmarkTarget::New { after } => {
                let focus = self.editor.as_mut().and_then(|editor| {
                    editor
                        .insert_bookmark(after, &url, &title)
                        .then(|| editor.selection().path.clone())
                });
                if let Some(path) = focus {
                    self.pending_focus = Some(path);
                    self.mark_dirty();
                } else {
                    modal.error = Some("That bookmark could not be saved.".to_owned());
                    self.bookmark_modal = Some(modal);
                }
            }
            BookmarkTarget::Edit { path } => {
                let replaced = self
                    .editor
                    .as_mut()
                    .is_some_and(|editor| editor.update_bookmark(&path, &url, &title));
                if replaced {
                    self.mark_dirty();
                } else {
                    modal.error = Some("That bookmark could not be saved.".to_owned());
                    self.bookmark_modal = Some(modal);
                }
            }
            BookmarkTarget::Split { path } => {
                let replaced = self
                    .split_editor
                    .as_mut()
                    .is_some_and(|editor| editor.update_bookmark(&path, &url, &title));
                if replaced {
                    self.split_dirty = true;
                    self.split_last_edit = Some(Instant::now());
                } else {
                    modal.error = Some("That bookmark could not be saved.".to_owned());
                    self.bookmark_modal = Some(modal);
                }
            }
        }
    }

    fn markdown_source_ui(&mut self, ctx: &egui::Context) {
        if !self.markdown_open {
            return;
        }
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.markdown_open = false;
            self.markdown_error = None;
            self.markdown_copied = false;
            return;
        }
        let mut copy = false;
        let mut apply = false;
        let mut cancel = false;
        let mut export_file = false;
        let mut export_html = false;
        let mut export_file_as = false;
        let mut export_html_as = false;
        egui::Window::new("Markdown source")
            .id(egui::Id::unique("markdown-source-window"))
            .resizable(true)
            .collapsible(false)
            .default_size([600.0, 460.0])
            .min_width(420.0)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Edit the page as Markdown. Copy exports it to the clipboard; Apply replaces the page as one undoable edit.",
                    )
                    .size(11.0)
                    .color(ui.muted()),
                );
                ui.add_space(4.0);
                let response = ui.add(
                    egui::TextEdit::multiline(&mut self.markdown_text)
                        .id(egui::Id::unique("markdown-source-text"))
                        .code_editor()
                        .desired_rows(18)
                        .desired_width(f32::INFINITY),
                );
                if response.changed() {
                    self.markdown_copied = false;
                    self.markdown_error = None;
                }
                if std::mem::take(&mut self.markdown_focus) {
                    response.request_focus();
                }
                if let Some(error) = &self.markdown_error {
                    ui.label(
                        egui::RichText::new(error)
                            .size(11.0)
                            .color(ui.visuals().error_fg_color),
                    );
                }
                ui.horizontal(|ui| {
                    if ui.button("Copy Markdown").clicked() {
                        copy = true;
                    }
                    if ui
                        .button("Save .md file")
                        .on_hover_text("Write the Markdown into the app exports folder")
                        .clicked()
                    {
                        export_file = true;
                    }
                    if ui
                        .button("Save .html file")
                        .on_hover_text("Write a self-contained HTML page into the app exports folder")
                        .clicked()
                    {
                        export_html = true;
                    }
                    if ui
                        .button("Save .md as…")
                        .on_hover_text("Choose where to save the Markdown with the system dialog")
                        .clicked()
                    {
                        export_file_as = true;
                    }
                    if ui
                        .button("Save .html as…")
                        .on_hover_text("Choose where to save the HTML with the system dialog")
                        .clicked()
                    {
                        export_html_as = true;
                    }
                    if self.markdown_copied {
                        ui.label(
                            egui::RichText::new("Copied")
                                .size(11.0)
                                .color(ui.success()),
                        );
                    }
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                            if ui.button("Apply to page").clicked() {
                                apply = true;
                            }
                        },
                    );
                });
            });
        if copy {
            ctx.copy_text(self.markdown_text.clone());
            self.markdown_copied = true;
        }
        if export_file {
            let title = self
                .selected
                .as_ref()
                .and_then(|id| self.notes.iter().find(|note| &note.id == id))
                .map(|note| note.title.as_str())
                .unwrap_or("note");
            let filename = export_markdown_filename(title);
            self.worker.send(Command::ExportMarkdown {
                filename: filename.clone(),
                text: self.markdown_text.clone(),
            });
            self.notice = Some((format!("Exporting {filename}…"), Instant::now()));
        }
        if export_html {
            let title = self
                .selected
                .as_ref()
                .and_then(|id| self.notes.iter().find(|note| &note.id == id))
                .map(|note| note.title.as_str())
                .unwrap_or("note");
            let doc = crate::markdown::from_markdown(&self.markdown_text);
            let html = crate::markdown::to_html(&doc, title);
            let filename = export_html_filename(title);
            self.worker.send(Command::ExportMarkdown {
                filename: filename.clone(),
                text: html,
            });
            self.notice = Some((format!("Exporting {filename}…"), Instant::now()));
        }
        if export_file_as || export_html_as {
            let title = self
                .selected
                .as_ref()
                .and_then(|id| self.notes.iter().find(|note| &note.id == id))
                .map(|note| note.title.as_str())
                .unwrap_or("note");
            if export_file_as {
                let filename = export_markdown_filename(title);
                if let Some(path) =
                    native_save_file("Save Markdown", &filename, "Markdown", &["md"])
                {
                    let path_text = path.to_string_lossy().into_owned();
                    self.worker.send(Command::WriteFile {
                        path: path_text.clone(),
                        data: self.markdown_text.clone().into_bytes(),
                    });
                    self.notice = Some((format!("Saving {path_text}…"), Instant::now()));
                }
            }
            if export_html_as {
                let filename = export_markdown_filename(title);
                let filename = {
                    let stem = filename.trim_end_matches(".md");
                    format!("{stem}.html")
                };
                if let Some(path) =
                    native_save_file("Save HTML", &filename, "HTML", &["html", "htm"])
                {
                    let doc = crate::markdown::from_markdown(&self.markdown_text);
                    let html = crate::markdown::to_html(&doc, title);
                    let path_text = path.to_string_lossy().into_owned();
                    self.worker.send(Command::WriteFile {
                        path: path_text.clone(),
                        data: html.into_bytes(),
                    });
                    self.notice = Some((format!("Saving {path_text}…"), Instant::now()));
                }
            }
        }
        if apply {
            let doc = crate::markdown::from_markdown(&self.markdown_text);
            let replaced = self
                .editor
                .as_mut()
                .is_some_and(|editor| editor.replace_document(doc));
            if replaced {
                let focus = self
                    .editor
                    .as_ref()
                    .map(|editor| editor.selection().path.clone());
                self.pending_focus = focus;
                self.mark_dirty();
                self.markdown_open = false;
                self.markdown_error = None;
                self.markdown_copied = false;
                self.bookmark_modal = None;
                self.video_modal = None;
                self.database_options_modal = None;
                self.database_relation_modal = None;
                self.database_relation_modal = None;
                self.page_embed_modal = None;
                self.page_embed_modal = None;
            } else {
                self.markdown_error =
                    Some("The Markdown could not be converted into a valid page.".to_owned());
            }
        }
        if cancel {
            self.markdown_open = false;
            self.markdown_error = None;
            self.markdown_copied = false;
        }
    }

    fn block_insert_ui(&mut self, ctx: &egui::Context) {
        let Some(menu) = self.block_insert.take() else {
            return;
        };
        let mut chosen = None;
        let mut keep = true;
        let mut pos = menu.pos;
        let content = ctx.content_rect();
        let menu_size = egui::vec2(270.0, 370.0);
        if pos.y + menu_size.y > content.bottom() {
            pos.y = (pos.y - menu_size.y - 8.0).max(content.top() + 8.0);
        }
        if pos.x + menu_size.x > content.right() {
            pos.x = (content.right() - menu_size.x - 8.0).max(content.left() + 8.0);
        }
        let shown = egui::Window::new("Insert block")
            .id(egui::Id::unique("block-insert-menu"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .current_pos(pos)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new("INSERT BLOCK")
                        .size(10.0)
                        .color(ui.faint()),
                );
                ui.set_min_width(236.0);
                egui::Grid::new("block-insert-grid")
                    .num_columns(2)
                    .spacing([4.0, 4.0])
                    .show(ui, |ui| {
                        for (position, command) in SlashCommand::ALL.iter().enumerate() {
                            let response =
                                ui.add_sized([114.0, 24.0], egui::Button::new(command.label()));
                            if position == 0 && menu.opened.elapsed() < Duration::from_millis(120) {
                                response.request_focus();
                            }
                            if response.clicked() {
                                chosen = Some(*command);
                            }
                            if position % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
                ui.label(
                    egui::RichText::new("Click a handle to insert; drag to move.")
                        .size(10.0)
                        .color(ui.faint()),
                );
            });
        let hovered = shown.as_ref().is_some_and(|inner| inner.response.hovered());
        if let Some(command) = chosen {
            match command {
                SlashCommand::Bookmark => self.open_bookmark_new(menu.index),
                SlashCommand::Video => self.open_video_new(menu.index),
                SlashCommand::PageEmbed => self.open_page_embed_new(menu.index),
                _ => self.insert_block_after(menu.index, command),
            }
            keep = false;
        }
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            keep = false;
        }
        let grace = menu.opened.elapsed() > Duration::from_millis(150);
        if grace && ctx.input(|input| input.pointer.any_click()) && !hovered {
            keep = false;
        }
        if keep {
            self.block_insert = Some(menu);
        } else if chosen.is_none() {
            if let Some(editor) = self.editor.as_ref() {
                self.pending_focus = Some(editor.selection().path.clone());
            }
        }
    }

    fn tag_strip(&mut self, ui: &mut egui::Ui, note: &NoteSummary) {
        let mut remove = None;
        let mut add = None;
        ui.horizontal_wrapped(|ui| {
            for tag in &note.tags {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(format!("#{tag}  ×"))
                                .size(11.5)
                                .color(ui.accent()),
                        )
                        .frame(false),
                    )
                    .clicked()
                {
                    remove = Some(tag.clone());
                }
            }
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.tag_input)
                    .hint_text("Add tag")
                    .desired_width(90.0)
                    .frame(egui::Frame::NONE),
            );
            if response.lost_focus()
                && ui.input(|input| input.key_pressed(egui::Key::Enter))
                && !self.tag_input.trim().is_empty()
            {
                add = Some(self.tag_input.trim().to_owned());
                self.tag_input.clear();
            }
        });
        if let Some(tag) = remove {
            let tags = note
                .tags
                .iter()
                .filter(|existing| **existing != tag)
                .cloned()
                .collect();
            self.busy = true;
            self.worker.send(Command::SetTags {
                id: note.id.clone(),
                tags,
            });
        }
        if let Some(tag) = add {
            let mut tags = note.tags.clone();
            if !tags
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(&tag))
            {
                tags.push(tag);
            }
            self.busy = true;
            self.worker.send(Command::SetTags {
                id: note.id.clone(),
                tags,
            });
        }
    }

    fn unlocked_ui(&mut self, ui: &mut egui::Ui) {
        self.page_link_keyboard(ui.ctx());
        let note_titles: std::collections::HashMap<String, String> = self
            .notes
            .iter()
            .map(|note| {
                (
                    note.id.clone(),
                    if note.title.trim().is_empty() {
                        "Untitled".to_owned()
                    } else {
                        note.title.clone()
                    },
                )
            })
            .collect();
        ui.ctx()
            .data_mut(|data| data.insert_temp(egui::Id::unique("app-note-titles"), note_titles));
        if self.background_style != "matte" {
            crate::brand::paint_app_background(
                ui.ctx(),
                ui.ctx().content_rect(),
                ui.bg(),
                ui.accent(),
                &self.background_style,
            );
        }
        if !self.sidebar_open {
            egui::Area::new(egui::Id::unique("sidebar-expand"))
                .fixed_pos(egui::pos2(8.0, 8.0))
                .show(ui.ctx(), |ui| {
                    if ui
                        .button("☰")
                        .on_hover_text("Expand sidebar (Ctrl/Cmd+B)")
                        .clicked()
                    {
                        self.sidebar_open = true;
                    }
                });
        }
        if self.sidebar_open {
            self.sidebar_ui(ui);
        }
        if self.editor.is_some()
            && self.outline_open
            && !self.show_archive
            && !self.whiteboard_mode
            && !self.graph_open
        {
            self.outline_ui(ui);
        }

        // The editor toolbar belongs to the document area, not beneath the
        // sidebar. Creating it after the side panel keeps it inside the
        // remaining rectangle and lets the note cards use the full height.
        self.editor_tools(ui);

        self.central_ui(ui);

        if self.composer_open {
            let mut create = false;
            let mut cancel = false;
            egui::Window::new("New note")
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .collapsible(false)
                .resizable(false)
                .min_width(460.0)
                .show(ui.ctx(), |ui| {
                    ui.label("Title");
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.new_title)
                            .hint_text("Note title")
                            .desired_width(f32::INFINITY),
                    );
                    if self.composer_focus {
                        response.request_focus();
                        self.composer_focus = false;
                    }
                    if response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        create = true;
                    }
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("Template").size(11.0).color(ui.faint()));
                    ui.horizontal_wrapped(|ui| {
                        for template in NoteTemplate::ALL {
                            let label = if crate::brand::is_monochrome(ui.ctx()) {
                                template.label().to_owned()
                            } else {
                                format!("{}  {}", template.icon(), template.label())
                            };
                            if ui
                                .selectable_label(
                                    self.new_note_template == template
                                        && self.new_note_user_template.is_none(),
                                    label,
                                )
                                .clicked()
                            {
                                self.new_note_template = template;
                                self.new_note_user_template = None;
                                let current = self.new_title.trim().to_owned();
                                let is_template_name = NoteTemplate::ALL.iter().any(|other| {
                                    *other != NoteTemplate::Blank && other.label() == current
                                });
                                if current.is_empty() || is_template_name {
                                    self.new_title = if template == NoteTemplate::Blank {
                                        String::new()
                                    } else {
                                        template.label().to_owned()
                                    };
                                }
                            }
                        }
                    });
                    let user_templates = self.templates.clone();
                    if !user_templates.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new("Saved templates")
                                .size(11.0)
                                .color(ui.faint()),
                        );
                        ui.horizontal_wrapped(|ui| {
                            for template in user_templates {
                                let selected = self.new_note_user_template.as_deref()
                                    == Some(template.id.as_str());
                                let response = ui.selectable_label(selected, &template.name);
                                if response.clicked() {
                                    self.new_note_user_template = Some(template.id.clone());
                                    let current = self.new_title.trim().to_owned();
                                    let is_template_name =
                                        self.templates.iter().any(|other| other.name == current);
                                    if current.is_empty() || is_template_name {
                                        self.new_title = template.name.clone();
                                    }
                                }
                                response.context_menu(|ui| {
                                    if ui.button("Delete template").clicked() {
                                        self.worker.send(Command::DeleteTemplate {
                                            id: template.id.clone(),
                                        });
                                        if self.new_note_user_template.as_deref()
                                            == Some(template.id.as_str())
                                        {
                                            self.new_note_user_template = None;
                                        }
                                        ui.close();
                                    }
                                });
                            }
                        });
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Create").clicked() {
                            create = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if create && !self.new_title.trim().is_empty() {
                let title = self.new_title.trim().to_owned();
                let template = self.new_note_template;
                let user_template = self.new_note_user_template.clone();
                self.new_title.clear();
                self.composer_open = false;
                self.new_note_template = NoteTemplate::Blank;
                self.new_note_user_template = None;
                self.busy = true;
                if let Some(id) = user_template {
                    if let Some(template) = self.templates.iter().find(|template| template.id == id)
                    {
                        self.worker.send(Command::CreateNoteFromTemplate {
                            title,
                            json: template.doc_json.clone(),
                        });
                    } else {
                        self.worker.send(Command::CreateNote(title));
                    }
                } else {
                    match template.content() {
                        Some(json) => {
                            self.worker.send(Command::CreateNoteFromTemplate {
                                title,
                                json: json.to_string(),
                            });
                        }
                        None => {
                            self.worker.send(Command::CreateNote(title));
                        }
                    }
                }
            }
            if cancel {
                self.composer_open = false;
                self.new_title.clear();
                self.new_note_template = NoteTemplate::Blank;
                self.new_note_user_template = None;
            }
        }

        if self.new_folder_open {
            let mut create = false;
            let mut cancel = false;
            let subfolder_of = self
                .new_folder_parent
                .as_ref()
                .map(|parent_id| folder_path(&self.folders, parent_id));
            egui::Window::new(if subfolder_of.is_some() {
                "New subfolder"
            } else {
                "New folder"
            })
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                if let Some(parent) = &subfolder_of {
                    ui.label(
                        egui::RichText::new(format!("Inside {parent}"))
                            .size(11.0)
                            .color(ui.muted()),
                    );
                }
                ui.label("Name");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.new_folder_name).hint_text("Folder name"),
                );
                if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    create = true;
                }
                ui.horizontal(|ui| {
                    if ui.button("Create").clicked() {
                        create = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
            if create && !self.new_folder_name.trim().is_empty() {
                let name = self.new_folder_name.trim().to_owned();
                self.new_folder_name.clear();
                self.new_folder_open = false;
                if let Some(parent_id) = self.new_folder_parent.take() {
                    self.worker
                        .send(Command::CreateSubfolder { name, parent_id });
                } else {
                    self.worker.send(Command::CreateFolder(name));
                }
            }
            if cancel {
                self.new_folder_open = false;
                self.new_folder_parent = None;
                self.new_folder_name.clear();
            }
        }

        if let Some((id, _)) = self.renaming_folder.clone() {
            let mut save = false;
            let mut cancel = false;
            egui::Window::new("Rename folder")
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.label("Name");
                    let response = ui.add(egui::TextEdit::singleline(&mut self.rename_folder_name));
                    if response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        save = true;
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            save = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if save && !self.rename_folder_name.trim().is_empty() {
                let name = self.rename_folder_name.trim().to_owned();
                self.renaming_folder = None;
                self.worker.send(Command::RenameFolder { id, name });
            }
            if cancel {
                self.renaming_folder = None;
            }
        }

        if let Some(id) = self.tag_editor_note.clone() {
            let mut save = false;
            let mut cancel = false;
            egui::Window::new("Page tags")
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.label("Separate tags with commas. A page can have up to 50 tags.");
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.tag_input)
                            .hint_text("work, reading, ideas")
                            .char_limit(4096)
                            .desired_width(360.0),
                    );
                    if self.tag_editor_focus_pending {
                        response.request_focus();
                        self.tag_editor_focus_pending = false;
                    }
                    if response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        save = true;
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Save tags").clicked() {
                            save = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if save {
                let raw_tags = self
                    .tag_input
                    .split(',')
                    .map(str::trim)
                    .filter(|tag| !tag.is_empty())
                    .map(str::to_owned)
                    .collect();
                match crate::core_worker::normalize_tags(raw_tags) {
                    Ok(tags) => {
                        self.worker.send(Command::SetTags { id, tags });
                        self.tag_editor_note = None;
                        self.tag_editor_focus_pending = false;
                        self.tag_input.clear();
                        self.busy = true;
                        self.error = None;
                    }
                    Err(message) => {
                        // Keep the dialog open so the user can correct the
                        // value instead of losing the text on validation.
                        self.error = Some(message);
                    }
                }
            }
            if cancel {
                self.tag_editor_note = None;
                self.tag_editor_focus_pending = false;
                self.tag_input.clear();
            }
        }

        if self.meta_open {
            if let Some(id) = self.selected.clone() {
                self.page_meta_ui(ui.ctx(), id);
            }
        }

        self.block_insert_ui(ui.ctx());
        self.bookmark_modal_ui(ui.ctx());
        self.video_modal_ui(ui.ctx());
        self.database_options_ui(ui.ctx());
        self.database_relation_ui(ui.ctx());
        self.page_embed_modal_ui(ui.ctx());
        self.markdown_source_ui(ui.ctx());
        self.mark_bubble_ui(ui.ctx());

        if self.slash.is_some() {
            self.slash_ui(ui.ctx());
        }
        if self.page_link.is_some() {
            self.page_link_ui(ui.ctx());
        }

        if self.settings_open {
            self.settings_ui(ui.ctx());
        }
        self.ai_ui(ui.ctx());
        self.ai_settings_ui(ui.ctx());
        self.sync_ui(ui.ctx());
        self.restore_ui(ui.ctx());
        self.file_picker_ui(ui.ctx());
        self.save_template_ui(ui.ctx());
        self.find_ui(ui.ctx());
        self.shortcuts_ui(ui.ctx());

        if let Some(id) = self.pending_delete.clone() {
            let title = self
                .archived
                .iter()
                .find(|note| note.id == id)
                .map(|note| note.title.clone())
                .unwrap_or_else(|| "This page".to_owned());
            let mut confirm = false;
            let mut cancel = false;
            egui::Window::new("Delete permanently?")
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.label(format!(
                        "\"{title}\" will be gone forever. This cannot be undone."
                    ));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Delete permanently").clicked() {
                            confirm = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if confirm {
                self.pending_delete = None;
                self.busy = true;
                self.worker.send(Command::DeleteNote(id));
            }
            if cancel {
                self.pending_delete = None;
            }
        }

        if self.palette_open {
            self.palette_ui(ui.ctx());
        }
        if self.whiteboard_export.is_some() {
            self.whiteboard_export_ui(ui.ctx());
        } else if self.whiteboard_presenting.is_some() {
            self.whiteboard_presentation_ui(ui.ctx());
        }
    }
}

impl Drop for EnclaveApp {
    fn drop(&mut self) {
        if self.title_dirty {
            if let Some(id) = self.title_note_id.clone() {
                self.worker.send(Command::RenameDocument {
                    id,
                    title: self.title_edit.trim().to_owned(),
                });
            }
        }
        if self.dirty && !self.saving {
            if let (Some(id), Some(editor)) = (self.selected.clone(), self.editor.as_ref()) {
                self.worker.send(Command::SaveDoc {
                    document_id: id,
                    json: editor.to_json_string(),
                });
            }
        }
        if self.split_dirty {
            if let (Some(id), Some(editor)) =
                (self.split_note_id.clone(), self.split_editor.as_ref())
            {
                self.worker.send(Command::SaveDoc {
                    document_id: id,
                    json: editor.to_json_string(),
                });
            }
        }
        if self.whiteboard_dirty {
            if let Some(id) = self.selected.clone() {
                if let Ok(json) = serde_json::to_string(&WhiteboardDoc {
                    elements: self.whiteboard.clone(),
                    extra: serde_json::Map::new(),
                }) {
                    self.worker.send(Command::SaveWhiteboard {
                        document_id: id,
                        json,
                    });
                }
            }
        }
        self.password.zeroize();
        self.confirm.zeroize();
        self.restore_secret.zeroize();
        if let Some(mnemonic) = &mut self.mnemonic {
            mnemonic.zeroize();
        }
    }
}

impl eframe::App for EnclaveApp {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        while let Some(event) = self.worker.try_recv() {
            self.handle_event(event);
        }

        // Any input counts as activity for the idle auto-lock timer.
        if ui.input(|input| !input.events.is_empty()) {
            self.last_activity = Instant::now();
        }

        if matches!(self.screen, Screen::Unlocked) {
            self.poll_whiteboard_export();
            if self.whiteboard_presenting.is_some() {
                self.whiteboard_presentation_input(ui.ctx());
            }
        }

        if matches!(self.screen, Screen::Unlocked) {
            if self.whiteboard_presenting.is_none() {
                if ui.input(|input| input.modifiers.command && input.key_pressed(egui::Key::N))
                    && !self.composer_open
                {
                    self.open_composer();
                }
                if ui.input(|input| input.modifiers.command && input.key_pressed(egui::Key::F)) {
                    self.open_find();
                }
                if ui.input(|input| input.modifiers.command && input.key_pressed(egui::Key::L)) {
                    self.lock_now();
                }
                if ui.input(|input| input.modifiers.command && input.key_pressed(egui::Key::B)) {
                    self.sidebar_open = !self.sidebar_open;
                }
                if ui.input(|input| input.modifiers.command && input.key_pressed(egui::Key::K)) {
                    self.palette_open = true;
                    self.palette_focus_pending = true;
                    self.palette_query.clear();
                    self.palette_selection = 0;
                }
                if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    if self.slash.is_some() || self.page_link.is_some() {
                        self.slash = None;
                        self.page_link = None;
                    } else if self.palette_open {
                        self.palette_open = false;
                        self.palette_query.clear();
                        self.palette_selection = 0;
                    } else if self.shortcuts_open {
                        self.shortcuts_open = false;
                    } else if !self.search_query.is_empty() {
                        self.search_query.clear();
                        self.search_results.clear();
                        self.search_sent.clear();
                        self.search_last_edit = None;
                    } else if self.composer_open {
                        self.composer_open = false;
                        self.new_title.clear();
                    } else if self.new_folder_open {
                        self.new_folder_open = false;
                        self.new_folder_parent = None;
                        self.new_folder_name.clear();
                    } else if self.renaming_folder.is_some() {
                        self.renaming_folder = None;
                    } else if self.tag_editor_note.is_some() {
                        self.tag_editor_note = None;
                        self.tag_editor_focus_pending = false;
                        self.tag_input.clear();
                    }
                }
            }
            if self.auto_lock_minutes > 0 && !self.busy {
                if self.last_activity.elapsed()
                    >= Duration::from_secs(self.auto_lock_minutes as u64 * 60)
                {
                    self.lock_now();
                } else {
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                }
            }
        }
        if self.screen == Screen::Unlocked {
            let dropped = ui.input(|input| input.raw.dropped_files.clone());
            if !dropped.is_empty() {
                self.import_dropped_files(dropped);
            }
        }
        if !matches!(self.screen, Screen::Unlocked) {
            // The vault gate stays dark: appearance lives inside the encrypted
            // vault, so it is not known before unlock.
            ui.ctx().set_theme(egui::ThemePreference::Dark);
        } else if self.appearance_dirty {
            crate::brand::apply_appearance(
                ui.ctx(),
                &self.theme_mode,
                &self.accent,
                &self.density,
                self.true_black,
                &self.background_style,
                &self.corner_style,
                self.reduce_motion,
                &self.typeface,
            );
            self.appearance_dirty = false;
        }
        if ui.input(|input| input.key_pressed(egui::Key::S) && input.modifiers.command) {
            self.save_selected();
            self.save_split();
        }
        if !self.whiteboard_mode && self.editor.is_some() {
            let undo = ui.input(|input| {
                input.modifiers.command && input.key_pressed(egui::Key::Z) && !input.modifiers.shift
            });
            let redo = ui.input(|input| {
                input.modifiers.command
                    && (input.key_pressed(egui::Key::Y)
                        || (input.key_pressed(egui::Key::Z) && input.modifiers.shift))
            });
            if undo || redo {
                let mut changed = false;
                let mut focus = None;
                if let Some(editor) = self.editor.as_mut() {
                    changed = if redo { editor.redo() } else { editor.undo() };
                    focus = Some(editor.selection().path.clone());
                }
                if changed {
                    self.pending_focus = focus;
                    self.mark_dirty();
                }
            }
        }
        if self.dirty
            && !self.saving
            && self
                .last_edit
                .is_some_and(|edited| edited.elapsed() >= Duration::from_millis(700))
        {
            self.save_selected();
        }
        if self.title_dirty
            && self.title_in_flight.is_none()
            && self
                .title_last_edit
                .is_some_and(|edited| edited.elapsed() >= Duration::from_millis(700))
        {
            self.flush_title();
        }
        if self.whiteboard_dirty
            && !self.whiteboard_saving
            && self
                .whiteboard_last_edit
                .is_some_and(|edited| edited.elapsed() >= Duration::from_millis(700))
        {
            self.save_whiteboard();
        }
        if self.split_dirty
            && !self.split_saving
            && self
                .split_last_edit
                .is_some_and(|edited| edited.elapsed() >= Duration::from_millis(700))
        {
            self.save_split();
        }
        if self.split_dirty || self.split_saving {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        if self.whiteboard_dirty || self.whiteboard_saving {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        if self.busy
            || self.dirty
            || self.saving
            || self.title_dirty
            || self.title_in_flight.is_some()
        {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }

        if matches!(self.screen, Screen::Unlocked) {
            if let Some(error) = self.error.clone() {
                egui::Panel::bottom("error")
                    .frame(
                        egui::Frame::new()
                            .fill(ui.surface())
                            .inner_margin(egui::Margin::symmetric(16, 6)),
                    )
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.colored_label(ui.error(), error);
                            if ui.button("Dismiss").clicked() {
                                self.error = None;
                            }
                        });
                    });
            }
        }

        if self.screen == Screen::Locked && !self.gate_form_visible {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }

        match self.screen {
            Screen::Locked => self.locked_ui(ui),
            Screen::Mnemonic => {
                if let Some(mnemonic) = self.mnemonic.take() {
                    let acknowledged = self.mnemonic_ui(ui, &mnemonic);
                    if acknowledged {
                        let mut mnemonic = mnemonic;
                        mnemonic.zeroize();
                        self.acknowledge_mnemonic();
                    } else {
                        self.mnemonic = Some(mnemonic);
                    }
                }
            }
            Screen::Unlocked => self.unlocked_ui(ui),
        }
        self.notice_ui(ui.ctx());
        self.trash_undo_ui(ui.ctx());
    }
}

fn ui_corner(ui: &egui::Ui, base: u8) -> u8 {
    let current = ui.visuals().widgets.inactive.corner_radius.nw;
    let delta = current as i32 - 8;
    (base as i32 + delta).clamp(0, 40) as u8
}

fn attr_str<'a>(node: &'a ProseMirrorNode, key: &str) -> Option<&'a str> {
    node.attrs.as_ref()?.get(key)?.as_str()
}

fn attr_bool(node: &ProseMirrorNode, key: &str) -> Option<bool> {
    node.attrs.as_ref()?.get(key)?.as_bool()
}

fn attr_i64(node: &ProseMirrorNode, key: &str) -> Option<i64> {
    node.attrs.as_ref()?.get(key)?.as_i64()
}

#[derive(Clone, Copy)]
enum BlockAction {
    MoveUp,
    MoveDown,
    Duplicate,
    Delete,
    Paragraph,
    Heading(u8),
    List(&'static str),
    Code,
}

#[derive(Clone, Copy)]
enum TableAction {
    Insert,
    AddRow,
    DeleteRow,
    AddColumn,
    DeleteColumn,
    WidenColumn,
    NarrowColumn,
    ResetColumnWidths,
}

enum EditorAction {
    Replace {
        path: NodePath,
        text: String,
    },
    Split {
        path: NodePath,
        offset: usize,
    },
    MergeBackward {
        path: NodePath,
    },
    ToggleTask {
        path: NodePath,
    },
    CycleCallout(NodePath),
    EditBookmark(NodePath),
    ToggleToggle(NodePath),
    OpenPageEmbed(String),
    EditPageEmbed(NodePath),
    UpdateDatabase {
        path: NodePath,
        data: String,
    },
    EditDatabaseOptions {
        path: NodePath,
        column_id: String,
    },
    EditDatabaseRelation {
        path: NodePath,
        row_index: usize,
        column_id: String,
    },
    CreateLinkedDatabase {
        path: NodePath,
    },
    SetCodeLanguage {
        path: NodePath,
        language: String,
    },
    Tab {
        path: NodePath,
        backwards: bool,
    },
}

/// A sidebar action. Rendered rows only produce intents; the app applies them
/// after the panel closure returns so `self` is not mutably borrowed twice.
enum HomeIntent {
    Home,
    Search,
    Graph,
    Ai,
    Trash,
    NewNote,
    Journal,
    ShowAll,
    Settings,
    Sync,
    Select(String),
    ToggleFavorite(String),
    Archive(String),
    SelectFolder(Option<String>),
    SelectTag(Option<String>),
    EditTags(String),
    NewFolder,
    NewSubfolder(String),
    RenameFolderStart {
        id: String,
        name: String,
    },
    MoveFolder {
        id: String,
        parent_id: Option<String>,
    },
    DeleteFolder(String),
    Move {
        id: String,
        folder_id: Option<String>,
    },
}

/// How the home list draws pages. `List` is one compact line, `Cards` adds a
/// preview line, `Gallery` is a two-column card grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoteLayout {
    List,
    Cards,
    Gallery,
    Icons,
}

impl NoteLayout {
    fn parse(value: &str) -> Self {
        match value {
            "cards" => Self::Cards,
            "gallery" => Self::Gallery,
            "icons" => Self::Icons,
            _ => Self::List,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Cards => "cards",
            Self::Gallery => "gallery",
            Self::Icons => "icons",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::List => "List",
            Self::Cards => "Cards",
            Self::Gallery => "Gallery",
            Self::Icons => "Icons",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoteSort {
    Updated,
    Title,
    Created,
}

impl NoteSort {
    fn parse(value: &str) -> Self {
        match value {
            "title" => Self::Title,
            "created" => Self::Created,
            _ => Self::Updated,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Updated => "updated",
            Self::Title => "title",
            Self::Created => "created",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Updated => "Updated",
            Self::Title => "Title",
            Self::Created => "Created",
        }
    }
}

/// One row in the command palette.
#[derive(Clone, PartialEq, Eq)]
enum PaletteItem {
    NewNote,
    NewFolder,
    FindInPage,
    Graph,
    Ai,
    SyncDevices,
    ToggleArchive,
    ImportMarkdown,
    ExportMarkdown,
    ExportHtml,
    BackupVault,
    RestoreBackup,
    CheckUpdates,
    Settings,
    Shortcuts,
    Theme,
    Split,
    Lock,
    Note(String),
}

/// Case-insensitive substring match used by the command palette.
fn palette_matches(label: &str, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    label.to_lowercase().contains(&query.to_lowercase())
}

/// The retired desktop's built-in page templates, stored as ProseMirror JSON
/// in the same document block the editor writes on save.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NoteTemplate {
    Blank,
    Checklist,
    Meeting,
    Project,
    Journal,
    Book,
}

impl NoteTemplate {
    const ALL: [Self; 6] = [
        Self::Blank,
        Self::Checklist,
        Self::Meeting,
        Self::Project,
        Self::Journal,
        Self::Book,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Blank => "Blank",
            Self::Checklist => "Checklist",
            Self::Meeting => "Meeting Notes",
            Self::Project => "Project Plan",
            Self::Journal => "Daily Journal",
            Self::Book => "Book Notes",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Blank => "▤",
            Self::Checklist => "☑",
            Self::Meeting => "▦",
            Self::Project => "◈",
            Self::Journal => "✎",
            Self::Book => "▭",
        }
    }

    fn content(self) -> Option<serde_json::Value> {
        let doc = |content: Vec<serde_json::Value>| serde_json::json!({ "type": "doc", "content": content });
        match self {
            Self::Blank => None,
            Self::Checklist => Some(doc(vec![
                tpl_heading(1, "Checklist"),
                tpl_task(""),
                tpl_task(""),
                tpl_task(""),
            ])),
            Self::Meeting => Some(doc(vec![
                tpl_heading(1, "Meeting Notes"),
                tpl_paragraph("Date:  •  Attendees: "),
                tpl_heading(2, "Agenda"),
                tpl_bullet(""),
                tpl_bullet(""),
                tpl_heading(2, "Discussion"),
                tpl_paragraph(""),
                tpl_heading(2, "Action Items"),
                tpl_task(""),
                tpl_task(""),
            ])),
            Self::Project => Some(doc(vec![
                tpl_heading(1, "Project Plan"),
                tpl_paragraph("Goal: "),
                tpl_heading(2, "Scope"),
                tpl_bullet(""),
                tpl_bullet(""),
                tpl_heading(2, "Milestones"),
                tpl_bullet(""),
                tpl_bullet(""),
                tpl_heading(2, "Risks"),
                tpl_paragraph(""),
            ])),
            Self::Journal => Some(doc(vec![
                tpl_heading(1, "Journal"),
                tpl_paragraph(""),
                tpl_heading(2, "What went well?"),
                tpl_paragraph(""),
                tpl_heading(2, "What could be better?"),
                tpl_paragraph(""),
                tpl_heading(2, "Tomorrow"),
                tpl_task(""),
            ])),
            Self::Book => Some(doc(vec![
                tpl_heading(1, "Book Notes"),
                tpl_paragraph("Author:  •  Rating: "),
                tpl_heading(2, "Summary"),
                tpl_paragraph(""),
                tpl_heading(2, "Key Quotes"),
                tpl_bullet(""),
                tpl_bullet(""),
                tpl_heading(2, "My Takeaways"),
                tpl_paragraph(""),
            ])),
        }
    }
}

fn tpl_paragraph(text: &str) -> serde_json::Value {
    if text.is_empty() {
        serde_json::json!({ "type": "paragraph" })
    } else {
        serde_json::json!({
            "type": "paragraph",
            "content": [{ "type": "text", "text": text }]
        })
    }
}

fn tpl_heading(level: u8, text: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "heading",
        "attrs": { "level": level },
        "content": [{ "type": "text", "text": text }]
    })
}

fn tpl_bullet(text: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "bulletList",
        "content": [{
            "type": "listItem",
            "content": [tpl_paragraph(text)]
        }]
    })
}

fn tpl_task(text: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "taskList",
        "content": [{
            "type": "taskItem",
            "attrs": { "checked": false },
            "content": [tpl_paragraph(text)]
        }]
    })
}

fn auto_lock_label(minutes: i64) -> &'static str {
    match minutes {
        0 => "Off",
        1 => "1 min",
        15 => "15 min",
        30 => "30 min",
        _ => "5 min",
    }
}

/// Device name advertised over mDNS; the host name when available.
fn desktop_device_name() -> String {
    let raw = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| "Enclave Desktop".to_owned());
    let name: String = raw.trim().chars().take(40).collect();
    if name.is_empty() {
        "Enclave Desktop".to_owned()
    } else {
        name
    }
}

fn format_epoch_ms(ms: u64) -> String {
    jiff::Timestamp::from_millisecond(ms as i64)
        .ok()
        .map(|time| {
            time.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| "just now".to_owned())
}

/// Draw one live note: the favourite star, the title, and a context menu with
/// the archive and move actions. Returns an intent for the caller to apply.
fn clip_text(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn section_label(ui: &mut egui::Ui, title: &str, count: Option<usize>) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(title.to_uppercase())
                .size(10.0)
                .color(ui.faint()),
        );
        if let Some(count) = count {
            ui.label(
                egui::RichText::new(count.to_string())
                    .size(10.0)
                    .color(ui.faint()),
            );
        }
    });
    ui.add_space(2.0);
}

fn nav_row(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), ui.spacing().interact_size.y + 4.0),
        egui::Sense::click(),
    );
    let fill = if active {
        ui.accent().gamma_multiply(0.14)
    } else if response.hovered() {
        ui.surface_variant()
    } else {
        egui::Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(8), fill);
    ui.painter().text(
        rect.left_center() + egui::vec2(10.0, 0.0),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::new(13.5, crate::brand::medium()),
        if active { ui.paper() } else { ui.muted() },
    );
    response
}

fn sidebar_note_row(
    ui: &mut egui::Ui,
    note: &NoteSummary,
    folders: &[FolderSummary],
    selected: bool,
    salt: &'static str,
) -> Option<HomeIntent> {
    let mut intent = None;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), ui.spacing().interact_size.y + 1.0),
        egui::Sense::click(),
    );
    let hovered = response.hovered();
    let fill = if selected {
        ui.accent().gamma_multiply(0.14)
    } else if hovered {
        ui.surface_variant()
    } else {
        egui::Color32::TRANSPARENT
    };
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(8), fill);
    let mono = crate::brand::is_monochrome(ui.ctx());
    let custom_icon = !mono && note.emoji.as_deref().is_some_and(is_custom_icon);
    let icon_painted = if custom_icon {
        if let Some(image) = note
            .emoji
            .as_deref()
            .and_then(|icon| page_icon_image(icon, 14.0))
        {
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(rect.left() + 17.0, rect.center().y),
                egui::vec2(14.0, 14.0),
            );
            image.paint_at(ui, icon_rect);
            true
        } else {
            false
        }
    } else {
        false
    };
    if !icon_painted {
        let leading = if mono || custom_icon {
            if note.is_favorite { "★" } else { "▤" }.to_owned()
        } else {
            note.emoji
                .clone()
                .unwrap_or_else(|| if note.is_favorite { "★" } else { "▤" }.to_owned())
        };
        painter.text(
            egui::pos2(rect.left() + 10.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            leading,
            egui::FontId::new(12.0, crate::brand::medium()),
            if note.is_favorite {
                ui.warning()
            } else if selected {
                ui.accent()
            } else {
                ui.faint()
            },
        );
    }
    let max_chars = (((rect.width() - 64.0) / 6.7).max(6.0)) as usize;
    painter.text(
        egui::pos2(rect.left() + 28.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        clip_text(&note.title, max_chars),
        egui::FontId::new(13.0, crate::brand::medium()),
        if selected || hovered {
            ui.paper()
        } else {
            ui.muted()
        },
    );
    let star_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - 13.0, rect.center().y),
        egui::vec2(22.0, 22.0),
    );
    let star_response = ui.interact(
        star_rect,
        ui.make_persistent_id(("sidebar-star", salt, note.id.clone())),
        egui::Sense::click(),
    );
    if star_response.hovered() {
        ui.painter()
            .rect_filled(star_rect, egui::CornerRadius::same(6), ui.surface_variant());
    }
    ui.painter().text(
        star_rect.center(),
        egui::Align2::CENTER_CENTER,
        if note.is_favorite { "★" } else { "☆" },
        egui::FontId::new(12.0, crate::brand::medium()),
        if note.is_favorite {
            ui.warning()
        } else {
            ui.faint()
        },
    );
    if star_response.clicked() {
        intent = Some(HomeIntent::ToggleFavorite(note.id.clone()));
    } else if response.clicked() {
        intent = Some(HomeIntent::Select(note.id.clone()));
    }
    response.context_menu(|ui| note_menu(ui, note, folders, &mut intent));
    intent
}

fn sidebar_folder_row(
    ui: &mut egui::Ui,
    folder: &FolderSummary,
    count: usize,
    active: bool,
    depth: usize,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
        egui::Sense::click(),
    );
    let fill = if active {
        ui.accent().gamma_multiply(0.14)
    } else if response.hovered() {
        ui.surface_variant()
    } else {
        egui::Color32::TRANSPARENT
    };
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(8), fill);
    let indent = depth as f32 * 12.0;
    painter.text(
        egui::pos2(rect.left() + 10.0 + indent, rect.center().y),
        egui::Align2::LEFT_CENTER,
        if active { "▾" } else { "▸" },
        egui::FontId::new(11.0, crate::brand::medium()),
        ui.faint(),
    );
    let max_chars = (((rect.width() - 70.0 - indent) / 6.7).max(6.0)) as usize;
    painter.text(
        egui::pos2(rect.left() + 26.0 + indent, rect.center().y),
        egui::Align2::LEFT_CENTER,
        clip_text(&folder.name, max_chars),
        egui::FontId::new(13.0, crate::brand::medium()),
        ui.muted(),
    );
    painter.text(
        egui::pos2(rect.right() - 10.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        count.to_string(),
        egui::FontId::new(10.5, crate::brand::medium()),
        ui.faint(),
    );
    response
}

/// Depth-first folder ordering (name-sorted per level) with indentation depth.
/// Unknown parents are treated as roots and cycles are guarded by `seen`.
fn folder_tree_order(folders: &[FolderSummary]) -> Vec<(usize, usize)> {
    use std::collections::{HashMap, HashSet};
    let ids: HashSet<&str> = folders.iter().map(|folder| folder.id.as_str()).collect();
    let mut children: HashMap<Option<&str>, Vec<usize>> = HashMap::new();
    for (index, folder) in folders.iter().enumerate() {
        let parent = folder
            .parent_id
            .as_deref()
            .filter(|parent_id| ids.contains(parent_id));
        children.entry(parent).or_default().push(index);
    }
    for entries in children.values_mut() {
        entries.sort_by(|a, b| {
            folders[*a]
                .name
                .to_lowercase()
                .cmp(&folders[*b].name.to_lowercase())
                .then_with(|| folders[*a].name.cmp(&folders[*b].name))
        });
    }
    fn walk(
        parent: Option<&str>,
        depth: usize,
        folders: &[FolderSummary],
        children: &HashMap<Option<&str>, Vec<usize>>,
        seen: &mut HashSet<usize>,
        out: &mut Vec<(usize, usize)>,
    ) {
        let Some(entries) = children.get(&parent) else {
            return;
        };
        for &index in entries {
            if !seen.insert(index) {
                continue;
            }
            out.push((index, depth));
            walk(
                Some(folders[index].id.as_str()),
                depth + 1,
                folders,
                children,
                seen,
                out,
            );
        }
    }
    let mut out = Vec::with_capacity(folders.len());
    let mut seen = HashSet::new();
    walk(None, 0, folders, &children, &mut seen, &mut out);
    for index in 0..folders.len() {
        if seen.insert(index) {
            out.push((index, 0));
            walk(
                Some(folders[index].id.as_str()),
                1,
                folders,
                &children,
                &mut seen,
                &mut out,
            );
        }
    }
    out
}

/// All descendants of `root_id`, used to keep folder moves cycle-free in the menu.
fn folder_descendants(
    folders: &[FolderSummary],
    root_id: &str,
) -> std::collections::HashSet<String> {
    let mut blocked = std::collections::HashSet::new();
    blocked.insert(root_id.to_owned());
    loop {
        let mut changed = false;
        for folder in folders {
            if let Some(parent) = &folder.parent_id {
                if blocked.contains(parent) && blocked.insert(folder.id.clone()) {
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    blocked
}

/// Slash-joined path from the top-level ancestor down to `id`.
fn folder_path(folders: &[FolderSummary], id: &str) -> String {
    let mut parts = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut cursor = Some(id.to_owned());
    while let Some(current) = cursor {
        if !seen.insert(current.clone()) {
            break;
        }
        let Some(folder) = folders.iter().find(|folder| folder.id == current) else {
            break;
        };
        parts.push(folder.name.clone());
        cursor = folder.parent_id.clone();
    }
    parts.reverse();
    if parts.is_empty() {
        "Folder".to_owned()
    } else {
        parts.join(" / ")
    }
}

fn tag_row(ui: &mut egui::Ui, name: &str, count: usize, active: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(
            ui.available_width(),
            (ui.spacing().interact_size.y - 2.0).max(20.0),
        ),
        egui::Sense::click(),
    );
    let fill = if active {
        ui.accent().gamma_multiply(0.14)
    } else if response.hovered() {
        ui.surface_variant()
    } else {
        egui::Color32::TRANSPARENT
    };
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(6), fill);
    painter.text(
        egui::pos2(rect.left() + 9.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        "#",
        egui::FontId::new(12.0, crate::brand::semibold()),
        ui.accent(),
    );
    painter.text(
        egui::pos2(rect.left() + 20.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        clip_text(name, ((rect.width() - 60.0) / 6.7).max(4.0) as usize),
        egui::FontId::new(12.5, crate::brand::medium()),
        ui.muted(),
    );
    painter.text(
        egui::pos2(rect.right() - 9.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        count.to_string(),
        egui::FontId::new(10.5, crate::brand::medium()),
        ui.faint(),
    );
    response
}

fn quick_button(ui: &mut egui::Ui, label: &str, primary: bool, width: f32) -> bool {
    let fill = if primary { ui.accent() } else { ui.surface() };
    let color = if primary { ui.on_accent() } else { ui.paper() };
    let stroke = if primary {
        egui::Stroke::NONE
    } else {
        egui::Stroke::new(1.0, ui.outline())
    };
    ui.add_sized(
        [width, 38.0],
        egui::Button::new(egui::RichText::new(label).size(13.0).color(color))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(ui_corner(ui, 8)),
    )
    .clicked()
}

fn home_actions_row(ui: &mut egui::Ui, intents: &mut Vec<HomeIntent>) {
    let width = ((ui.available_width() - 8.0) / 2.0).max(120.0);
    ui.horizontal(|ui| {
        if quick_button(ui, "Today's Journal", false, width) {
            intents.push(HomeIntent::Journal);
        }
        ui.add_space(4.0);
        if quick_button(ui, "New Page", true, width) {
            intents.push(HomeIntent::NewNote);
        }
    });
}

fn home_empty_ui(ui: &mut egui::Ui) {
    egui::Frame::new()
        .fill(ui.surface())
        .stroke(egui::Stroke::new(1.0, ui.outline_strong()))
        .corner_radius(ui_corner(ui, 14))
        .inner_margin(egui::Margin::symmetric(24, 26))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                crate::brand::mark(ui, 40.0);
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("Welcome to Enclave")
                        .size(19.0)
                        .family(crate::brand::semibold()),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Create your first page or start today's journal. Everything is encrypted and stored locally.",
                    )
                    .size(13.0)
                    .color(ui.muted()),
                );
                ui.add_space(16.0);
                for tip in [
                    "Ctrl/Cmd+K   Command palette & search",
                    "Ctrl/Cmd+N   New page",
                    "Ctrl/Cmd+F   Find & replace in page",
                    "Ctrl/Cmd+S   Save now",
                ] {
                    ui.label(
                        egui::RichText::new(tip)
                            .size(12.0)
                            .color(ui.faint()),
                    );
                }
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn home_main_ui(
    ui: &mut egui::Ui,
    notes: &[&NoteSummary],
    folders: &[FolderSummary],
    layout: NoteLayout,
    selected: Option<&str>,
    show_all: bool,
    active_folder: Option<&String>,
    active_tag: Option<&String>,
    intents: &mut Vec<HomeIntent>,
) {
    let title = if let Some(folder) = active_folder {
        folders
            .iter()
            .find(|candidate| &candidate.id == folder)
            .map(|folder| folder.name.clone())
            .unwrap_or_else(|| "Folder".to_owned())
    } else if let Some(tag) = active_tag {
        format!("#{tag}")
    } else {
        "Recent pages".to_owned()
    };
    section_label(ui, &title, Some(notes.len()));
    if notes.is_empty() {
        home_empty_ui(ui);
        return;
    }
    let shown = if show_all {
        notes.len()
    } else {
        notes.len().min(12)
    };
    note_entries(ui, &notes[..shown], folders, layout, selected, intents);
    if shown < notes.len() && ui.link(format!("Show all {} pages", notes.len())).clicked() {
        intents.push(HomeIntent::ShowAll);
    }
}

fn home_rail_ui(
    ui: &mut egui::Ui,
    favorites: &[&NoteSummary],
    folders: &[FolderSummary],
    intents: &mut Vec<HomeIntent>,
) {
    section_label(ui, "Quick actions", None);
    let width = ui.available_width();
    if quick_button(ui, "Today's Journal", false, width) {
        intents.push(HomeIntent::Journal);
    }
    ui.add_space(4.0);
    if quick_button(ui, "New Page", true, width) {
        intents.push(HomeIntent::NewNote);
    }
    ui.add_space(14.0);
    section_label(ui, "Favorites", Some(favorites.len()));
    if favorites.is_empty() {
        ui.label(
            egui::RichText::new("Star a page to keep it here.")
                .size(11.5)
                .color(ui.faint()),
        );
    }
    for note in favorites.iter().take(10) {
        if let Some(intent) = sidebar_note_row(ui, note, folders, false, "rail") {
            intents.push(intent);
        }
    }
}

const CODE_LANGUAGES: [&str; 19] = [
    "plaintext",
    "rust",
    "python",
    "javascript",
    "typescript",
    "json",
    "bash",
    "sql",
    "go",
    "java",
    "kotlin",
    "c",
    "cpp",
    "csharp",
    "html",
    "css",
    "yaml",
    "markdown",
    "toml",
];

/// Searchable page-emoji catalog: (emoji, space-separated keywords). The
/// retired app's sixteen presets come first so an empty search shows them.
const EMOJI_CATALOG: &[(&str, &str)] = &[
    ("📄", "page document note file"),
    ("📝", "memo writing note edit"),
    ("✅", "check done task complete"),
    ("💡", "idea light bulb tip insight"),
    ("🎯", "target goal focus aim"),
    ("📚", "books reading study library"),
    ("🧠", "brain think smart idea"),
    ("🔥", "fire hot streak trending"),
    ("⭐", "star favorite important"),
    ("📌", "pin pinned keep"),
    ("🗂", "files folder organize archive"),
    ("🧭", "compass travel plan direction"),
    ("☀", "sun morning weather light"),
    ("🌱", "plant grow nature seed"),
    ("🎨", "palette art design paint"),
    ("🔒", "lock private secure security"),
    ("📁", "folder directory"),
    ("📂", "folder open"),
    ("📅", "calendar date schedule"),
    ("🗓", "calendar plan schedule"),
    ("⏰", "alarm clock time reminder"),
    ("⏳", "hourglass wait pending"),
    ("🕐", "clock time hour"),
    ("🏠", "home house"),
    ("🏢", "office work building"),
    ("💼", "briefcase work job"),
    ("💻", "laptop computer code dev"),
    ("⌨", "keyboard code typing"),
    ("📱", "phone mobile device"),
    ("📷", "camera photo picture"),
    ("🎥", "video movie film camera"),
    ("🎬", "clapper film movie"),
    ("🎵", "music note audio song"),
    ("🎧", "headphones audio music"),
    ("🎤", "microphone podcast voice"),
    ("📖", "book read open"),
    ("📓", "notebook journal notes"),
    ("📒", "ledger notes bookkeeping"),
    ("📕", "book closed reading"),
    ("✏", "pencil write edit draft"),
    ("🖊", "pen write sign"),
    ("📏", "ruler measure length"),
    ("📐", "triangle math geometry"),
    ("🔍", "search magnify find"),
    ("🔗", "link chain url"),
    ("🧩", "puzzle piece integration"),
    ("⚙", "gear settings config"),
    ("🛠", "tools build fix"),
    ("🔧", "wrench fix tool"),
    ("🧪", "test experiment lab"),
    ("🔬", "microscope research science"),
    ("🧬", "dna science biology"),
    ("🚀", "rocket launch ship release"),
    ("✈", "plane travel flight trip"),
    ("🚗", "car drive trip"),
    ("🚲", "bike cycle ride"),
    ("🗺", "map travel route"),
    ("🏔", "mountain travel hike"),
    ("🌍", "globe world earth"),
    ("🌙", "moon night sleep"),
    ("☁", "cloud weather sky"),
    ("🌧", "rain weather"),
    ("❄", "snow winter cold"),
    ("🌸", "flower spring blossom"),
    ("🌻", "sunflower summer"),
    ("🍀", "clover luck"),
    ("🍎", "apple food fruit"),
    ("☕", "coffee cafe drink"),
    ("🍵", "tea drink"),
    ("🍕", "pizza food lunch"),
    ("🍰", "cake dessert birthday"),
    ("💰", "money finance budget"),
    ("💳", "card payment credit"),
    ("📈", "chart up growth increase"),
    ("📉", "chart down decline"),
    ("📊", "chart stats bar report"),
    ("🧾", "receipt invoice bill"),
    ("🛒", "cart shop buy"),
    ("🎁", "gift present reward"),
    ("🎉", "party celebrate tada"),
    ("🏆", "trophy win award"),
    ("🥇", "medal first gold"),
    ("💬", "chat comment message"),
    ("📣", "announce megaphone"),
    ("📮", "mail postbox"),
    ("✉", "email mail letter"),
    ("📥", "inbox received"),
    ("📤", "outbox sent"),
    ("🔔", "bell notification alert"),
    ("🔕", "bell mute silent"),
    ("🔐", "key lock security encrypted"),
    ("🔑", "key access password"),
    ("🛡", "shield security protect"),
    ("⚖", "scales legal balance"),
    ("👥", "people team group users"),
    ("👤", "person user profile"),
    ("🙋", "question person help"),
    ("👀", "eyes watch review"),
    ("👍", "thumbs up like approve"),
    ("👎", "thumbs down dislike"),
    ("❤", "heart love favorite"),
    ("💙", "blue heart"),
    ("🧡", "orange heart"),
    ("💚", "green heart"),
    ("💜", "purple heart"),
    ("✨", "sparkles magic special"),
    ("🔴", "red circle"),
    ("🟢", "green circle"),
    ("🔵", "blue circle"),
    ("🟡", "yellow circle"),
    ("⚪", "white circle"),
    ("⚫", "black circle"),
    ("🧭", "compass explore"),
    ("📎", "paperclip attachment clip"),
    ("🔖", "bookmark tag"),
    ("🏷", "label tag price"),
    ("🧹", "broom clean sweep"),
    ("🗑", "trash delete bin"),
    ("♻", "recycle reuse"),
    ("⚡", "lightning fast energy"),
    ("❓", "question help unknown"),
    ("❗", "exclamation important warning"),
    ("⚠", "warning caution"),
    ("🛑", "stop halt"),
    ("🔮", "crystal ball future idea"),
    ("🧭", "compass navigation"),
];

/// Filter the emoji catalog by keywords or an exact emoji, case-insensitively.
fn filter_emojis(query: &str, limit: usize) -> Vec<&'static str> {
    let trimmed = query.trim();
    let needle = trimmed.to_lowercase();
    let mut out: Vec<&'static str> = Vec::new();
    for (emoji, keywords) in EMOJI_CATALOG {
        if out.contains(emoji) {
            continue;
        }
        if needle.is_empty() || *emoji == trimmed || keywords.to_lowercase().contains(&needle) {
            out.push(emoji);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

const COVERS: [(&str, egui::Color32, egui::Color32); 6] = [
    (
        "grad-0",
        egui::Color32::from_rgb(0x7C, 0x6F, 0xF0),
        egui::Color32::from_rgb(0x4F, 0xC3, 0xF7),
    ),
    (
        "grad-1",
        egui::Color32::from_rgb(0xF0, 0xA4, 0x5C),
        egui::Color32::from_rgb(0xF0, 0x60, 0x8C),
    ),
    (
        "grad-2",
        egui::Color32::from_rgb(0x57, 0xD3, 0xA3),
        egui::Color32::from_rgb(0x2F, 0x9E, 0x77),
    ),
    (
        "grad-3",
        egui::Color32::from_rgb(0x8B, 0x5C, 0xF6),
        egui::Color32::from_rgb(0xEC, 0x48, 0x99),
    ),
    (
        "grad-4",
        egui::Color32::from_rgb(0xF5, 0x9E, 0x0B),
        egui::Color32::from_rgb(0xEF, 0x44, 0x44),
    ),
    (
        "grad-5",
        egui::Color32::from_rgb(0x3B, 0x82, 0xF6),
        egui::Color32::from_rgb(0x06, 0xB6, 0xD4),
    ),
];

fn cover_colors(id: &str) -> Option<(egui::Color32, egui::Color32)> {
    COVERS
        .iter()
        .find(|(cover, _, _)| *cover == id)
        .map(|(_, start, end)| (*start, *end))
}

fn paint_gradient(
    painter: &egui::Painter,
    rect: egui::Rect,
    start: egui::Color32,
    end: egui::Color32,
) {
    let mut mesh = egui::epaint::Mesh::default();
    let vertex = |pos: egui::Pos2, color: egui::Color32| egui::epaint::Vertex {
        pos,
        uv: egui::epaint::WHITE_UV,
        color,
    };
    mesh.vertices = vec![
        vertex(rect.left_top(), start),
        vertex(rect.right_top(), end),
        vertex(rect.left_bottom(), start),
        vertex(rect.right_bottom(), end),
    ];
    mesh.indices = vec![0, 1, 2, 2, 1, 3];
    painter.add(egui::Shape::mesh(mesh));
}

fn time_ago(iso: &str) -> String {
    let Ok(parsed) = iso.parse::<jiff::Timestamp>() else {
        return String::new();
    };
    let seconds = (jiff::Timestamp::now().as_second() - parsed.as_second()).max(0);
    if seconds < 60 {
        "just now".to_owned()
    } else if seconds < 3600 {
        format!("{}m ago", seconds / 60)
    } else if seconds < 86_400 {
        format!("{}h ago", seconds / 3600)
    } else if seconds < 7 * 86_400 {
        format!("{}d ago", seconds / 86_400)
    } else {
        parsed
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .strftime("%d %b")
            .to_string()
    }
}

/// The old desktop home row: page icon, title, relative time and a chevron,
/// inside a single bordered panel.
fn home_list_row(
    ui: &mut egui::Ui,
    note: &NoteSummary,
    folders: &[FolderSummary],
    selected: bool,
    last: bool,
) -> Option<HomeIntent> {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), ui.spacing().interact_size.y + 14.0),
        egui::Sense::click(),
    );
    let hovered = response.hovered();
    if selected || hovered {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(6),
            if selected {
                ui.accent().gamma_multiply(0.12)
            } else {
                ui.surface_variant()
            },
        );
    }
    let painter = ui.painter();
    painter.text(
        egui::pos2(rect.left() + 12.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        if note.is_favorite { "★" } else { "▤" },
        egui::FontId::new(13.0, crate::brand::medium()),
        if note.is_favorite {
            ui.warning()
        } else {
            ui.faint()
        },
    );
    let max_chars = (((rect.width() - 170.0) / 6.8).max(8.0)) as usize;
    painter.text(
        egui::pos2(rect.left() + 32.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        clip_text(&note.title, max_chars),
        egui::FontId::new(13.5, crate::brand::medium()),
        ui.paper(),
    );
    painter.text(
        egui::pos2(rect.right() - 28.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        time_ago(&note.updated_at),
        egui::FontId::new(11.5, crate::brand::medium()),
        ui.faint(),
    );
    painter.text(
        egui::pos2(rect.right() - 10.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        "›",
        egui::FontId::new(14.0, crate::brand::medium()),
        ui.faint(),
    );
    if !last {
        painter.hline(
            (rect.left() + 12.0)..=(rect.right() - 12.0),
            rect.bottom() - 0.5,
            egui::Stroke::new(1.0, ui.outline()),
        );
    }
    if response.clicked() {
        return Some(HomeIntent::Select(note.id.clone()));
    }
    let mut intent = None;
    response.context_menu(|ui| note_menu(ui, note, folders, &mut intent));
    intent
}

/// A richer card used by the Cards and Gallery layouts.
fn note_card(
    ui: &mut egui::Ui,
    note: &NoteSummary,
    folders: &[FolderSummary],
    selected: bool,
) -> Option<HomeIntent> {
    let mut intent = None;
    let stroke = if selected { ui.accent() } else { ui.outline() };
    let fill = if selected {
        ui.accent().gamma_multiply(0.14)
    } else {
        ui.surface_variant()
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, stroke))
        .corner_radius(ui_corner(ui, 10))
        .inner_margin(egui::Margin::symmetric(11, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let star = if note.is_favorite { "★" } else { "☆" };
                let star_button = ui.add(egui::Button::new(star).frame(false)).on_hover_text(
                    if note.is_favorite {
                        "Remove from favorites"
                    } else {
                        "Add to favorites"
                    },
                );
                star_button.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::CheckBox,
                        true,
                        note.is_favorite,
                        format!("Favorite: {}", note.title),
                    )
                });
                if star_button.clicked() {
                    intent = Some(HomeIntent::ToggleFavorite(note.id.clone()));
                }
                let mono = crate::brand::is_monochrome(ui.ctx());
                let custom_icon = !mono && note.emoji.as_deref().is_some_and(is_custom_icon);
                if custom_icon {
                    if let Some(image) = note
                        .emoji
                        .as_deref()
                        .and_then(|icon| page_icon_image(icon, 15.0))
                    {
                        ui.add(image);
                    }
                }
                let label = if mono {
                    note.title.clone()
                } else {
                    match &note.emoji {
                        Some(emoji) if !is_custom_icon(emoji) => {
                            format!("{emoji}  {}", note.title)
                        }
                        _ => note.title.clone(),
                    }
                };
                let title = ui.add(
                    egui::Label::new(egui::RichText::new(label).strong())
                        .truncate()
                        .sense(egui::Sense::click()),
                );
                if title.clicked() {
                    intent = Some(HomeIntent::Select(note.id.clone()));
                }
                title.context_menu(|ui| note_menu(ui, note, folders, &mut intent));
            });
            if !note.preview.is_empty() {
                ui.add(
                    egui::Label::new(egui::RichText::new(&note.preview).small().color(ui.muted()))
                        .truncate(),
                );
            }
            if !note.tags.is_empty() {
                let tags = note
                    .tags
                    .iter()
                    .map(|tag| format!("#{tag}"))
                    .collect::<Vec<_>>()
                    .join("  ");
                ui.label(egui::RichText::new(tags).small().color(ui.accent()));
            }
        });
    intent
}

/// A visually distinct tile for the Gallery layout: a leading emoji/initial
/// badge, title, preview and tags in one readable column.
fn note_tile(
    ui: &mut egui::Ui,
    note: &NoteSummary,
    folders: &[FolderSummary],
    selected: bool,
) -> Option<HomeIntent> {
    let mut intent = None;
    let stroke = if selected { ui.accent() } else { ui.outline() };
    let fill = if selected {
        ui.accent().gamma_multiply(0.14)
    } else {
        ui.surface_variant()
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, stroke))
        .corner_radius(ui_corner(ui, 10))
        .inner_margin(egui::Margin::symmetric(10, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let mono = crate::brand::is_monochrome(ui.ctx());
                let custom_icon = !mono && note.emoji.as_deref().is_some_and(is_custom_icon);
                let badge = if mono || custom_icon {
                    note.title
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_else(|| "▤".to_owned())
                } else {
                    note.emoji
                        .clone()
                        .or_else(|| {
                            note.title
                                .chars()
                                .next()
                                .map(|c| c.to_uppercase().to_string())
                        })
                        .unwrap_or_else(|| "?".to_owned())
                };
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::hover());
                ui.painter().rect_filled(
                    rect,
                    egui::CornerRadius::same(9),
                    ui.accent().gamma_multiply(0.20),
                );
                let custom_image = if custom_icon {
                    note.emoji
                        .as_deref()
                        .and_then(|icon| page_icon_image(icon, 26.0))
                } else {
                    None
                };
                if let Some(image) = custom_image {
                    image.paint_at(
                        ui,
                        egui::Rect::from_center_size(rect.center(), egui::vec2(26.0, 26.0)),
                    );
                } else {
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        badge,
                        egui::FontId::new(16.0, crate::brand::semibold()),
                        ui.accent(),
                    );
                }
                let width = ui.available_width();
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.horizontal(|ui| {
                        let star = if note.is_favorite { "★" } else { "☆" };
                        let star_button = ui
                            .add(egui::Button::new(star).frame(false))
                            .on_hover_text(if note.is_favorite {
                                "Remove from favorites"
                            } else {
                                "Add to favorites"
                            });
                        star_button.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::CheckBox,
                                true,
                                note.is_favorite,
                                format!("Favorite: {}", note.title),
                            )
                        });
                        if star_button.clicked() {
                            intent = Some(HomeIntent::ToggleFavorite(note.id.clone()));
                        }
                        let title = ui.add(
                            egui::Label::new(egui::RichText::new(&note.title).strong())
                                .truncate()
                                .sense(egui::Sense::click()),
                        );
                        if title.clicked() {
                            intent = Some(HomeIntent::Select(note.id.clone()));
                        }
                        title.context_menu(|ui| note_menu(ui, note, folders, &mut intent));
                    });
                    if !note.preview.is_empty() {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&note.preview).small().color(ui.muted()),
                            )
                            .truncate(),
                        );
                    }
                    if !note.tags.is_empty() {
                        let tags = note
                            .tags
                            .iter()
                            .map(|tag| format!("#{tag}"))
                            .collect::<Vec<_>>()
                            .join("  ");
                        ui.label(egui::RichText::new(tags).small().color(ui.accent()));
                    }
                });
            });
        });
    intent
}

fn note_menu(
    ui: &mut egui::Ui,
    note: &NoteSummary,
    folders: &[FolderSummary],
    intent: &mut Option<HomeIntent>,
) {
    let favorite_label = if note.is_favorite {
        "Remove favorite"
    } else {
        "Add favorite"
    };
    if ui.button(favorite_label).clicked() {
        *intent = Some(HomeIntent::ToggleFavorite(note.id.clone()));
    }
    if ui.button("Archive").clicked() {
        *intent = Some(HomeIntent::Archive(note.id.clone()));
    }
    if ui.button("Tags…").clicked() {
        *intent = Some(HomeIntent::EditTags(note.id.clone()));
    }
    ui.menu_button("Move to", |ui| {
        if note.folder_id.is_some() && ui.button("Root").clicked() {
            *intent = Some(HomeIntent::Move {
                id: note.id.clone(),
                folder_id: None,
            });
        }
        for folder in folders {
            if note.folder_id.as_deref() == Some(folder.id.as_str()) {
                continue;
            }
            if ui.button(folder_path(folders, &folder.id)).clicked() {
                *intent = Some(HomeIntent::Move {
                    id: note.id.clone(),
                    folder_id: Some(folder.id.clone()),
                });
            }
        }
    });
}

fn note_entries(
    ui: &mut egui::Ui,
    notes: &[&NoteSummary],
    folders: &[FolderSummary],
    layout: NoteLayout,
    selected: Option<&str>,
    intents: &mut Vec<HomeIntent>,
) {
    match layout {
        NoteLayout::List => {
            egui::Frame::new()
                .fill(ui.surface())
                .stroke(egui::Stroke::new(1.0, ui.outline()))
                .corner_radius(ui_corner(ui, 10))
                .inner_margin(egui::Margin::symmetric(2, 4))
                .show(ui, |ui| {
                    for (index, note) in notes.iter().enumerate() {
                        let is_selected = selected == Some(note.id.as_str());
                        if let Some(intent) =
                            home_list_row(ui, note, folders, is_selected, index + 1 == notes.len())
                        {
                            intents.push(intent);
                        }
                    }
                });
        }
        NoteLayout::Cards => {
            for note in notes {
                let is_selected = selected == Some(note.id.as_str());
                if let Some(intent) = note_card(ui, note, folders, is_selected) {
                    intents.push(intent);
                }
                ui.add_space(6.0);
            }
        }
        NoteLayout::Gallery => {
            for note in notes {
                let is_selected = selected == Some(note.id.as_str());
                if let Some(intent) = note_tile(ui, note, folders, is_selected) {
                    intents.push(intent);
                }
                ui.add_space(6.0);
            }
        }
        NoteLayout::Icons => {
            for chunk in notes.chunks(3) {
                ui.columns(3, |columns| {
                    for (index, note) in chunk.iter().enumerate() {
                        let is_selected = selected == Some(note.id.as_str());
                        if let Some(intent) =
                            note_icon_tile(&mut columns[index], note, folders, is_selected)
                        {
                            intents.push(intent);
                        }
                    }
                });
                ui.add_space(8.0);
            }
        }
    }
}

fn note_icon_tile(
    ui: &mut egui::Ui,
    note: &NoteSummary,
    folders: &[FolderSummary],
    selected: bool,
) -> Option<HomeIntent> {
    let mut intent = None;
    let stroke = if selected { ui.accent() } else { ui.outline() };
    let fill = if selected {
        ui.accent().gamma_multiply(0.12)
    } else {
        ui.surface_variant()
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, stroke))
        .corner_radius(ui_corner(ui, 10))
        .inner_margin(egui::Margin::symmetric(8, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                let mono = crate::brand::is_monochrome(ui.ctx());
                let custom_icon = !mono && note.emoji.as_deref().is_some_and(is_custom_icon);
                let badge = if mono || custom_icon {
                    note.title
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_else(|| "▤".to_owned())
                } else {
                    note.emoji
                        .clone()
                        .or_else(|| {
                            note.title
                                .chars()
                                .next()
                                .map(|c| c.to_uppercase().to_string())
                        })
                        .unwrap_or_else(|| "▤".to_owned())
                };
                if custom_icon {
                    if let Some(image) = note
                        .emoji
                        .as_deref()
                        .and_then(|icon| page_icon_image(icon, 28.0))
                    {
                        ui.add(image);
                    } else {
                        ui.label(egui::RichText::new(badge).size(24.0));
                    }
                } else {
                    ui.label(egui::RichText::new(badge).size(24.0));
                }
                let title = ui.add(
                    egui::Label::new(
                        egui::RichText::new(&note.title)
                            .size(11.0)
                            .color(ui.paper()),
                    )
                    .truncate()
                    .sense(egui::Sense::click()),
                );
                if title.clicked() {
                    intent = Some(HomeIntent::Select(note.id.clone()));
                }
                title.context_menu(|ui| note_menu(ui, note, folders, &mut intent));
            });
        });
    intent
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct WhiteboardElement {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    #[serde(default)]
    text: String,
    /// Preserve element attributes this shell does not understand yet
    /// (`parentId`, `docId`, future fields) so saving an older whiteboard
    /// never drops another client's data.
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct WhiteboardDoc {
    #[serde(default)]
    elements: Vec<WhiteboardElement>,
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone)]
struct GraphNode {
    id: String,
    title: String,
    x: f32,
    y: f32,
    degree: usize,
}

/// Deterministic Fruchterman-Reingold layout in document space. Kept in the
/// UI so a reload never changes the shape unless the links changed.
fn layout_graph(nodes: &mut [GraphNode], edges: &[(usize, usize)]) {
    let count = nodes.len();
    if count == 0 {
        return;
    }
    if count == 1 {
        nodes[0].x = 0.0;
        nodes[0].y = 0.0;
        return;
    }
    let radius = (count as f32).sqrt() * 140.0;
    for (index, node) in nodes.iter_mut().enumerate() {
        let angle = std::f32::consts::TAU * index as f32 / count as f32;
        node.x = angle.cos() * radius;
        node.y = angle.sin() * radius;
    }
    let k = ((radius * radius * 4.0) / count as f32).sqrt().max(110.0);
    let iterations = if count <= 60 {
        140
    } else if count <= 100 {
        80
    } else {
        40
    };
    let mut temperature = radius.max(120.0) * 0.6;
    for _ in 0..iterations {
        let mut forces = vec![(0.0f32, 0.0f32); count];
        for left in 0..count {
            for right in (left + 1)..count {
                let dx = nodes[right].x - nodes[left].x;
                let dy = nodes[right].y - nodes[left].y;
                let distance = (dx * dx + dy * dy).sqrt().max(1.0);
                let repulsion = k * k / distance;
                let (ux, uy) = (dx / distance, dy / distance);
                forces[left].0 -= ux * repulsion;
                forces[left].1 -= uy * repulsion;
                forces[right].0 += ux * repulsion;
                forces[right].1 += uy * repulsion;
            }
        }
        for &(source, target) in edges {
            if source >= count || target >= count || source == target {
                continue;
            }
            let dx = nodes[target].x - nodes[source].x;
            let dy = nodes[target].y - nodes[source].y;
            let distance = (dx * dx + dy * dy).sqrt().max(1.0);
            let attraction = distance * distance / k;
            let (ux, uy) = (dx / distance, dy / distance);
            forces[source].0 += ux * attraction;
            forces[source].1 += uy * attraction;
            forces[target].0 -= ux * attraction;
            forces[target].1 -= uy * attraction;
        }
        for (index, node) in nodes.iter_mut().enumerate() {
            forces[index].0 -= node.x * 0.02;
            forces[index].1 -= node.y * 0.02;
            let magnitude =
                (forces[index].0 * forces[index].0 + forces[index].1 * forces[index].1).sqrt();
            if magnitude > 1e-4 {
                let step = magnitude.min(temperature);
                node.x += forces[index].0 / magnitude * step;
                node.y += forces[index].1 / magnitude * step;
            }
            if !node.x.is_finite() {
                node.x = 0.0;
            }
            if !node.y.is_finite() {
                node.y = 0.0;
            }
        }
        temperature *= 0.94;
    }
}

#[derive(Clone, Copy)]
struct BlockDrag {
    source: usize,
    target: usize,
}

#[derive(Clone)]
enum BookmarkTarget {
    New { after: usize },
    Edit { path: NodePath },
    Split { path: NodePath },
}

struct DatabaseOptionsModal {
    path: NodePath,
    column_id: String,
    column_name: String,
    options: Vec<String>,
    new_option: String,
    split: bool,
    error: Option<String>,
}

struct DatabaseRelationModal {
    path: NodePath,
    row_index: usize,
    column_id: String,
    query: String,
    split: bool,
    error: Option<String>,
}

struct BookmarkModal {
    target: BookmarkTarget,
    url: String,
    title: String,
    error: Option<String>,
    focus: bool,
}

struct VideoModal {
    after: usize,
    url: String,
    title: String,
    error: Option<String>,
    focus: bool,
}

#[derive(Clone)]
enum PageEmbedTarget {
    New { after: usize },
    Edit { path: NodePath },
    Split { path: NodePath },
    Link { path: NodePath },
}

fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("empty image".to_owned());
    }
    if rgba.len() != width as usize * height as usize * 4 {
        return Err("image data does not match its dimensions".to_owned());
    }
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
        writer
            .write_image_data(rgba)
            .map_err(|error| error.to_string())?;
    }
    Ok(encoded)
}

fn rgb_image_to_png(width: usize, height: usize, rgb: &[u8]) -> Result<Vec<u8>, String> {
    if rgb.len() != width * height * 3 {
        return Err("image data does not match its dimensions".to_owned());
    }
    let mut rgba = Vec::with_capacity(width * height * 4);
    for pixel in rgb.as_chunks::<3>().0 {
        rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 0xff]);
    }
    encode_rgba_png(width as u32, height as u32, &rgba)
}

const MAX_EMBEDDED_IMAGE_BYTES: usize = 2 * 1024 * 1024;
const MAX_ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;

fn is_image_extension(extension: &str) -> bool {
    matches!(extension, "png" | "jpg" | "jpeg" | "gif" | "webp")
}

/// Sniff the raster image formats the desktop embeds in image blocks.
fn detect_embedded_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xFF\xD8\xFF") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

const MAX_PAGE_ICON_BYTES: usize = 512 * 1024;

fn is_custom_icon(icon: &str) -> bool {
    icon.starts_with("data:image/")
}

fn page_icon_image(icon: &str, size: f32) -> Option<egui::Image<'static>> {
    if !is_custom_icon(icon) {
        return None;
    }
    let bytes = decode_embedded_image(icon)?;
    let uri = embedded_image_uri(&bytes);
    Some(
        egui::Image::from_bytes(uri, bytes)
            .fit_to_exact_size(egui::vec2(size, size))
            .corner_radius(4),
    )
}

fn page_icon_data_uri(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > MAX_PAGE_ICON_BYTES {
        return Err("Icon images must be 512 KB or smaller.".to_owned());
    }
    let Some(mime) = detect_embedded_image_mime(bytes) else {
        return Err("Choose a PNG, JPEG, GIF or WebP image.".to_owned());
    };
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{mime};base64,{encoded}"))
}

fn read_page_icon_file(path: &Path) -> Result<String, String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".to_owned());
    let metadata =
        std::fs::metadata(path).map_err(|error| format!("Could not read {name}: {error}"))?;
    if !metadata.is_file() {
        return Err(format!("{name} is not a regular file"));
    }
    if metadata.len() > MAX_PAGE_ICON_BYTES as u64 {
        return Err(format!(
            "{name} is larger than 512 KB and cannot be used as an icon"
        ));
    }
    let bytes = std::fs::read(path).map_err(|error| format!("Could not read {name}: {error}"))?;
    page_icon_data_uri(&bytes)
}

fn decode_embedded_image(src: &str) -> Option<Vec<u8>> {
    let rest = src.strip_prefix("data:")?;
    let (meta, encoded) = rest.split_once(',')?;
    let mime = meta.strip_suffix(";base64")?;
    if !matches!(
        mime,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    ) {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    (detect_embedded_image_mime(&bytes) == Some(mime)).then_some(bytes)
}

fn embedded_image_uri(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    });
    format!("bytes://enclave-image-{}-{hash:016x}", bytes.len())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FilePickerPurpose {
    RestoreBackup,
    ImportMarkdown,
    InsertImage { after: usize },
    InsertAttachment { after: usize },
}

#[derive(Clone)]
struct PickerEntry {
    path: PathBuf,
    name: String,
    is_dir: bool,
}

struct FilePickerState {
    purpose: FilePickerPurpose,
    dir: PathBuf,
    path_input: String,
    entries: Vec<PickerEntry>,
    selected: Option<PathBuf>,
    error: Option<String>,
}

struct PageEmbedModal {
    target: PageEmbedTarget,
    query: String,
    focus: bool,
}

struct BlockInsertMenu {
    index: usize,
    pos: egui::Pos2,
    opened: Instant,
}

struct WhiteboardEdit {
    id: String,
    text: String,
}

struct WhiteboardExport {
    ticks: u8,
    requested: bool,
    filename: String,
    crop: Option<egui::Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResizeHandle {
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
    Start,
    End,
}

impl ResizeHandle {
    fn cursor(self) -> egui::CursorIcon {
        match self {
            ResizeHandle::North | ResizeHandle::South => egui::CursorIcon::ResizeVertical,
            ResizeHandle::East | ResizeHandle::West => egui::CursorIcon::ResizeHorizontal,
            ResizeHandle::NorthWest | ResizeHandle::SouthEast => egui::CursorIcon::ResizeNwSe,
            ResizeHandle::NorthEast | ResizeHandle::SouthWest => egui::CursorIcon::ResizeNeSw,
            ResizeHandle::Start | ResizeHandle::End => egui::CursorIcon::Crosshair,
        }
    }
}

enum WhiteboardDrag {
    Pan {
        last: egui::Pos2,
    },
    Element {
        id: String,
        last: egui::Pos2,
        captured: Vec<(String, f32, f32)>,
    },
    Resize {
        id: String,
        handle: ResizeHandle,
        origin: WhiteboardElement,
    },
    Create {
        id: String,
        kind: String,
        start: egui::Pos2,
    },
}

const WHITEBOARD_TOOLS: [(&str, &str); 9] = [
    ("select", "Select"),
    ("sticky", "Sticky"),
    ("rect", "Rectangle"),
    ("ellipse", "Ellipse"),
    ("arrow", "Arrow"),
    ("text", "Text"),
    ("frame", "Frame"),
    ("embed", "Page embed"),
    ("mm-node", "Mind map"),
];

fn whiteboard_tool_label(tool: &str) -> &str {
    WHITEBOARD_TOOLS
        .iter()
        .find(|(id, _)| *id == tool)
        .map(|(_, label)| *label)
        .unwrap_or("Select")
}

fn whiteboard_default_element(kind: &str) -> (f32, f32, &'static str) {
    match kind {
        "sticky" => (180.0, 120.0, "New note"),
        "rect" => (160.0, 100.0, ""),
        "ellipse" => (160.0, 100.0, ""),
        "arrow" => (100.0, 0.0, ""),
        "text" => (200.0, 30.0, ""),
        "frame" => (400.0, 240.0, "Frame"),
        "embed" => (220.0, 56.0, ""),
        "mm-node" => (140.0, 44.0, "Idea"),
        _ => (160.0, 100.0, ""),
    }
}

fn apply_whiteboard_create(
    kind: &str,
    start: egui::Pos2,
    current: egui::Pos2,
) -> (f32, f32, f32, f32) {
    if kind == "arrow" {
        return (start.x, start.y, current.x - start.x, current.y - start.y);
    }
    (
        start.x.min(current.x),
        start.y.min(current.y),
        (current.x - start.x).abs(),
        (current.y - start.y).abs(),
    )
}

fn whiteboard_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    format!("wb-{nanos}")
}

fn whiteboard_rect(
    element: &WhiteboardElement,
    origin: egui::Pos2,
    pan: egui::Vec2,
    zoom: f32,
) -> egui::Rect {
    egui::Rect::from_min_size(
        origin + pan + egui::vec2(element.x * zoom, element.y * zoom),
        egui::vec2(element.w * zoom, element.h * zoom),
    )
}

fn whiteboard_arrow_points(
    element: &WhiteboardElement,
    origin: egui::Pos2,
    pan: egui::Vec2,
    zoom: f32,
) -> (egui::Pos2, egui::Pos2) {
    let start = origin + pan + egui::vec2(element.x * zoom, element.y * zoom);
    let end = origin
        + pan
        + egui::vec2(
            (element.x + element.w) * zoom,
            (element.y + element.h) * zoom,
        );
    (start, end)
}

fn whiteboard_center_inside(element: &WhiteboardElement, frame: &WhiteboardElement) -> bool {
    let cx = element.x + element.w / 2.0;
    let cy = element.y + element.h / 2.0;
    cx >= frame.x && cx <= frame.x + frame.w && cy >= frame.y && cy <= frame.y + frame.h
}

fn whiteboard_distance_to_segment(point: egui::Pos2, start: egui::Pos2, end: egui::Pos2) -> f32 {
    let delta = end - start;
    let length_sq = delta.length_sq();
    if length_sq <= f32::EPSILON {
        return point.distance(start);
    }
    let t = ((point - start).dot(delta) / length_sq).clamp(0.0, 1.0);
    point.distance(start + delta * t)
}

fn whiteboard_hit(
    element: &WhiteboardElement,
    point: egui::Pos2,
    origin: egui::Pos2,
    pan: egui::Vec2,
    zoom: f32,
) -> bool {
    let rect = whiteboard_rect(element, origin, pan, zoom);
    match element.kind.as_str() {
        "arrow" => {
            let (start, end) = whiteboard_arrow_points(element, origin, pan, zoom);
            whiteboard_distance_to_segment(point, start, end) <= 9.0
        }
        "ellipse" => {
            let radius = rect.size() / 2.0;
            if radius.x <= 1.0 || radius.y <= 1.0 {
                return rect.contains(point);
            }
            let delta = (point - rect.center()) / radius;
            delta.x * delta.x + delta.y * delta.y <= 1.0
        }
        _ => rect.contains(point),
    }
}

fn whiteboard_handle_positions(
    element: &WhiteboardElement,
    origin: egui::Pos2,
    pan: egui::Vec2,
    zoom: f32,
) -> Vec<(ResizeHandle, egui::Pos2)> {
    let rect = whiteboard_rect(element, origin, pan, zoom);
    if element.kind == "arrow" {
        let (start, end) = whiteboard_arrow_points(element, origin, pan, zoom);
        return vec![(ResizeHandle::Start, start), (ResizeHandle::End, end)];
    }
    let center = rect.center();
    vec![
        (ResizeHandle::NorthWest, rect.left_top()),
        (ResizeHandle::North, egui::pos2(center.x, rect.top())),
        (ResizeHandle::NorthEast, rect.right_top()),
        (ResizeHandle::East, rect.right_center()),
        (ResizeHandle::SouthEast, rect.right_bottom()),
        (ResizeHandle::South, egui::pos2(center.x, rect.bottom())),
        (ResizeHandle::SouthWest, rect.left_bottom()),
        (ResizeHandle::West, rect.left_center()),
    ]
}

fn whiteboard_handle_at(
    element: &WhiteboardElement,
    point: egui::Pos2,
    origin: egui::Pos2,
    pan: egui::Vec2,
    zoom: f32,
) -> Option<ResizeHandle> {
    whiteboard_handle_positions(element, origin, pan, zoom)
        .into_iter()
        .filter(|(_, handle_point)| handle_point.distance(point) <= 9.0)
        .min_by(|left, right| left.1.distance(point).total_cmp(&right.1.distance(point)))
        .map(|(handle, _)| handle)
}

fn apply_whiteboard_resize(
    origin: &WhiteboardElement,
    handle: ResizeHandle,
    pointer: egui::Pos2,
) -> (f32, f32, f32, f32) {
    let left = origin.x;
    let top = origin.y;
    let right = origin.x + origin.w;
    let bottom = origin.y + origin.h;
    if origin.kind == "arrow" {
        return match handle {
            ResizeHandle::Start => (pointer.x, pointer.y, right - pointer.x, bottom - pointer.y),
            ResizeHandle::End => (left, top, pointer.x - left, pointer.y - top),
            _ => (left, top, origin.w, origin.h),
        };
    }
    const MIN: f32 = 24.0;
    let mut x = left;
    let mut y = top;
    let mut w = origin.w;
    let mut h = origin.h;
    if matches!(
        handle,
        ResizeHandle::NorthWest | ResizeHandle::West | ResizeHandle::SouthWest
    ) {
        x = pointer.x.min(right - MIN);
        w = right - x;
    } else if matches!(
        handle,
        ResizeHandle::NorthEast | ResizeHandle::East | ResizeHandle::SouthEast
    ) {
        w = (pointer.x - left).max(MIN);
    }
    if matches!(
        handle,
        ResizeHandle::NorthWest | ResizeHandle::North | ResizeHandle::NorthEast
    ) {
        y = pointer.y.min(bottom - MIN);
        h = bottom - y;
    } else if matches!(
        handle,
        ResizeHandle::SouthWest | ResizeHandle::South | ResizeHandle::SouthEast
    ) {
        h = (pointer.y - top).max(MIN);
    }
    (x, y, w, h)
}

fn paint_whiteboard_handles(
    ui: &egui::Ui,
    painter: &egui::Painter,
    element: &WhiteboardElement,
    origin: egui::Pos2,
    pan: egui::Vec2,
    zoom: f32,
) {
    for (_, position) in whiteboard_handle_positions(element, origin, pan, zoom) {
        let rect = egui::Rect::from_center_size(position, egui::vec2(9.0, 9.0));
        painter.rect_filled(rect, ui_corner(ui, 2), ui.surface());
        painter.rect_stroke(
            rect,
            ui_corner(ui, 2),
            egui::Stroke::new(1.5, ui.accent()),
            egui::StrokeKind::Inside,
        );
    }
}

fn whiteboard_parent_id(element: &WhiteboardElement) -> Option<&str> {
    element
        .extra
        .get("parentId")
        .and_then(serde_json::Value::as_str)
}

fn mindmap_descendant_ids(elements: &[WhiteboardElement], root_id: &str) -> Vec<String> {
    let mut descendants = Vec::new();
    let mut frontier = vec![root_id.to_owned()];
    while let Some(parent_id) = frontier.pop() {
        for element in elements {
            if element.kind != "mm-node"
                || element.id == root_id
                || whiteboard_parent_id(element) != Some(parent_id.as_str())
                || descendants.iter().any(|id| id == &element.id)
            {
                continue;
            }
            descendants.push(element.id.clone());
            frontier.push(element.id.clone());
        }
    }
    descendants
}

fn remove_whiteboard_element(elements: &mut Vec<WhiteboardElement>, id: &str) {
    let mut remove = vec![id.to_owned()];
    if elements
        .iter()
        .any(|element| element.id == id && element.kind == "mm-node")
    {
        remove.extend(mindmap_descendant_ids(elements, id));
    }
    elements.retain(|element| !remove.iter().any(|removed| removed == &element.id));
}

fn mindmap_children_indices(elements: &[WhiteboardElement], parent_id: &str) -> Vec<usize> {
    let mut children: Vec<usize> = elements
        .iter()
        .enumerate()
        .filter(|(_, element)| {
            element.kind == "mm-node"
                && whiteboard_parent_id(element) == Some(parent_id)
                && element.id != parent_id
        })
        .map(|(index, _)| index)
        .collect();
    children.sort_by(|&left, &right| {
        elements[left]
            .y
            .total_cmp(&elements[right].y)
            .then_with(|| elements[left].x.total_cmp(&elements[right].x))
    });
    children
}

fn mindmap_subtree_height(
    elements: &[WhiteboardElement],
    node_index: usize,
    path: &mut Vec<usize>,
) -> f32 {
    if path.contains(&node_index) {
        return elements[node_index].h;
    }
    path.push(node_index);
    let children = mindmap_children_indices(elements, &elements[node_index].id);
    let height = if children.is_empty() {
        elements[node_index].h
    } else {
        let mut total = 0.0;
        for &child in &children {
            total += mindmap_subtree_height(elements, child, path);
        }
        total += 24.0 * (children.len() - 1) as f32;
        total.max(elements[node_index].h)
    };
    path.pop();
    height
}

fn layout_mindmap_tree(
    elements: &mut [WhiteboardElement],
    node_index: usize,
    visited: &mut Vec<usize>,
) -> f32 {
    if visited.contains(&node_index) {
        return elements[node_index].h;
    }
    visited.push(node_index);
    let children = mindmap_children_indices(elements, &elements[node_index].id.clone());
    if children.is_empty() {
        visited.pop();
        return elements[node_index].h;
    }
    let heights: Vec<f32> = children
        .iter()
        .map(|&child| mindmap_subtree_height(elements, child, &mut Vec::new()))
        .collect();
    let total = heights.iter().sum::<f32>() + 24.0 * (children.len().saturating_sub(1)) as f32;
    let parent_x = elements[node_index].x;
    let parent_y = elements[node_index].y;
    let parent_w = elements[node_index].w;
    let parent_h = elements[node_index].h;
    let child_x = parent_x + parent_w + 24.0;
    let mut cursor_y = parent_y + (parent_h - total) * 0.5;
    for (&child, &height) in children.iter().zip(heights.iter()) {
        if child != node_index {
            elements[child].x = child_x;
            elements[child].y = cursor_y;
            layout_mindmap_tree(elements, child, visited);
        }
        cursor_y += height + 24.0;
    }
    visited.pop();
    total.max(parent_h)
}

fn mindmap_root_index(elements: &[WhiteboardElement], start: usize) -> usize {
    let mut root = start;
    let mut seen = vec![start];
    for _ in 0..64 {
        let Some(parent_id) = whiteboard_parent_id(&elements[root]) else {
            break;
        };
        let Some(parent) = elements
            .iter()
            .position(|element| element.id == parent_id && element.kind == "mm-node")
        else {
            break;
        };
        if seen.contains(&parent) {
            break;
        }
        seen.push(parent);
        root = parent;
    }
    root
}

fn align_mindmap(elements: &mut [WhiteboardElement], selected: Option<&str>) -> bool {
    let selected_index = selected.and_then(|id| {
        elements
            .iter()
            .position(|element| element.id == id && element.kind == "mm-node")
    });
    let roots: Vec<usize> = if let Some(index) = selected_index {
        vec![mindmap_root_index(elements, index)]
    } else {
        elements
            .iter()
            .enumerate()
            .filter(|(_, element)| {
                element.kind == "mm-node"
                    && whiteboard_parent_id(element).is_none_or(|parent_id| {
                        !elements
                            .iter()
                            .any(|parent| parent.id == parent_id && parent.kind == "mm-node")
                    })
            })
            .map(|(index, _)| index)
            .collect()
    };
    if roots.is_empty() {
        return false;
    }
    let before: Vec<(String, f32, f32)> = elements
        .iter()
        .filter(|element| element.kind == "mm-node")
        .map(|element| (element.id.clone(), element.x, element.y))
        .collect();
    let mut visited = Vec::new();
    for root in roots {
        layout_mindmap_tree(elements, root, &mut visited);
    }
    elements
        .iter()
        .filter(|element| element.kind == "mm-node")
        .any(|element| {
            before
                .iter()
                .find(|(id, _, _)| id == &element.id)
                .is_some_and(|(_, x, y)| {
                    (x - element.x).abs() > 0.001 || (y - element.y).abs() > 0.001
                })
        })
}

fn mindmap_child_position(
    parent: &WhiteboardElement,
    siblings: &[&WhiteboardElement],
) -> (f32, f32) {
    let x = parent.x + parent.w + 24.0;
    let y = if siblings.is_empty() {
        parent.y
    } else {
        siblings
            .iter()
            .map(|sibling| sibling.y + sibling.h)
            .fold(f32::NEG_INFINITY, f32::max)
            + 24.0
    };
    (x, y)
}

fn whiteboard_frame_order(elements: &[WhiteboardElement]) -> Vec<usize> {
    let mut frames: Vec<usize> = elements
        .iter()
        .enumerate()
        .filter(|(_, element)| element.kind == "frame")
        .map(|(index, _)| index)
        .collect();
    frames.sort_by(|&left, &right| {
        elements[left]
            .y
            .total_cmp(&elements[right].y)
            .then_with(|| elements[left].x.total_cmp(&elements[right].x))
    });
    frames
}

fn fit_frame_camera(frame: &WhiteboardElement, viewport: egui::Rect) -> (egui::Vec2, f32) {
    let zoom =
        (viewport.width() / frame.w.max(1.0)).min(viewport.height() / frame.h.max(1.0)) * 0.92;
    let zoom = zoom.clamp(0.05, 4.0);
    let center = egui::pos2(frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
    let pan = viewport.center() - viewport.min - egui::vec2(center.x * zoom, center.y * zoom);
    (pan, zoom)
}

fn fit_whiteboard_view(view: egui::Rect, viewport: egui::Rect) -> (egui::Vec2, f32) {
    let zoom = (viewport.width() / view.width().max(1.0))
        .min(viewport.height() / view.height().max(1.0))
        .clamp(0.05, 4.0);
    let pan = viewport.center()
        - viewport.min
        - egui::vec2(view.center().x * zoom, view.center().y * zoom);
    (pan, zoom)
}

fn whiteboard_view_screen(
    view: egui::Rect,
    viewport: egui::Rect,
    pan: egui::Vec2,
    zoom: f32,
) -> egui::Rect {
    egui::Rect::from_min_max(
        viewport.min + pan + egui::vec2(view.min.x * zoom, view.min.y * zoom),
        viewport.min + pan + egui::vec2(view.max.x * zoom, view.max.y * zoom),
    )
}

fn paint_whiteboard_grid(
    painter: &egui::Painter,
    rect: egui::Rect,
    pan: egui::Vec2,
    zoom: f32,
    color: egui::Color32,
) {
    let spacing = (40.0 * zoom).max(12.0);
    let grid = egui::Stroke::new(1.0, color);
    let mut x = rect.left() + pan.x.rem_euclid(spacing);
    while x < rect.right() {
        painter.vline(x, rect.y_range(), grid);
        x += spacing;
    }
    let mut y = rect.top() + pan.y.rem_euclid(spacing);
    while y < rect.bottom() {
        painter.hline(rect.x_range(), y, grid);
        y += spacing;
    }
}

fn whiteboard_export_filename(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || matches!(ch, '-' | '_' | ' ' | '.') {
                ch
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let stem = cleaned.trim().trim_matches('_').trim_matches('.');
    let stem = if stem.is_empty() { "whiteboard" } else { stem };
    format!("{stem}-whiteboard.png")
}

fn encode_whiteboard_png(
    image: &egui::ColorImage,
    crop: egui::Rect,
    pixels_per_point: f32,
) -> Result<Vec<u8>, String> {
    let [source_width, source_height] = image.size;
    if source_width == 0 || source_height == 0 {
        return Err("empty screenshot".to_owned());
    }
    let x0 = ((crop.min.x * pixels_per_point).floor() as isize).clamp(0, source_width as isize);
    let y0 = ((crop.min.y * pixels_per_point).floor() as isize).clamp(0, source_height as isize);
    let x1 =
        ((crop.max.x * pixels_per_point).ceil() as isize).clamp(x0, source_width as isize) as usize;
    let y1 = ((crop.max.y * pixels_per_point).ceil() as isize).clamp(y0, source_height as isize)
        as usize;
    let x0 = x0 as usize;
    let y0 = y0 as usize;
    if x1 <= x0 || y1 <= y0 {
        return Err("empty export area".to_owned());
    }
    let width = x1 - x0;
    let height = y1 - y0;
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in y0..y1 {
        for x in x0..x1 {
            let pixel = image.pixels[y * source_width + x].to_srgba_unmultiplied();
            rgba.extend_from_slice(&pixel);
        }
    }
    encode_rgba_png(width as u32, height as u32, &rgba)
}

fn whiteboard_bounds(elements: &[WhiteboardElement]) -> Option<egui::Rect> {
    let mut bounds = egui::Rect::NOTHING;
    for element in elements {
        let end_x = element.x + element.w;
        let end_y = element.y + element.h;
        bounds = bounds.union(egui::Rect::from_min_max(
            egui::pos2(element.x.min(end_x), element.y.min(end_y)),
            egui::pos2(element.x.max(end_x), element.y.max(end_y)),
        ));
    }
    (!bounds.is_negative()).then_some(bounds)
}

fn paint_whiteboard_scene(
    ui: &egui::Ui,
    painter: &egui::Painter,
    elements: &[WhiteboardElement],
    origin: egui::Pos2,
    pan: egui::Vec2,
    zoom: f32,
    selected_id: Option<&str>,
) {
    for element in elements {
        if element.kind != "mm-node" {
            continue;
        }
        let Some(parent_id) = element
            .extra
            .get("parentId")
            .and_then(serde_json::Value::as_str)
        else {
            continue;
        };
        let Some(parent) = elements
            .iter()
            .find(|candidate| candidate.id == parent_id && candidate.kind == "mm-node")
        else {
            continue;
        };
        let parent_rect = whiteboard_rect(parent, origin, pan, zoom);
        let child_rect = whiteboard_rect(element, origin, pan, zoom);
        let start = parent_rect.right_center();
        let end = child_rect.left_center();
        let bend = ((end.x - start.x).abs() * 0.5).max(18.0 * zoom);
        painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
            [
                start,
                egui::pos2(start.x + bend, start.y),
                egui::pos2(end.x - bend, end.y),
                end,
            ],
            false,
            egui::Color32::TRANSPARENT,
            egui::Stroke::new(1.5, ui.muted().gamma_multiply(0.7)),
        ));
    }
    for element in elements {
        let element_rect = whiteboard_rect(element, origin, pan, zoom);
        let selected = selected_id == Some(element.id.as_str());
        match element.kind.as_str() {
            "sticky" => {
                let (fill, border, ink) = if crate::brand::is_monochrome(ui.ctx()) {
                    (
                        egui::Color32::from_gray(0xD0),
                        egui::Color32::from_gray(0xA0),
                        egui::Color32::from_gray(0x1A),
                    )
                } else {
                    (
                        egui::Color32::from_rgb(255, 224, 138),
                        egui::Color32::from_rgb(232, 199, 102),
                        egui::Color32::from_rgb(58, 46, 20),
                    )
                };
                painter.rect_filled(element_rect, 8, fill);
                painter.rect_stroke(
                    element_rect,
                    8,
                    egui::Stroke::new(1.0, border),
                    egui::StrokeKind::Inside,
                );
                paint_whiteboard_text(
                    ui,
                    painter,
                    &element.text,
                    element_rect.shrink(8.0),
                    13.0 * zoom,
                    ink,
                );
            }
            "rect" => {
                painter.rect_filled(element_rect, 6, ui.accent().gamma_multiply(0.22));
                painter.rect_stroke(
                    element_rect,
                    6,
                    egui::Stroke::new(1.0, ui.accent()),
                    egui::StrokeKind::Inside,
                );
                paint_whiteboard_text(
                    ui,
                    painter,
                    &element.text,
                    element_rect.shrink(8.0),
                    13.0 * zoom,
                    ui.paper(),
                );
            }
            "ellipse" => {
                painter.add(egui::Shape::ellipse_filled(
                    element_rect.center(),
                    element_rect.size() / 2.0,
                    ui.accent().gamma_multiply(0.28),
                ));
                paint_whiteboard_text(
                    ui,
                    painter,
                    &element.text,
                    element_rect.shrink(14.0),
                    13.0 * zoom,
                    ui.paper(),
                );
            }
            "arrow" => {
                let end = element_rect.min + element_rect.size();
                let start = element_rect.min;
                let stroke = egui::Stroke::new(2.5, ui.accent());
                painter.line_segment([start, end], stroke);
                let delta = end - start;
                if delta.length_sq() > 1.0 {
                    let angle = delta.y.atan2(delta.x);
                    let head = 10.0 * zoom;
                    for offset in [-0.5_f32, 0.5_f32] {
                        let head_pos = egui::pos2(
                            end.x - head * (angle + offset).cos(),
                            end.y - head * (angle + offset).sin(),
                        );
                        painter.line_segment([end, head_pos], stroke);
                    }
                }
            }
            "frame" => {
                painter.rect_filled(element_rect, 8, ui.accent().gamma_multiply(0.08));
                painter.rect_stroke(
                    element_rect,
                    8,
                    egui::Stroke::new(1.5, ui.accent().gamma_multiply(0.4)),
                    egui::StrokeKind::Inside,
                );
                let title = if element.text.trim().is_empty() {
                    "Frame"
                } else {
                    element.text.trim()
                };
                let pill_width =
                    (title.chars().count() as f32 * 6.5 * zoom + 16.0 * zoom).max(40.0 * zoom);
                let pill = egui::Rect::from_min_size(
                    element_rect.min + egui::vec2(8.0 * zoom, 8.0 * zoom),
                    egui::vec2(pill_width, (18.0 * zoom).max(14.0)),
                );
                painter.rect_filled(pill, 4, ui.accent());
                painter.text(
                    pill.center(),
                    egui::Align2::CENTER_CENTER,
                    clip_text(title, 32),
                    egui::FontId::new((11.0 * zoom).clamp(8.0, 15.0), crate::brand::semibold()),
                    crate::brand::ON_ACCENT,
                );
            }
            "embed" => {
                painter.rect_filled(element_rect, 8, ui.surface());
                painter.rect_stroke(
                    element_rect,
                    8,
                    egui::Stroke::new(1.0, ui.outline()),
                    egui::StrokeKind::Inside,
                );
                let title = if element.text.trim().is_empty() {
                    "Choose page…"
                } else {
                    element.text.trim()
                };
                painter.text(
                    element_rect.left_center() + egui::vec2(10.0 * zoom, 0.0),
                    egui::Align2::LEFT_CENTER,
                    format!("📄  {}", clip_text(title, 26)),
                    egui::FontId::new(
                        (13.0 * zoom).clamp(9.0, 18.0),
                        egui::FontFamily::Proportional,
                    ),
                    ui.paper(),
                );
            }
            "mm-node" => {
                painter.rect_filled(element_rect, 8, ui.surface());
                painter.rect_stroke(
                    element_rect,
                    8,
                    egui::Stroke::new(1.5, ui.accent()),
                    egui::StrokeKind::Inside,
                );
                paint_whiteboard_text(
                    ui,
                    painter,
                    &element.text,
                    element_rect.shrink(8.0 * zoom),
                    13.0 * zoom,
                    ui.paper(),
                );
            }
            _ => {
                paint_whiteboard_text(
                    ui,
                    painter,
                    &element.text,
                    element_rect,
                    13.0 * zoom,
                    ui.paper(),
                );
            }
        }
        if selected {
            let selection_rect = if element.kind == "arrow" {
                element_rect.expand2(egui::vec2(4.0, 8.0))
            } else {
                element_rect.expand(2.0)
            };
            painter.rect_stroke(
                selection_rect,
                8,
                egui::Stroke::new(2.0, ui.accent()),
                egui::StrokeKind::Outside,
            );
        }
    }
}

fn paint_whiteboard_text(
    ui: &egui::Ui,
    painter: &egui::Painter,
    text: &str,
    rect: egui::Rect,
    size: f32,
    color: egui::Color32,
) {
    if text.is_empty() || rect.width() < 4.0 {
        return;
    }
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = rect.width();
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: egui::FontId::new(size.max(6.0), egui::FontFamily::Proportional),
            color,
            ..Default::default()
        },
    );
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    painter.galley(rect.min, galley, color);
}

#[derive(Clone)]
struct SlashState {
    path: NodePath,
    query: String,
    selection: usize,
}

/// An open `[[` page-link autocomplete: the trigger starts at `start` in the
/// block's text and ends at `end` (the caret that typed the last query char).
struct PageLinkState {
    path: NodePath,
    start: usize,
    end: usize,
    query: String,
    selection: usize,
}

fn append_preview_text(node: &ProseMirrorNode, out: &mut String) {
    if node.is_text_block() {
        let text = node.inline_text();
        if !text.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&text);
        }
        return;
    }
    for child in node.children() {
        append_preview_text(child, out);
    }
}

fn block_drag_preview(node: &ProseMirrorNode) -> (String, String) {
    let label = match node.node_type.as_str() {
        "heading" => format!(
            "Heading {}",
            attr_i64(node, "level").unwrap_or(1).clamp(1, 6)
        ),
        "bulletList" => "Bullet list".to_owned(),
        "orderedList" => "Numbered list".to_owned(),
        "taskList" => "Task list".to_owned(),
        "codeBlock" => "Code block".to_owned(),
        "blockquote" => "Quote".to_owned(),
        "table" => "Table".to_owned(),
        "horizontalRule" => "Divider".to_owned(),
        "image" => "Image".to_owned(),
        "file" => "File attachment".to_owned(),
        "bookmark" => "Bookmark".to_owned(),
        "video" => "Video".to_owned(),
        "toggleBlock" => "Toggle".to_owned(),
        "pageEmbed" => "Page embed".to_owned(),
        "database" => "Database".to_owned(),
        "paragraph" => "Paragraph".to_owned(),
        other => other.to_owned(),
    };
    let mut text = String::new();
    if node.node_type == "bookmark" || node.node_type == "video" {
        let title = attr_str(node, "title").unwrap_or("");
        let url = attr_str(node, "url").unwrap_or("");
        if title.is_empty() {
            text.push_str(url);
        } else {
            text.push_str(title);
            text.push_str(" · ");
            text.push_str(url);
        }
    } else if node.node_type == "pageEmbed" {
        text.push_str(attr_str(node, "title").unwrap_or(""));
    } else if node.node_type == "file" {
        text.push_str(attr_str(node, "name").unwrap_or(""));
        let path = attr_str(node, "path").unwrap_or("");
        if !path.trim().is_empty() {
            text.push_str(" · ");
            text.push_str(path);
        }
    } else if node.node_type == "database" {
        if let Some(database) = attr_str(node, "data").and_then(crate::database::parse) {
            text.push_str(&format!(
                "{} rows · {} columns",
                database.rows.len(),
                database.columns.len()
            ));
        }
    } else {
        append_preview_text(node, &mut text);
    }
    let text = text.replace('\n', " ");
    let trimmed = text.trim();
    let snippet = if trimmed.is_empty() {
        "Empty block".to_owned()
    } else {
        let mut chars = trimmed.chars();
        let short: String = chars.by_ref().take(64).collect();
        if chars.next().is_some() {
            format!("{short}…")
        } else {
            short
        }
    };
    (label, snippet)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SlashCommand {
    Paragraph,
    Heading1,
    Heading2,
    Heading3,
    BulletList,
    OrderedList,
    TaskList,
    CodeBlock,
    Callout,
    Table,
    Bookmark,
    Video,
    ToggleBlock,
    PageEmbed,
    PageLink,
    Image,
    File,
    Database,
}

impl SlashCommand {
    const ALL: [Self; 18] = [
        Self::Paragraph,
        Self::Heading1,
        Self::Heading2,
        Self::Heading3,
        Self::BulletList,
        Self::OrderedList,
        Self::TaskList,
        Self::CodeBlock,
        Self::Callout,
        Self::Table,
        Self::Bookmark,
        Self::Video,
        Self::ToggleBlock,
        Self::PageEmbed,
        Self::PageLink,
        Self::Image,
        Self::File,
        Self::Database,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Paragraph => "Paragraph",
            Self::Heading1 => "Heading 1",
            Self::Heading2 => "Heading 2",
            Self::Heading3 => "Heading 3",
            Self::BulletList => "Bullet list",
            Self::OrderedList => "Numbered list",
            Self::TaskList => "Task list",
            Self::CodeBlock => "Code block",
            Self::Callout => "Callout",
            Self::Table => "Table",
            Self::Bookmark => "Bookmark",
            Self::Video => "Video",
            Self::ToggleBlock => "Toggle",
            Self::PageEmbed => "Page embed",
            Self::PageLink => "Page link",
            Self::Image => "Image",
            Self::File => "File attachment",
            Self::Database => "Database",
        }
    }
}

fn attachment_node(name: &str, path: &str) -> ProseMirrorNode {
    ProseMirrorNode {
        node_type: "file".to_owned(),
        attrs: Some(serde_json::json!({ "path": path, "name": name })),
        content: None,
        marks: None,
        text: None,
    }
}

/// Absolute `file://` URL for a local path, percent-encoded so spaces and
/// non-ASCII characters survive the OS opener.
fn local_file_url(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let mut out = String::from("file://");
    if !normalized.starts_with('/') {
        out.push('/');
    }
    for (index, byte) in normalized.bytes().enumerate() {
        if byte.is_ascii_alphanumeric()
            || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~')
            || (byte == b':' && index == 1)
        {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Detect an open `[[` page-link trigger ending at `caret` (a char offset)
/// in a paragraph's text. Returns the char offset of the first `[` and the
/// query typed so far; a closing `]`, a nested `[` or a newline cancels it.
fn page_link_trigger(text: &str, caret: usize) -> Option<(usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    if caret > chars.len() {
        return None;
    }
    let before: String = chars[..caret].iter().collect();
    let start_byte = before.rfind("[[")?;
    let query: String = before[start_byte + 2..].to_string();
    if query.contains('[') || query.contains(']') || query.contains('\n') {
        return None;
    }
    let start_char = before[..start_byte].chars().count();
    Some((start_char, query))
}

fn page_link_display_title(note: &NoteSummary) -> &str {
    let trimmed = note.title.trim();
    if trimmed.is_empty() {
        "Untitled"
    } else {
        trimmed
    }
}

/// Active pages whose title matches the typed query, in list order, up to the
/// menu's eight visible rows. An empty query lists the first pages.
fn page_link_matches<'a>(notes: &'a [NoteSummary], query: &str) -> Vec<&'a NoteSummary> {
    let needle = query.trim().to_lowercase();
    notes
        .iter()
        .filter(|note| {
            needle.is_empty()
                || page_link_display_title(note)
                    .to_lowercase()
                    .contains(&needle)
        })
        .take(8)
        .collect()
}

fn imported_note_title(path: &std::path::Path) -> String {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let cleaned: String = stem
        .chars()
        .filter(|ch| !ch.is_control())
        .take(120)
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        "Imported note".to_owned()
    } else {
        cleaned.to_owned()
    }
}

/// OS-native open dialog (`xdg-desktop-portal` on Linux, native common
/// dialogs on Windows/macOS). Returns `None` when cancelled or when no portal
/// is available; the in-app file browser remains the fallback in the menu.
fn native_open_file(title: &str, filter_name: &str, extensions: &[&str]) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if !extensions.is_empty() {
        dialog = dialog.add_filter(filter_name, extensions);
    }
    dialog.pick_file()
}

/// OS-native save dialog. Returns `None` on cancel; the caller writes the
/// returned path through the worker (`Command::WriteFile`).
fn native_save_file(
    title: &str,
    default_name: &str,
    filter_name: &str,
    extensions: &[&str],
) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new()
        .set_title(title)
        .set_file_name(default_name);
    if !extensions.is_empty() {
        dialog = dialog.add_filter(filter_name, extensions);
    }
    dialog.save_file()
}

fn picker_start_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn picker_extension_allowed(purpose: FilePickerPurpose, path: &Path) -> bool {
    let extension = path
        .extension()
        .map(|ext| ext.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match purpose {
        FilePickerPurpose::RestoreBackup => {
            matches!(extension.as_str(), "enclave" | "db" | "sqlite" | "sqlite3")
        }
        FilePickerPurpose::ImportMarkdown => {
            matches!(extension.as_str(), "md" | "markdown" | "txt")
        }
        FilePickerPurpose::InsertImage { .. } => is_image_extension(&extension),
        // Any regular file can be attached (PDFs, documents, archives, …).
        FilePickerPurpose::InsertAttachment { .. } => true,
    }
}

fn read_picker_entries(dir: &Path, purpose: FilePickerPurpose) -> Result<Vec<PickerEntry>, String> {
    let mut entries = Vec::new();
    let iter = std::fs::read_dir(dir).map_err(|error| format!("Cannot open folder: {error}"))?;
    for entry in iter.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
        if !is_dir && !picker_extension_allowed(purpose, &path) {
            continue;
        }
        entries.push(PickerEntry { path, name, is_dir });
    }
    entries.sort_by(|left, right| {
        right
            .is_dir
            .cmp(&left.is_dir)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
    Ok(entries)
}

fn fill_picker_entries(picker: &mut FilePickerState) {
    picker.path_input = picker.dir.to_string_lossy().into_owned();
    match read_picker_entries(&picker.dir, picker.purpose) {
        Ok(entries) => {
            picker.entries = entries;
            picker.error = None;
        }
        Err(error) => {
            picker.entries.clear();
            picker.error = Some(error);
        }
    }
    picker.selected = None;
}

fn export_markdown_filename(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || matches!(ch, '-' | '_' | ' ') {
                ch
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let stem = cleaned.trim().trim_matches('_').trim();
    let stem = if stem.is_empty() { "note" } else { stem };
    format!("{stem}.md")
}

fn export_html_filename(title: &str) -> String {
    let mut filename = export_markdown_filename(title);
    filename.truncate(filename.len().saturating_sub(2));
    filename.push_str("html");
    filename
}

fn safe_bookmark_url(url: &str) -> Option<&str> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return None;
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control())
        || trimmed.contains('\\')
    {
        return None;
    }
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    (!rest.is_empty()).then_some(trimmed)
}

fn normalize_bookmark_url(input: &str) -> Result<String, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Enter a URL.".to_owned());
    }
    let candidate = if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("https://{trimmed}")
    };
    safe_bookmark_url(&candidate)
        .map(str::to_owned)
        .ok_or_else(|| "Use an http:// or https:// link without spaces.".to_owned())
}

fn bookmark_host(url: &str) -> String {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(rest)
        .trim_start_matches("www.");
    if host.is_empty() {
        clip_text(trimmed, 56)
    } else {
        clip_text(host, 56)
    }
}

fn bookmark_display_title(url: &str) -> String {
    let host = bookmark_host(url);
    if host.trim().is_empty() {
        "Bookmark".to_owned()
    } else {
        host
    }
}

fn empty_block_node(command: SlashCommand) -> Option<ProseMirrorNode> {
    let heading = match command {
        SlashCommand::Heading1 => Some(1),
        SlashCommand::Heading2 => Some(2),
        SlashCommand::Heading3 => Some(3),
        _ => None,
    };
    if let Some(level) = heading {
        return Some(ProseMirrorNode {
            node_type: "heading".to_owned(),
            attrs: Some(serde_json::json!({ "level": level })),
            content: None,
            marks: None,
            text: None,
        });
    }
    let list = match command {
        SlashCommand::BulletList => Some("bulletList"),
        SlashCommand::OrderedList => Some("orderedList"),
        SlashCommand::TaskList => Some("taskList"),
        _ => None,
    };
    if let Some(list_type) = list {
        let task = list_type == "taskList";
        let item = ProseMirrorNode {
            node_type: if task { "taskItem" } else { "listItem" }.to_owned(),
            attrs: task.then(|| serde_json::json!({ "checked": false })),
            content: Some(vec![ProseMirrorNode::paragraph(Vec::new())]),
            marks: None,
            text: None,
        };
        return Some(ProseMirrorNode {
            node_type: list_type.to_owned(),
            attrs: None,
            content: Some(vec![item]),
            marks: None,
            text: None,
        });
    }
    if command == SlashCommand::Callout {
        return Some(ProseMirrorNode {
            node_type: "callout".to_owned(),
            attrs: Some(serde_json::json!({ "type": "info" })),
            content: Some(vec![ProseMirrorNode::paragraph(Vec::new())]),
            marks: None,
            text: None,
        });
    }
    if command == SlashCommand::ToggleBlock {
        return Some(ProseMirrorNode {
            node_type: "toggleBlock".to_owned(),
            attrs: Some(serde_json::json!({ "collapsed": false })),
            content: Some(vec![
                ProseMirrorNode {
                    node_type: "toggleSummary".to_owned(),
                    attrs: None,
                    content: None,
                    marks: None,
                    text: None,
                },
                ProseMirrorNode::paragraph(Vec::new()),
            ]),
            marks: None,
            text: None,
        });
    }
    if command == SlashCommand::PageLink {
        return Some(ProseMirrorNode::paragraph(Vec::new()));
    }
    match command {
        SlashCommand::CodeBlock => Some(ProseMirrorNode {
            node_type: "codeBlock".to_owned(),
            attrs: None,
            content: None,
            marks: None,
            text: None,
        }),
        SlashCommand::Paragraph => Some(ProseMirrorNode::paragraph(Vec::new())),
        _ => None,
    }
}

fn slash_state(editor: &Editor, path: &NodePath) -> Option<SlashState> {
    let node = editor.doc().node(path)?;
    if node.node_type != "paragraph" {
        return None;
    }
    let text = node.inline_text();
    let query = text.strip_prefix('/')?;
    if query.contains(' ') || query.chars().count() > 20 {
        return None;
    }
    Some(SlashState {
        path: path.clone(),
        query: query.to_lowercase(),
        selection: 0,
    })
}

struct OutlineEntry {
    level: u8,
    text: String,
    path: NodePath,
}

#[derive(Default)]
struct ViewFocus {
    path: Option<NodePath>,
    range: Option<(usize, usize)>,
    rect: Option<egui::Rect>,
    blocks: Vec<(NodePath, egui::Rect)>,
}

#[derive(Clone, Copy)]
struct ViewInput {
    enter: bool,
    backspace: bool,
    indent: bool,
    outdent: bool,
    font_scale: f32,
}

impl Default for ViewInput {
    fn default() -> Self {
        Self {
            enter: false,
            backspace: false,
            indent: false,
            outdent: false,
            font_scale: 1.0,
        }
    }
}

/// Markdown input rules that only fire when the whole paragraph becomes the
/// marker. Typing `# ` in an empty block turns it into a heading, `- ` into a
/// bullet, `1. ` into an ordered item and `[] ` into a task, matching the
/// behaviour of the retired editor without a separate shortcut layer.
enum InputRule {
    Heading(u8),
    List(&'static str),
}

fn input_rule(text: &str) -> Option<InputRule> {
    match text {
        "# " => Some(InputRule::Heading(1)),
        "## " => Some(InputRule::Heading(2)),
        "### " => Some(InputRule::Heading(3)),
        "- " | "* " => Some(InputRule::List("bulletList")),
        "1. " => Some(InputRule::List("orderedList")),
        "[] " | "[ ] " => Some(InputRule::List("taskList")),
        _ => None,
    }
}

/// The view reports a whole new string; replace only the changed span so marks
/// outside it survive. Newlines are not valid inside a paragraph, so they are
/// folded to spaces; code blocks keep them.
/// Replace a block's text, converting a multi-line paste into blocks when the
/// caret is in a top-level paragraph. Input rules still run on plain typing.
fn replace_text_or_markdown_paste(editor: &mut Editor, path: &NodePath, next: &str) -> bool {
    if path.len() == 1
        && next.contains('\n')
        && editor
            .doc()
            .node(path)
            .is_some_and(|node| node.node_type == "paragraph")
    {
        let parsed = crate::markdown::from_markdown(next);
        if editor.replace_block_with_blocks(path[0], parsed.content) {
            return true;
        }
    }
    replace_text(editor, path, next)
}

fn replace_text(editor: &mut Editor, path: &NodePath, next: &str) -> bool {
    let Some(node) = editor.doc().node(path) else {
        return false;
    };
    let node_type = node.node_type.clone();
    let old = node.inline_text();
    let next = if node_type == "codeBlock" {
        next.to_owned()
    } else {
        next.replace('\n', " ")
    };
    if old == next {
        return false;
    }
    let old_chars: Vec<char> = old.chars().collect();
    let next_chars: Vec<char> = next.chars().collect();
    let limit = old_chars.len().min(next_chars.len());
    let mut prefix = 0;
    while prefix < limit && old_chars[prefix] == next_chars[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old_chars.len() - prefix
        && suffix < next_chars.len() - prefix
        && old_chars[old_chars.len() - 1 - suffix] == next_chars[next_chars.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let end = old_chars.len() - suffix;
    let inserted: String = next_chars[prefix..next_chars.len() - suffix]
        .iter()
        .collect();
    let changed = editor.replace_range(path.clone(), prefix, end, &inserted);
    // Only a paragraph becomes a heading/list; never rewrite a block that is
    // already a heading or a list, and never touch code.
    if changed && node_type == "paragraph" {
        if let Some(rule) = input_rule(&next) {
            let len = next.chars().count();
            editor.set_selection(Selection::caret(path.clone(), len));
            editor.replace_range(path.clone(), 0, len, "");
            match rule {
                InputRule::Heading(level) => {
                    editor.set_heading_level(level);
                }
                InputRule::List(kind) => {
                    editor.set_list_type(kind);
                }
            }
        }
    }
    changed
}

#[allow(clippy::too_many_arguments)]
fn render_block(
    ui: &mut egui::Ui,
    node: &ProseMirrorNode,
    depth: usize,
    path: &mut Vec<usize>,
    actions: &mut Vec<EditorAction>,
    input: &ViewInput,
    focus: &mut ViewFocus,
    focus_request: &mut Option<NodePath>,
) {
    match node.node_type.as_str() {
        "heading" => {
            let level = attr_i64(node, "level").unwrap_or(1).clamp(1, 6);
            let size = match level {
                1 => 30.0,
                2 => 24.0,
                3 => 20.0,
                _ => 18.0,
            };
            render_text_block(
                ui,
                node,
                path,
                actions,
                input,
                focus,
                focus_request,
                Some(size),
            );
            ui.add_space(6.0);
        }
        "paragraph" => {
            render_text_block(ui, node, path, actions, input, focus, focus_request, None);
            ui.add_space(4.0);
        }
        "codeBlock" => {
            let language = attr_str(node, "language").unwrap_or("");
            let mut chosen_language: Option<String> = None;
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let label = if language.is_empty() {
                        "Plain text"
                    } else {
                        language
                    };
                    ui.menu_button(
                        egui::RichText::new(label).size(10.5).color(ui.muted()),
                        |ui| {
                            for option in CODE_LANGUAGES {
                                let id = if option == "plaintext" { "" } else { option };
                                if ui.selectable_label(language == id, option).clicked() {
                                    chosen_language = Some(option.to_owned());
                                    ui.close();
                                }
                            }
                        },
                    )
                    .response
                    .on_hover_text("Code language");
                });
                render_text_block(
                    ui,
                    node,
                    path,
                    actions,
                    input,
                    focus,
                    focus_request,
                    Some(14.0),
                );
            });
            if let Some(language) = chosen_language {
                actions.push(EditorAction::SetCodeLanguage {
                    path: path.clone(),
                    language,
                });
            }
            ui.add_space(6.0);
        }
        "bulletList" | "orderedList" | "taskList" => {
            render_list(ui, node, depth, path, actions, input, focus, focus_request);
        }
        "database" => {
            let data_json = attr_str(node, "data").unwrap_or("");
            let Some(mut database) = crate::database::parse(data_json) else {
                ui.label(
                    egui::RichText::new("Unsupported database block")
                        .size(11.5)
                        .color(ui.error()),
                );
                ui.add_space(6.0);
                return;
            };
            let read_only =
                attr_str(node, "sourceId").is_some_and(|value| !value.trim().is_empty());
            let mut changed = false;
            let mut add_row = false;
            let mut add_column = false;
            let mut add_date_column = false;
            let mut remove_row = None;
            let mut column_type_request: Option<(usize, &'static str)> = None;
            let mut column_delete_request: Option<usize> = None;
            let mut sort_request: Option<(String, Option<bool>)> = None;
            let view_mode = match database.view.as_deref() {
                Some("list") => "list",
                Some("kanban") => "kanban",
                Some("gallery") => "gallery",
                Some("timeline") => "timeline",
                _ => "table",
            };
            let order = crate::database::display_order(&database);
            let active_filters = crate::database::filters(&database);
            let filter_state_id = ui.make_persistent_id(("db-filter-open", path.clone()));
            let mut filter_open =
                ui.data_mut(|data| data.get_temp::<bool>(filter_state_id).unwrap_or(false));
            let has_filters = active_filters
                .values()
                .any(|query| !query.trim().is_empty());
            egui::Frame::new()
                .fill(ui.surface())
                .stroke(egui::Stroke::new(1.0, ui.outline()))
                .corner_radius(ui_corner(ui, 10))
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.push_id(path.clone(), |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("DATABASE")
                                    .size(10.0)
                                    .strong()
                                    .color(ui.faint()),
                            );
                            if read_only {
                                ui.label(
                                    egui::RichText::new("LINKED")
                                        .size(9.5)
                                        .strong()
                                        .color(ui.accent()),
                                );
                            }
                            let rows_summary = if order.len() == database.rows.len() {
                                format!(
                                    "{} rows · {} columns",
                                    database.rows.len(),
                                    database.columns.len()
                                )
                            } else {
                                format!(
                                    "{} shown · {} rows · {} columns",
                                    order.len(),
                                    database.rows.len(),
                                    database.columns.len()
                                )
                            };
                            ui.label(
                                egui::RichText::new(rows_summary)
                                    .size(10.5)
                                    .color(ui.muted()),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if read_only {
                                        ui.label(
                                            egui::RichText::new("read-only mirror")
                                                .size(10.0)
                                                .color(ui.faint()),
                                        );
                                        return;
                                    }
                                    if ui.small_button("+ Column").clicked() {
                                        add_column = true;
                                    }
                                    if ui.small_button("+ Row").clicked() {
                                        add_row = true;
                                    }
                                    if ui
                                        .small_button("Linked view")
                                        .on_hover_text("Insert a read-only linked mirror")
                                        .clicked()
                                    {
                                        actions.push(EditorAction::CreateLinkedDatabase {
                                            path: path.clone(),
                                        });
                                    }
                                    let active_filter_count = active_filters
                                        .values()
                                        .filter(|query| !query.trim().is_empty())
                                        .count();
                                    let filter_label = if active_filter_count > 0 {
                                        format!("Filter ({active_filter_count})")
                                    } else {
                                        "Filter".to_owned()
                                    };
                                    if ui
                                        .selectable_label(filter_open || has_filters, filter_label)
                                        .clicked()
                                    {
                                        filter_open = !filter_open;
                                        ui.data_mut(|data| {
                                            data.insert_temp(filter_state_id, filter_open)
                                        });
                                    }
                                },
                            );
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.add_enabled_ui(!read_only, |ui| {
                                for (id, label) in [
                                    ("table", "Table"),
                                    ("list", "List"),
                                    ("kanban", "Kanban"),
                                    ("gallery", "Gallery"),
                                    ("timeline", "Timeline"),
                                ] {
                                    if ui
                                        .selectable_label(
                                            view_mode == id,
                                            egui::RichText::new(label).size(11.0),
                                        )
                                        .clicked()
                                    {
                                        database.view = Some(id.to_owned());
                                        if id == "kanban" {
                                            crate::database::ensure_kanban_group(&mut database);
                                        }
                                        changed = true;
                                    }
                                }
                            });
                            if view_mode == "kanban" {
                                ui.separator();
                                let select_columns: Vec<(String, String)> = database
                                    .columns
                                    .iter()
                                    .filter(|column| column.kind == "select")
                                    .map(|column| {
                                        (
                                            column.id.clone(),
                                            if column.name.trim().is_empty() {
                                                "Column".to_owned()
                                            } else {
                                                column.name.clone()
                                            },
                                        )
                                    })
                                    .collect();
                                if select_columns.is_empty() {
                                    ui.label(
                                        egui::RichText::new("Group: set a column to Select")
                                            .size(10.0)
                                            .color(ui.faint()),
                                    );
                                } else {
                                    let current =
                                        crate::database::group_by(&database).unwrap_or_default();
                                    let mut chosen = current.clone();
                                    let selected_text = select_columns
                                        .iter()
                                        .find(|(id, _)| id == &chosen)
                                        .map(|(_, name)| name.as_str())
                                        .unwrap_or("Group by…");
                                    egui::ComboBox::from_id_salt("db-kanban-group")
                                        .width(120.0)
                                        .selected_text(selected_text)
                                        .show_ui(ui, |ui| {
                                            for (id, name) in &select_columns {
                                                ui.selectable_value(&mut chosen, id.clone(), name);
                                            }
                                        });
                                    if !read_only && chosen != current {
                                        crate::database::set_group_by(
                                            &mut database,
                                            (!chosen.is_empty()).then_some(chosen.as_str()),
                                        );
                                        changed = true;
                                    }
                                }
                            }
                        });
                        ui.add_space(4.0);
                        let columns_snapshot = database.columns.clone();
                        if !read_only && (filter_open || has_filters) {
                            ui.horizontal_wrapped(|ui| {
                                for column in &columns_snapshot {
                                    ui.vertical(|ui| {
                                        ui.label(
                                            egui::RichText::new(if column.name.trim().is_empty() {
                                                "Column"
                                            } else {
                                                column.name.as_str()
                                            })
                                            .size(9.0)
                                            .color(ui.faint()),
                                        );
                                        let mut query = active_filters
                                            .get(&column.id)
                                            .cloned()
                                            .unwrap_or_default();
                                        let input_id = ui.make_persistent_id((
                                            "db-filter-input",
                                            column.id.clone(),
                                        ));
                                        let response = ui.add(
                                            egui::TextEdit::singleline(&mut query)
                                                .id(input_id)
                                                .desired_width(96.0)
                                                .hint_text("Filter…")
                                                .frame(egui::Frame::NONE),
                                        );
                                        if response.changed() {
                                            crate::database::set_filter(
                                                &mut database,
                                                &column.id,
                                                &query,
                                            );
                                            changed = true;
                                        }
                                    });
                                }
                            });
                            ui.add_space(2.0);
                        }
                        match view_mode {
                            "list" => {
                                for &row_index in &order {
                                    ui.horizontal(|ui| {
                                        egui::Frame::new()
                                            .fill(ui.surface_variant().gamma_multiply(0.35))
                                            .corner_radius(ui_corner(ui, 6))
                                            .inner_margin(egui::Margin::symmetric(8, 6))
                                            .show(ui, |ui| {
                                                ui.horizontal_wrapped(|ui| {
                                                    for column in &columns_snapshot {
                                                        ui.vertical(|ui| {
                                                            ui.label(
                                                                egui::RichText::new(
                                                                    if column.name.trim().is_empty()
                                                                    {
                                                                        "Column"
                                                                    } else {
                                                                        column.name.as_str()
                                                                    },
                                                                )
                                                                .size(9.5)
                                                                .color(ui.faint()),
                                                            );
                                                            if database_cell_ui(
                                                                ui,
                                                                &mut database,
                                                                row_index,
                                                                column,
                                                                120.0,
                                                                path,
                                                                actions,
                                                                read_only,
                                                            ) {
                                                                changed = true;
                                                            }
                                                        });
                                                    }
                                                });
                                            });
                                        if !read_only && ui
                                            .small_button("×")
                                            .on_hover_text("Delete row")
                                            .clicked()
                                        {
                                            remove_row = Some(row_index);
                                        }
                                    });
                                }
                            }
                            "gallery" => {
                                ui.horizontal_wrapped(|ui| {
                                    for &row_index in &order {
                                        egui::Frame::new()
                                            .fill(ui.surface_variant().gamma_multiply(0.35))
                                            .corner_radius(ui_corner(ui, 6))
                                            .inner_margin(egui::Margin::symmetric(8, 6))
                                            .show(ui, |ui| {
                                                ui.vertical(|ui| {
                                                    ui.set_min_width(190.0);
                                                    ui.set_max_width(190.0);
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            egui::RichText::new("ROW")
                                                                .size(9.0)
                                                                .color(ui.faint()),
                                                        );
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                if !read_only && ui
                                                                    .small_button("×")
                                                                    .on_hover_text("Delete row")
                                                                    .clicked()
                                                                {
                                                                    remove_row = Some(row_index);
                                                                }
                                                            },
                                                        );
                                                    });
                                                    database_card_fields_ui(
                                                        ui,
                                                        &mut database,
                                                        row_index,
                                                        &columns_snapshot,
                                                        None,
                                                        &mut changed,
                                                        path,
                                                        actions,
                                                        read_only,
                                                    );
                                                });
                                            });
                                    }
                                });
                            }
                            "timeline" => {
                                let date_column = database
                                    .columns
                                    .iter()
                                    .find(|column| column.kind == "date")
                                    .cloned();
                                if date_column.is_none() && !read_only {
                                    if ui
                                        .small_button("Add date column")
                                        .on_hover_text("Add a Date column for the timeline")
                                        .clicked()
                                    {
                                        add_date_column = true;
                                    }
                                    ui.add_space(3.0);
                                }
                                let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
                                for &row_index in &order {
                                    let row = &database.rows[row_index];
                                    let raw = if let Some(column) = &date_column {
                                        row.cells
                                            .get(&column.id)
                                            .map(|value| crate::database::cell_text(Some(value)))
                                            .unwrap_or_default()
                                    } else {
                                        row.updated_at
                                            .clone()
                                            .or_else(|| row.created_at.clone())
                                            .unwrap_or_default()
                                    };
                                    let trimmed = raw.trim();
                                    let key = if trimmed.is_empty() {
                                        "No date".to_owned()
                                    } else if trimmed.len() >= 7
                                        && trimmed.as_bytes().get(4) == Some(&b'-')
                                    {
                                        trimmed[..7].to_owned()
                                    } else {
                                        trimmed.chars().take(10).collect()
                                    };
                                    if let Some((_, rows)) =
                                        groups.iter_mut().find(|(name, _)| name == &key)
                                    {
                                        rows.push(row_index);
                                    } else {
                                        groups.push((key, vec![row_index]));
                                    }
                                }
                                groups.sort_by(|a, b| match (a.0 == "No date", b.0 == "No date") {
                                    (true, true) => std::cmp::Ordering::Equal,
                                    (true, false) => std::cmp::Ordering::Greater,
                                    (false, true) => std::cmp::Ordering::Less,
                                    (false, false) => b.0.cmp(&a.0),
                                });
                                for (key, rows) in groups {
                                    ui.label(
                                        egui::RichText::new(key)
                                            .size(10.5)
                                            .strong()
                                            .color(ui.muted()),
                                    );
                                    for row_index in rows {
                                        egui::Frame::new()
                                            .fill(ui.surface_variant().gamma_multiply(0.3))
                                            .corner_radius(ui_corner(ui, 6))
                                            .inner_margin(egui::Margin::symmetric(8, 6))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            if !read_only && ui
                                                                .small_button("×")
                                                                .on_hover_text("Delete row")
                                                                .clicked()
                                                            {
                                                                remove_row = Some(row_index);
                                                            }
                                                        },
                                                    );
                                                });
                                                database_card_fields_ui(
                                                    ui,
                                                    &mut database,
                                                    row_index,
                                                    &columns_snapshot,
                                                    None,
                                                    &mut changed,
                                                    path,
                                                    actions,
                                                    read_only,
                                                );
                                            });
                                    }
                                    ui.add_space(4.0);
                                }
                            }
                            "kanban" => {
                                let group = crate::database::group_by(&database);
                                let group_column = group.as_ref().and_then(|id| {
                                    database
                                        .columns
                                        .iter()
                                        .find(|column| &column.id == id && column.kind == "select")
                                        .cloned()
                                });
                                let options = group_column
                                    .as_ref()
                                    .and_then(|column| column.options.clone())
                                    .unwrap_or_default();
                                let mut lanes: Vec<(Option<String>, String, Vec<usize>)> =
                                    vec![(None, "No status".to_owned(), Vec::new())];
                                for option in options {
                                    lanes.push((Some(option.clone()), option, Vec::new()));
                                }
                                for &row_index in &order {
                                    let label = group_column
                                        .as_ref()
                                        .and_then(|column| {
                                            database.rows[row_index].cells.get(&column.id)
                                        })
                                        .map(|value| crate::database::cell_text(Some(value)))
                                        .unwrap_or_default();
                                    let label = label.trim().to_owned();
                                    let lane = lanes
                                        .iter()
                                        .enumerate()
                                        .skip(1)
                                        .find(|(_, (value, _, _))| {
                                            value.as_deref() == Some(label.as_str())
                                        })
                                        .map(|(index, _)| index)
                                        .unwrap_or(0);
                                    lanes[lane].2.push(row_index);
                                }
                                ui.horizontal_wrapped(|ui| {
                                    for (lane_value, lane_name, lane_rows) in &lanes {
                                        let lane_frame = egui::Frame::new()
                                            .fill(ui.surface_variant().gamma_multiply(0.18))
                                            .stroke(egui::Stroke::new(1.0, ui.outline()))
                                            .corner_radius(ui_corner(ui, 6))
                                            .inner_margin(egui::Margin::symmetric(7, 6));
                                        let (_, dropped) = ui.dnd_drop_zone::<String, _>(
                                            lane_frame,
                                            |ui| {
                                                ui.vertical(|ui| {
                                                    ui.set_min_width(185.0);
                                                    ui.set_max_width(185.0);
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            egui::RichText::new(lane_name)
                                                                .size(11.0)
                                                                .strong(),
                                                        );
                                                        ui.label(
                                                            egui::RichText::new(format!(
                                                                "{}",
                                                                lane_rows.len()
                                                            ))
                                                            .size(10.0)
                                                            .color(ui.muted()),
                                                        );
                                                    });
                                                    if lane_rows.is_empty() {
                                                        ui.label(
                                                            egui::RichText::new("No rows")
                                                                .size(10.0)
                                                                .color(ui.faint()),
                                                        );
                                                    }
                                                    for &row_index in lane_rows {
                                                        let row_id = database.rows[row_index]
                                                            .id
                                                            .clone();
                                                        let drag_id = ui.make_persistent_id((
                                                            "db-kanban-card",
                                                            row_id.clone(),
                                                        ));
                                                        let mut draw_card = |ui: &mut egui::Ui| {
                                                            egui::Frame::new()
                                                                .fill(ui.surface())
                                                                .stroke(egui::Stroke::new(
                                                                    1.0,
                                                                    ui.outline(),
                                                                ))
                                                                .corner_radius(ui_corner(ui, 5))
                                                                .inner_margin(
                                                                    egui::Margin::symmetric(
                                                                        6, 5,
                                                                    ),
                                                                )
                                                                .show(ui, |ui| {
                                                                    ui.vertical(|ui| {
                                                                        ui.horizontal(|ui| {
                                                                            if !read_only {
                                                                                ui.label(
                                                                                    egui::RichText::new("⠿")
                                                                                        .size(11.0)
                                                                                        .color(ui.faint()),
                                                                                )
                                                                                .on_hover_text(
                                                                                    "Drag to another lane",
                                                                                );
                                                                            }
                                                                            ui.with_layout(
                                                                                egui::Layout::right_to_left(
                                                                                    egui::Align::Center,
                                                                                ),
                                                                                |ui| {
                                                                                    if !read_only
                                                                                        && ui
                                                                                            .small_button("×")
                                                                                            .on_hover_text(
                                                                                                "Delete row",
                                                                                            )
                                                                                            .clicked()
                                                                                    {
                                                                                        remove_row = Some(row_index);
                                                                                    }
                                                                                },
                                                                            );
                                                                        });
                                                                        database_card_fields_ui(
                                                                            ui,
                                                                            &mut database,
                                                                            row_index,
                                                                            &columns_snapshot,
                                                                            group_column.as_ref().map(
                                                                                |column| {
                                                                                    column.id.as_str()
                                                                                },
                                                                            ),
                                                                            &mut changed,
                                                                            path,
                                                                            actions,
                                                                            read_only,
                                                                        );
                                                                    });
                                                                });
                                                        };
                                                        if read_only {
                                                            draw_card(ui);
                                                        } else {
                                                            ui.dnd_drag_source(
                                                                drag_id,
                                                                row_id,
                                                                draw_card,
                                                            );
                                                        }
                                                        ui.add_space(3.0);
                                                    }
                                                });
                                            },
                                        );
                                        if !read_only {
                                            if let Some(dropped_id) = dropped {
                                                if let (Some(group_column), Some(row_index)) = (
                                                    &group_column,
                                                    database.rows.iter().position(|row| {
                                                        row.id.as_str() == dropped_id.as_str()
                                                    }),
                                                ) {
                                                    database.rows[row_index].cells.insert(
                                                        group_column.id.clone(),
                                                        serde_json::Value::String(
                                                            lane_value.clone().unwrap_or_default(),
                                                        ),
                                                    );
                                                    changed = true;
                                                }
                                            }
                                        }
                                    }
                                });
                            }
                            _ => {
                                egui::Grid::new("database-grid")
                                    .striped(true)
                                    .min_col_width(90.0)
                                    .show(ui, |ui| {
                                        for column_index in 0..database.columns.len() {
                                            let column_id =
                                                database.columns[column_index].id.clone();
                                            let mut name =
                                                database.columns[column_index].name.clone();
                                            let name_id = ui.make_persistent_id((
                                                "db-col-name",
                                                column_id.clone(),
                                            ));
                                            let name_response = ui.add(
                                                egui::TextEdit::singleline(&mut name)
                                                    .id(name_id)
                                                    .desired_width(88.0)
                                                    .font(egui::FontId::new(
                                                        11.5,
                                                        crate::brand::medium(),
                                                    ))
                                                    .frame(egui::Frame::NONE)
                                                    .interactive(!read_only)
                                                    .hint_text("Column"),
                                            );
                                            if name_response
                                                .on_hover_text("Rename column")
                                                .changed()
                                            {
                                                database.columns[column_index].name = name;
                                                changed = true;
                                            }
                                            let current_kind =
                                                database.columns[column_index].kind.clone();
                                            let can_delete = database.columns.len() > 1;
                                            let sorted_here = crate::database::sort_spec(&database)
                                                .is_some_and(|(id, _)| id == column_id);
                                            ui.menu_button(
                                                egui::RichText::new(crate::database::type_glyph(
                                                    &current_kind,
                                                ))
                                                .monospace()
                                                .size(11.0),
                                                |ui| {
                                                    ui.label(
                                                        egui::RichText::new("COLUMN TYPE")
                                                            .size(9.5)
                                                            .color(ui.faint()),
                                                    );
                                                    for kind in crate::database::DB_TYPES {
                                                        if ui
                                                            .selectable_label(
                                                                current_kind == kind,
                                                                crate::database::type_label(kind),
                                                            )
                                                            .clicked()
                                                        {
                                                            if !read_only {
                                                                column_type_request =
                                                                    Some((column_index, kind));
                                                            }
                                                            ui.close();
                                                        }
                                                    }
                                                    if matches!(
                                                        current_kind.as_str(),
                                                        "select" | "multiSelect"
                                                    ) {
                                                        ui.separator();
                                                        if ui.button("Edit options…").clicked() {
                                                            if !read_only {
                                                                actions.push(
                                                                    EditorAction::EditDatabaseOptions {
                                                                        path: path.clone(),
                                                                        column_id: column_id.clone(),
                                                                    },
                                                                );
                                                            }
                                                            ui.close();
                                                        }
                                                    }
                                                    ui.separator();
                                                    if !read_only
                                                        && ui.button("Sort ascending").clicked()
                                                    {
                                                        sort_request =
                                                            Some((column_id.clone(), Some(false)));
                                                        ui.close();
                                                    }
                                                    if !read_only
                                                        && ui.button("Sort descending").clicked()
                                                    {
                                                        sort_request =
                                                            Some((column_id.clone(), Some(true)));
                                                        ui.close();
                                                    }
                                                    if !read_only
                                                        && sorted_here
                                                        && ui.button("Clear sort").clicked()
                                                    {
                                                        sort_request =
                                                            Some((column_id.clone(), None));
                                                        ui.close();
                                                    }
                                                    ui.separator();
                                                    if ui
                                                        .add_enabled(
                                                            can_delete && !read_only,
                                                            egui::Button::new("Delete column"),
                                                        )
                                                        .clicked()
                                                    {
                                                        column_delete_request = Some(column_index);
                                                        ui.close();
                                                    }
                                                },
                                            )
                                            .response
                                            .on_hover_text(format!(
                                                "Column type: {}",
                                                crate::database::type_label(&current_kind)
                                            ));
                                        }
                                        ui.label("");
                                        ui.end_row();
                                        let columns = database.columns.clone();
                                        for &row_index in &order {
                                            for column in &columns {
                                                if database_cell_ui(
                                                    ui,
                                                    &mut database,
                                                    row_index,
                                                    column,
                                                    110.0,
                                                    path,
                                                    actions,
                                                    read_only,
                                                ) {
                                                    changed = true;
                                                }
                                            }
                                            if !read_only && ui
                                                .small_button("×")
                                                .on_hover_text("Delete row")
                                                .clicked()
                                            {
                                                remove_row = Some(row_index);
                                            }
                                            ui.end_row();
                                        }
                                    });
                            }
                        }
                    });
                });
            if let Some((column_index, kind)) = column_type_request {
                if crate::database::set_column_type(&mut database, column_index, kind) {
                    changed = true;
                }
            }
            if let Some(column_index) = column_delete_request {
                if crate::database::remove_column(&mut database, column_index) {
                    changed = true;
                }
            }
            if let Some((column_id, direction)) = sort_request {
                match direction {
                    Some(descending) => {
                        crate::database::set_sort(&mut database, Some((&column_id, descending)))
                    }
                    None => crate::database::set_sort(&mut database, None),
                }
                changed = true;
            }
            if add_date_column {
                database.columns.push(crate::database::DbColumn {
                    id: crate::database::fresh_id("date"),
                    name: "Date".to_owned(),
                    kind: "date".to_owned(),
                    options: None,
                    extra: serde_json::Map::new(),
                });
                changed = true;
            }
            if add_column {
                let number = database.columns.len() + 1;
                database.columns.push(crate::database::DbColumn {
                    id: crate::database::fresh_id("col"),
                    name: format!("Column {number}"),
                    kind: "text".to_owned(),
                    options: None,
                    extra: serde_json::Map::new(),
                });
                changed = true;
            }
            if add_row {
                let now = core_api::now_rfc3339();
                database.rows.push(crate::database::DbRow {
                    id: crate::database::fresh_id("row"),
                    cells: std::collections::BTreeMap::new(),
                    created_at: Some(now.clone()),
                    updated_at: Some(now),
                    extra: serde_json::Map::new(),
                });
                changed = true;
            }
            if let Some(row_index) = remove_row {
                if row_index < database.rows.len() {
                    database.rows.remove(row_index);
                    changed = true;
                }
            }
            if changed {
                actions.push(EditorAction::UpdateDatabase {
                    path: path.clone(),
                    data: crate::database::to_json(&database),
                });
            }
            ui.add_space(6.2);
        }
        "pageEmbed" => {
            let doc_id = attr_str(node, "docId").unwrap_or("");
            let stored = attr_str(node, "title").unwrap_or("").trim();
            if doc_id.trim().is_empty() {
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("📄  Embed a page…").size(12.5))
                            .fill(ui.surface())
                            .stroke(egui::Stroke::new(1.0, ui.outline()))
                            .corner_radius(ui_corner(ui, 8)),
                    )
                    .on_hover_text("Choose a page to embed")
                    .clicked()
                {
                    actions.push(EditorAction::EditPageEmbed(path.clone()));
                }
            } else {
                let title = if stored.is_empty() {
                    "Untitled"
                } else {
                    stored
                };
                let label = format!("📄  {}    ↗", clip_text(title, 60));
                let response = ui
                    .add_sized(
                        [ui.available_width(), 36.0],
                        egui::Button::new(egui::RichText::new(label).size(13.0))
                            .fill(ui.surface())
                            .stroke(egui::Stroke::new(1.0, ui.outline()))
                            .corner_radius(ui_corner(ui, 8)),
                    )
                    .on_hover_text(format!(
                        "Open {title} · right-click to change the embedded page"
                    ));
                if response.clicked() {
                    actions.push(EditorAction::OpenPageEmbed(doc_id.to_owned()));
                }
                response.context_menu(|ui| {
                    if ui.button("Change embedded page…").clicked() {
                        actions.push(EditorAction::EditPageEmbed(path.clone()));
                        ui.close();
                    }
                });
            }
            ui.add_space(6.0);
        }
        "toggleSummary" => {
            render_text_block(
                ui,
                node,
                path,
                actions,
                input,
                focus,
                focus_request,
                Some(16.0),
            );
            ui.add_space(2.0);
        }
        "toggleBlock" => {
            let collapsed = attr_bool(node, "collapsed").unwrap_or(false);
            ui.horizontal(|ui| {
                if ui
                    .add_sized(
                        [20.0, 20.0],
                        egui::Button::new(
                            egui::RichText::new(if collapsed { "▸" } else { "▾" }).size(14.0),
                        )
                        .frame(false),
                    )
                    .on_hover_text(if collapsed {
                        "Expand toggle"
                    } else {
                        "Collapse toggle"
                    })
                    .clicked()
                {
                    actions.push(EditorAction::ToggleToggle(path.clone()));
                }
                ui.vertical(|ui| {
                    if let Some(summary) = node.children().first() {
                        path.push(0);
                        render_block(
                            ui,
                            summary,
                            depth + 1,
                            path,
                            actions,
                            input,
                            focus,
                            focus_request,
                        );
                        path.pop();
                    }
                    if collapsed {
                        let hidden = node.children().len().saturating_sub(1);
                        if hidden > 0 {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{hidden} hidden block{}",
                                    if hidden == 1 { "" } else { "s" }
                                ))
                                .size(10.5)
                                .color(ui.faint()),
                            );
                        }
                    } else {
                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            ui.add_space(14.0);
                            ui.vertical(|ui| {
                                for (offset, child) in node.children().iter().skip(1).enumerate() {
                                    path.push(offset + 1);
                                    render_block(
                                        ui,
                                        child,
                                        depth + 1,
                                        path,
                                        actions,
                                        input,
                                        focus,
                                        focus_request,
                                    );
                                    path.pop();
                                }
                            });
                        });
                    }
                });
            });
            ui.add_space(6.0);
        }
        "video" => {
            let url = attr_str(node, "url").unwrap_or("");
            let stored_title = attr_str(node, "title").unwrap_or("").trim().to_owned();
            let host = bookmark_host(url);
            let title = if stored_title.is_empty() {
                if host.trim().is_empty() {
                    "Video".to_owned()
                } else {
                    host.clone()
                }
            } else {
                stored_title
            };
            egui::Frame::new()
                .fill(ui.surface())
                .stroke(egui::Stroke::new(1.0, ui.outline()))
                .corner_radius(ui_corner(ui, 8))
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (badge, _) =
                            ui.allocate_exact_size(egui::vec2(42.0, 30.0), egui::Sense::hover());
                        ui.painter().rect_filled(
                            badge,
                            ui_corner(ui, 6),
                            ui.accent().gamma_multiply(0.18),
                        );
                        ui.painter().text(
                            badge.center(),
                            egui::Align2::CENTER_CENTER,
                            "▶",
                            egui::FontId::new(14.0, crate::brand::bold()),
                            ui.accent(),
                        );
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new(clip_text(&title, 48))
                                    .size(13.0)
                                    .strong(),
                            );
                            ui.label(egui::RichText::new(host).size(10.5).color(ui.muted()));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if safe_bookmark_url(url).is_some()
                                && ui
                                    .button("Open")
                                    .on_hover_text("Open the video in the default browser")
                                    .clicked()
                            {
                                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }
        "bookmark" => {
            let url = attr_str(node, "url").unwrap_or("");
            let stored_title = attr_str(node, "title").unwrap_or("").trim().to_owned();
            let title = if stored_title.is_empty() {
                bookmark_display_title(url)
            } else {
                stored_title
            };
            let host = bookmark_host(url);
            egui::Frame::new()
                .fill(ui.surface())
                .stroke(egui::Stroke::new(1.0, ui.outline()))
                .corner_radius(ui_corner(ui, 8))
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (avatar, _) =
                            ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::hover());
                        let color = ui.accent();
                        ui.painter().circle_filled(
                            avatar.center(),
                            14.0,
                            color.gamma_multiply(0.18),
                        );
                        let letter = title
                            .chars()
                            .find(|ch| ch.is_alphanumeric())
                            .unwrap_or('?')
                            .to_uppercase()
                            .to_string();
                        ui.painter().text(
                            avatar.center(),
                            egui::Align2::CENTER_CENTER,
                            letter,
                            egui::FontId::new(13.0, crate::brand::bold()),
                            color,
                        );
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new(clip_text(&title, 48))
                                    .size(13.0)
                                    .strong(),
                            );
                            ui.label(egui::RichText::new(host).size(10.5).color(ui.muted()));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Edit").clicked() {
                                actions.push(EditorAction::EditBookmark(path.clone()));
                            }
                            if safe_bookmark_url(url).is_some()
                                && ui
                                    .button("Open")
                                    .on_hover_text("Open in the default browser")
                                    .clicked()
                            {
                                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }
        "callout" => {
            let kind = attr_str(node, "type").unwrap_or("info");
            let (icon, label, color) = match kind {
                "tip" => ("✦", "Tip", ui.success()),
                "warning" => ("⚠", "Warning", ui.warning()),
                "danger" => ("✕", "Danger", ui.error()),
                _ => ("ℹ", "Info", ui.accent()),
            };
            egui::Frame::new()
                .fill(color.gamma_multiply(0.10))
                .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.45)))
                .corner_radius(ui_corner(ui, 8))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(format!("{icon}  {label}"))
                                    .size(11.0)
                                    .strong()
                                    .color(color),
                            )
                            .frame(false),
                        )
                        .on_hover_text("Click to change callout type")
                        .clicked()
                    {
                        actions.push(EditorAction::CycleCallout(path.clone()));
                    }
                    for (index, child) in node.children().iter().enumerate() {
                        path.push(index);
                        render_block(
                            ui,
                            child,
                            depth + 1,
                            path,
                            actions,
                            input,
                            focus,
                            focus_request,
                        );
                        path.pop();
                    }
                });
            ui.add_space(6.0);
        }
        "blockquote" => {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    for (index, child) in node.children().iter().enumerate() {
                        path.push(index);
                        render_block(
                            ui,
                            child,
                            depth + 1,
                            path,
                            actions,
                            input,
                            focus,
                            focus_request,
                        );
                        path.pop();
                    }
                });
            });
        }
        "horizontalRule" => {
            ui.separator();
        }
        "table" => render_table(ui, node, depth, path, actions, input, focus, focus_request),
        "file" => {
            let name = attr_str(node, "name").unwrap_or("Attached file");
            let path = attr_str(node, "path").unwrap_or("");
            egui::Frame::new()
                .fill(ui.surface())
                .stroke(egui::Stroke::new(1.0, ui.outline()))
                .corner_radius(ui_corner(ui, 8))
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("📎");
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(clip_text(name, 48)).size(13.0).strong());
                            ui.label(egui::RichText::new(path).size(10.5).color(ui.muted()));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let response = ui
                                .button("Open")
                                .on_hover_text("Open with the default application");
                            if response.clicked() && !path.trim().is_empty() {
                                ui.ctx()
                                    .open_url(egui::OpenUrl::new_tab(local_file_url(path)));
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }
        "image" => {
            let alt = attr_str(node, "alt").unwrap_or("image");
            let src = attr_str(node, "src").unwrap_or("");
            if let Some(bytes) = decode_embedded_image(src) {
                let uri = embedded_image_uri(&bytes);
                let width = ui.available_width().clamp(80.0, 720.0);
                ui.add(
                    egui::Image::from_bytes(uri, bytes)
                        .max_width(width)
                        .corner_radius(6)
                        .alt_text(format!("Image: {alt}")),
                );
                if !alt.trim().is_empty() && alt != "image" {
                    ui.label(egui::RichText::new(alt).size(11.0).color(ui.muted()));
                }
            } else {
                ui.label(format!("🖼 {alt}"));
            }
        }
        "listItem" | "taskItem" | "tableRow" | "tableCell" | "tableHeader" => {
            for (index, child) in node.children().iter().enumerate() {
                path.push(index);
                render_block(ui, child, depth, path, actions, input, focus, focus_request);
                path.pop();
            }
        }
        other => {
            ui.label(egui::RichText::new(format!("[{other}]")).weak());
        }
    }
}

fn note_title_lookup(ui: &egui::Ui, doc_id: &str) -> Option<String> {
    ui.ctx()
        .data(|data| {
            data.get_temp::<std::collections::HashMap<String, String>>(egui::Id::unique(
                "app-note-titles",
            ))
        })
        .and_then(|titles| titles.get(doc_id).cloned())
}

#[allow(clippy::too_many_arguments)]
fn database_card_fields_ui(
    ui: &mut egui::Ui,
    database: &mut crate::database::DbData,
    row_index: usize,
    columns: &[crate::database::DbColumn],
    skip: Option<&str>,
    changed: &mut bool,
    path: &[usize],
    actions: &mut Vec<EditorAction>,
    read_only: bool,
) {
    for column in columns {
        if skip == Some(column.id.as_str()) {
            continue;
        }
        ui.label(
            egui::RichText::new(if column.name.trim().is_empty() {
                "Column"
            } else {
                column.name.as_str()
            })
            .size(9.5)
            .color(ui.faint()),
        );
        if database_cell_ui(
            ui, database, row_index, column, 140.0, path, actions, read_only,
        ) {
            *changed = true;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn database_cell_ui(
    ui: &mut egui::Ui,
    database: &mut crate::database::DbData,
    row_index: usize,
    column: &crate::database::DbColumn,
    width: f32,
    path: &[usize],
    actions: &mut Vec<EditorAction>,
    read_only: bool,
) -> bool {
    let Some(row) = database.rows.get(row_index) else {
        return false;
    };
    let row_id = row.id.clone();
    if column.kind == "progress" {
        let mut percent = crate::database::cell_text(row.cells.get(&column.id))
            .trim()
            .parse::<f32>()
            .unwrap_or(0.0)
            .clamp(0.0, 100.0);
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().slider_width = (width - 48.0).max(44.0);
            let response = ui.add_enabled(
                !read_only,
                egui::Slider::new(&mut percent, 0.0..=100.0).show_value(false),
            );
            ui.label(
                egui::RichText::new(format!("{:.0}%", percent))
                    .size(10.5)
                    .color(ui.muted()),
            );
            if response.changed() && !read_only {
                changed = true;
            }
        });
        if changed {
            if let Some(row) = database.rows.get_mut(row_index) {
                row.cells.insert(
                    column.id.clone(),
                    serde_json::Value::String(format!("{:.0}", percent.round())),
                );
            }
        }
        return changed;
    }
    if matches!(column.kind.as_str(), "createdAt" | "updatedAt") {
        let stored = crate::database::cell_text(row.cells.get(&column.id));
        let fallback = if column.kind == "updatedAt" {
            row.updated_at.clone()
        } else {
            row.created_at.clone()
        }
        .unwrap_or_default();
        let stamp = if stored.trim().is_empty() {
            fallback
        } else {
            stored
        };
        ui.label(
            egui::RichText::new(clip_text(&stamp, 10))
                .size(11.0)
                .color(ui.muted()),
        );
        return false;
    }
    if column.kind == "relation" {
        let doc_id = crate::database::cell_text(row.cells.get(&column.id));
        if doc_id.trim().is_empty() {
            if ui.small_button("+").on_hover_text("Link a page").clicked() {
                actions.push(EditorAction::EditDatabaseRelation {
                    path: path.to_vec(),
                    row_index,
                    column_id: column.id.clone(),
                });
            }
            return false;
        }
        let title = note_title_lookup(ui, &doc_id).unwrap_or_else(|| doc_id.clone());
        let mut changed = false;
        ui.horizontal(|ui| {
            if ui
                .link(egui::RichText::new(clip_text(&title, 16)).size(11.5))
                .on_hover_text("Open linked page")
                .clicked()
            {
                actions.push(EditorAction::OpenPageEmbed(doc_id.clone()));
            }
            if ui
                .small_button("×")
                .on_hover_text("Clear relation")
                .clicked()
            {
                changed = true;
            }
        });
        if changed {
            if let Some(row) = database.rows.get_mut(row_index) {
                row.cells
                    .insert(column.id.clone(), serde_json::Value::String(String::new()));
            }
        }
        return changed;
    }
    if matches!(column.kind.as_str(), "select" | "multiSelect") {
        let multi = column.kind == "multiSelect";
        let column_index = database
            .columns
            .iter()
            .position(|candidate| candidate.id == column.id);
        let Some(column_index) = column_index else {
            return false;
        };
        let value = database.rows[row_index].cells.get(&column.id).cloned();
        let mut current_text = if multi {
            value
                .as_ref()
                .and_then(serde_json::Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default()
        } else {
            crate::database::cell_text(value.as_ref())
        };
        let label = if current_text.trim().is_empty() {
            "+".to_owned()
        } else {
            clip_text(&current_text, 16)
        };
        if read_only {
            ui.label(
                egui::RichText::new(if current_text.trim().is_empty() {
                    "—".to_owned()
                } else {
                    clip_text(&current_text, 18)
                })
                .size(11.0)
                .color(if current_text.trim().is_empty() {
                    ui.faint()
                } else {
                    ui.paper()
                }),
            );
            return false;
        }
        let options = column.options.clone().unwrap_or_default();
        let mut changed_cell = false;
        ui.menu_button(egui::RichText::new(label).size(11.5), |ui| {
            if options.is_empty() {
                ui.label(
                    egui::RichText::new("No options yet")
                        .size(10.0)
                        .color(ui.muted()),
                );
            }
            for option in &options {
                let selected = if multi {
                    value
                        .as_ref()
                        .and_then(serde_json::Value::as_array)
                        .is_some_and(|items| {
                            items
                                .iter()
                                .any(|item| item.as_str() == Some(option.as_str()))
                        })
                } else {
                    current_text == *option
                };
                ui.horizontal(|ui| {
                    if ui.selectable_label(selected, option).clicked() {
                        crate::database::select_cell_value(
                            database,
                            row_index,
                            column_index,
                            option,
                            multi,
                        );
                        changed_cell = true;
                        ui.close();
                    }
                    if ui
                        .small_button("×")
                        .on_hover_text("Remove option")
                        .clicked()
                    {
                        crate::database::remove_select_option(database, column_index, option);
                        current_text.clear();
                        changed_cell = true;
                        ui.close();
                    }
                });
            }
            ui.separator();
            ui.label(
                egui::RichText::new("Edit options from the column menu")
                    .size(10.0)
                    .color(ui.faint()),
            );
        });
        return changed_cell;
    }
    if crate::database::is_checkbox(column) {
        let mut checked = crate::database::cell_checked(row.cells.get(&column.id));
        if ui
            .add_enabled(!read_only, egui::Checkbox::new(&mut checked, ""))
            .changed()
            && !read_only
        {
            if let Some(row) = database.rows.get_mut(row_index) {
                row.cells
                    .insert(column.id.clone(), serde_json::Value::Bool(checked));
            }
            true
        } else {
            false
        }
    } else {
        let mut text = database
            .rows
            .get(row_index)
            .and_then(|row| row.cells.get(&column.id))
            .map(|value| crate::database::cell_text(Some(value)))
            .unwrap_or_default();
        let cell_id = ui.make_persistent_id(("db-cell", row_id, column.id.clone()));
        let hint = match column.kind.as_str() {
            "date" => "YYYY-MM-DD",
            "url" => "https://…",
            "email" => "name@example.com",
            "number" => "0",
            _ => "",
        };
        let response = ui.add(
            egui::TextEdit::singleline(&mut text)
                .id(cell_id)
                .desired_width(width)
                .hint_text(hint)
                .frame(egui::Frame::NONE),
        );
        if response.changed() {
            if let Some(row) = database.rows.get_mut(row_index) {
                row.cells
                    .insert(column.id.clone(), serde_json::Value::String(text));
            }
            true
        } else {
            false
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_text_block(
    ui: &mut egui::Ui,
    node: &ProseMirrorNode,
    path: &[usize],
    actions: &mut Vec<EditorAction>,
    input: &ViewInput,
    focus: &mut ViewFocus,
    focus_request: &mut Option<NodePath>,
    size: Option<f32>,
) {
    let mut buffer = node.inline_text();
    let id = ui.make_persistent_id(("doc-text", path.to_vec()));
    let request_focus = focus_request.as_deref() == Some(path);
    if request_focus {
        // Request focus before `show`: TextEdit reads focus and input events
        // while it is being shown. Asking afterward defers activation until a
        // later frame, which can drop a fast first character after an input
        // rule changes the node's path.
        ui.memory_mut(|memory| memory.request_focus(id));
        *focus_request = None;
    }
    // A programmatic insertion (for example completing `[[` into a link)
    // pins the egui caret to the new end instead of leaving it at the old
    // char offset inside the inserted text.
    let caret_id = egui::Id::unique(("pending-caret", path.to_vec()));
    if let Some(chars) = ui.data_mut(|data| data.remove_temp::<usize>(caret_id)) {
        if let Some(mut state) = egui::widgets::text_edit::TextEditState::load(ui.ctx(), id) {
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(chars),
                )));
            state.store(ui.ctx(), id);
        }
    }
    let monospace = node.node_type == "codeBlock";
    let base_size =
        size.unwrap_or_else(|| egui::TextStyle::Body.resolve(ui.style()).size) * input.font_scale;
    let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap_width: f32| {
        let job = text_layout(
            ui,
            node,
            text.as_str(),
            wrap_width,
            size,
            monospace,
            input.font_scale,
        );
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };
    let output = egui::TextEdit::multiline(&mut buffer)
        .id(id)
        .font(egui::FontId::new(
            base_size.max(6.0),
            if monospace {
                egui::FontFamily::Monospace
            } else {
                egui::FontFamily::Proportional
            },
        ))
        .desired_width(f32::INFINITY)
        .frame(egui::Frame::NONE)
        .desired_rows(1)
        .return_key(None)
        // Keep Tab inside the editor so the list indentation command can use
        // it instead of egui moving keyboard focus to another widget.
        .event_filter(egui::EventFilter {
            tab: true,
            ..Default::default()
        })
        .layouter(&mut layouter)
        .show(ui);
    let response = output.response.response;
    // `TextEdit::multiline` turns Tab into a literal tab before we see it.
    // Outside code blocks, suppress that edit and let the document decide
    // whether Tab means table navigation or list indentation.
    let tab =
        (input.indent || input.outdent) && response.has_focus() && node.node_type != "codeBlock";
    if response.changed() && !tab {
        actions.push(EditorAction::Replace {
            path: path.to_vec(),
            text: buffer,
        });
    }
    if response.has_focus() {
        if let Some(range) = output.cursor_range {
            let start = range.primary.index.0.min(range.secondary.index.0);
            let end = range.primary.index.0.max(range.secondary.index.0);
            focus.path = Some(path.to_vec());
            focus.range = Some((start, end));
            focus.rect = Some(response.rect);
            if tab {
                actions.push(EditorAction::Tab {
                    path: path.to_vec(),
                    backwards: input.outdent,
                });
            } else {
                if input.enter {
                    actions.push(EditorAction::Split {
                        path: path.to_vec(),
                        offset: range.primary.index.0,
                    });
                }
                if input.backspace && start == 0 && end == 0 {
                    actions.push(EditorAction::MergeBackward {
                        path: path.to_vec(),
                    });
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_list(
    ui: &mut egui::Ui,
    node: &ProseMirrorNode,
    depth: usize,
    path: &mut Vec<usize>,
    actions: &mut Vec<EditorAction>,
    input: &ViewInput,
    focus: &mut ViewFocus,
    focus_request: &mut Option<NodePath>,
) {
    let ordered = node.node_type == "orderedList";
    let tasks = node.node_type == "taskList";
    let start = attr_i64(node, "start").unwrap_or(1);
    for (index, item) in node.children().iter().enumerate() {
        path.push(index);
        ui.horizontal(|ui| {
            ui.add_space(depth as f32 * 16.0);
            if tasks {
                let checked = attr_bool(item, "checked").unwrap_or(false);
                let task_label = format!("Task: {}", item.inline_text());
                let checkbox =
                    ui.add(egui::Button::new(if checked { "☑" } else { "☐" }).frame(false));
                checkbox.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::CheckBox,
                        true,
                        checked,
                        task_label.clone(),
                    )
                });
                if checkbox.clicked() {
                    actions.push(EditorAction::ToggleTask { path: path.clone() });
                }
            } else if ordered {
                ui.label(format!("{}.", start + index as i64));
            } else {
                ui.label("•");
            }
            ui.vertical(|ui| {
                for (child_index, child) in item.children().iter().enumerate() {
                    path.push(child_index);
                    render_block(
                        ui,
                        child,
                        depth + 1,
                        path,
                        actions,
                        input,
                        focus,
                        focus_request,
                    );
                    path.pop();
                }
            });
        });
        path.pop();
    }
    ui.add_space(6.0);
}

#[allow(clippy::too_many_arguments)]
fn render_table(
    ui: &mut egui::Ui,
    node: &ProseMirrorNode,
    depth: usize,
    path: &mut Vec<usize>,
    actions: &mut Vec<EditorAction>,
    input: &ViewInput,
    focus: &mut ViewFocus,
    focus_request: &mut Option<NodePath>,
) {
    ui.push_id(path.clone(), |ui| {
        let columns = node
            .children()
            .iter()
            .map(|row| row.children().len())
            .max()
            .unwrap_or(0);
        let widths: Vec<Option<f32>> = (0..columns)
            .map(|column| {
                node.children()
                    .iter()
                    .find_map(|row| {
                        row.children()
                            .get(column)
                            .and_then(crate::editor::cell_colwidth)
                    })
                    .map(|width| width as f32)
            })
            .collect();
        egui::Grid::new("table")
            .striped(true)
            .min_col_width(80.0)
            .show(ui, |ui| {
                for (row_index, row) in node.children().iter().enumerate() {
                    path.push(row_index);
                    for (cell_index, cell) in row.children().iter().enumerate() {
                        path.push(cell_index);
                        let width = widths.get(cell_index).copied().flatten();
                        ui.vertical(|ui| {
                            if let Some(width) = width {
                                ui.set_min_width(width);
                            }
                            for (child_index, child) in cell.children().iter().enumerate() {
                                path.push(child_index);
                                render_block(
                                    ui,
                                    child,
                                    depth + 1,
                                    path,
                                    actions,
                                    input,
                                    focus,
                                    focus_request,
                                );
                                path.pop();
                            }
                        });
                        path.pop();
                    }
                    path.pop();
                    ui.end_row();
                }
            });
    });
    ui.add_space(6.0);
}

fn text_layout(
    ui: &egui::Ui,
    node: &ProseMirrorNode,
    text: &str,
    wrap_width: f32,
    size: Option<f32>,
    monospace: bool,
    font_scale: f32,
) -> egui::text::LayoutJob {
    let body = egui::TextStyle::Body.resolve(ui.style());
    let base_size = size.unwrap_or(body.size) * font_scale;
    let base_font = if monospace {
        egui::FontId::monospace(base_size)
    } else {
        egui::FontId::proportional(base_size)
    };
    let base_color = if size.is_some() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;

    if text != node.inline_text() {
        job.append(
            text,
            0.0,
            egui::TextFormat {
                font_id: base_font,
                color: base_color,
                ..Default::default()
            },
        );
        return job;
    }

    for child in node.children() {
        if let Some(run) = &child.text {
            let mut format = egui::TextFormat {
                font_id: base_font.clone(),
                color: base_color,
                ..Default::default()
            };
            if let Some(marks) = &child.marks {
                for mark in marks {
                    match mark.mark_type.as_str() {
                        "bold" => {
                            if monospace {
                                // No bold mono face is shipped; keep the
                                // emphasis visible through the colour instead.
                                format.color = ui.visuals().strong_text_color();
                            } else {
                                format.font_id = egui::FontId::new(base_size, crate::brand::bold());
                            }
                        }
                        "italic" => format.italics = true,
                        "strike" => {
                            format.strikethrough = egui::Stroke::new(1.0, format.color);
                        }
                        "code" => {
                            format.font_id = egui::FontId::monospace(base_size);
                            format.background = ui.visuals().code_bg_color;
                        }
                        "link" => {
                            format.color = ui.visuals().hyperlink_color;
                            format.underline = egui::Stroke::new(1.0, format.color);
                        }
                        _ => {}
                    }
                }
            }
            job.append(run, 0.0, format);
        } else if child.node_type == "hardBreak" {
            job.append(
                "\n",
                0.0,
                egui::TextFormat {
                    font_id: base_font.clone(),
                    color: base_color,
                    ..Default::default()
                },
            );
        } else if child.node_type == "image" {
            job.append(
                "\u{FFFC}",
                0.0,
                egui::TextFormat {
                    font_id: base_font.clone(),
                    color: base_color,
                    ..Default::default()
                },
            );
        }
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANONICAL_FIXTURE: &str =
        include_str!("../../../core/core-db/tests/fixtures/block-schema-v1.json");

    #[test]
    fn replace_text_keeps_marks_and_folds_newlines() {
        let doc = ProseMirrorDoc::from_json_str(CANONICAL_FIXTURE).expect("fixture parses");
        let mut editor = Editor::new(doc);
        let path = vec![1];
        let old = editor.doc().node(&path).expect("paragraph").inline_text();
        let bold_start = old.find("bold").expect("bold word");
        let next = old.replace("bold", "BOLD");
        assert!(replace_text(&mut editor, &path, &next));
        let node = editor.doc().node(&path).expect("paragraph");
        let bold = node
            .children()
            .iter()
            .find(|child| child.text.as_deref() == Some("BOLD"))
            .expect("replacement keeps the bold run");
        assert!(bold
            .marks
            .as_ref()
            .is_some_and(|marks| marks.iter().any(|mark| mark.mark_type == "bold")));
        assert!(bold_start > 0);

        assert!(replace_text(&mut editor, &path, "line\nbreak"));
        assert!(!editor
            .doc()
            .node(&path)
            .expect("paragraph")
            .inline_text()
            .contains('\n'));
    }

    #[test]
    fn markdown_paste_converts_a_paragraph_into_blocks_and_undoes_once() {
        let mut editor = Editor::new(ProseMirrorDoc {
            node_type: "doc".to_owned(),
            content: vec![ProseMirrorNode::paragraph(vec![
                ProseMirrorNode::text_node("before", None),
            ])],
        });
        let pasted = "# Heading\n\n- [x] done\n\nSome **bold** text";
        assert!(replace_text_or_markdown_paste(
            &mut editor,
            &vec![0],
            pasted
        ));
        let doc = editor.doc();
        assert_eq!(doc.content.len(), 3);
        assert_eq!(doc.content[0].node_type, "heading");
        assert_eq!(doc.content[1].node_type, "taskList");
        assert_eq!(doc.content[2].node_type, "paragraph");
        assert!(doc.content[2].children().iter().any(|child| child
            .marks
            .as_ref()
            .is_some_and(|marks| marks.iter().any(|mark| mark.mark_type == "bold"))));
        assert!(editor.undo());
        assert_eq!(editor.doc().content.len(), 1);
        assert_eq!(editor.doc().content[0].inline_text(), "before");
        assert!(editor.redo());
        assert_eq!(editor.doc().content.len(), 3);
    }

    #[test]
    fn renders_the_canonical_fixture_headlessly() {
        let doc = ProseMirrorDoc::from_json_str(CANONICAL_FIXTURE).expect("fixture parses");
        let context = egui::Context::default();
        let input = ViewInput::default();
        let mut actions = Vec::new();
        let mut focus = ViewFocus::default();
        let mut focus_request = None;
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            let mut path = Vec::new();
            for (index, node) in doc.content.iter().enumerate() {
                path.push(index);
                render_block(
                    ui,
                    node,
                    0,
                    &mut path,
                    &mut actions,
                    &input,
                    &mut focus,
                    &mut focus_request,
                );
                path.pop();
            }
        });
        output.textures_delta.clear();
    }

    #[test]
    fn two_thousand_block_typing_latency() {
        let doc = ProseMirrorDoc {
            node_type: "doc".to_owned(),
            content: (0..2000)
                .map(|index| {
                    ProseMirrorNode::paragraph(vec![ProseMirrorNode::text_node(
                        format!("Block {index} with a short line of representative body text."),
                        None,
                    )])
                })
                .collect(),
        };
        let mut editor = Editor::new(doc);
        let path = vec![1999];
        let base = editor.doc().node(&path).expect("last block").inline_text();
        let rounds = 50;
        let started = std::time::Instant::now();
        for i in 0..rounds {
            let next = format!("{base}{i}");
            let end = next.chars().count();
            assert!(editor.replace_range(path.clone(), end - 1, end, ""));
        }
        let engine_per_edit = started.elapsed() / rounds;

        let context = egui::Context::default();
        let input = ViewInput::default();
        let mut times = Vec::new();
        for _ in 0..3 {
            let started = std::time::Instant::now();
            let mut output = context.run_ui(egui::RawInput::default(), |ui| {
                let mut path = Vec::new();
                let mut actions = Vec::new();
                let mut focus = ViewFocus::default();
                let mut focus_request = None;
                for (index, node) in editor.doc().content.iter().enumerate() {
                    path.push(index);
                    render_block(
                        ui,
                        node,
                        0,
                        &mut path,
                        &mut actions,
                        &input,
                        &mut focus,
                        &mut focus_request,
                    );
                    path.pop();
                }
            });
            output.textures_delta.clear();
            times.push(started.elapsed());
        }
        let render = times[2];
        eprintln!(
            "2000-block perf: engine/replace_range {engine_per_edit:?}, headless frames {times:?}"
        );
        assert!(engine_per_edit < std::time::Duration::from_millis(20));
        assert!(render < std::time::Duration::from_millis(500));
    }

    fn empty_doc() -> ProseMirrorDoc {
        ProseMirrorDoc {
            node_type: "doc".to_owned(),
            content: vec![ProseMirrorNode::paragraph(Vec::new())],
        }
    }

    #[test]
    fn slash_menu_only_triggers_at_the_start_of_a_paragraph() {
        let mut editor = Editor::new(empty_doc());
        let path = vec![0];
        assert!(replace_text(&mut editor, &path, "/hea"));
        let state = slash_state(&editor, &path).expect("slash state");
        assert_eq!(state.query, "hea");
        assert!(SlashCommand::ALL
            .iter()
            .any(|command| command.label().to_lowercase().contains(&state.query)));

        assert!(replace_text(&mut editor, &path, "not /hea"));
        assert!(slash_state(&editor, &path).is_none());

        // A slash in a heading is not a block command.
        let mut editor = Editor::new(empty_doc());
        editor.set_heading_level(1);
        assert!(replace_text(&mut editor, &path, "/hea"));
        assert!(slash_state(&editor, &path).is_none());
    }

    #[test]
    fn graph_layout_is_deterministic_and_finite() {
        let make = || {
            vec![
                GraphNode {
                    id: "a".to_owned(),
                    title: "A".to_owned(),
                    x: 0.0,
                    y: 0.0,
                    degree: 1,
                },
                GraphNode {
                    id: "b".to_owned(),
                    title: "B".to_owned(),
                    x: 0.0,
                    y: 0.0,
                    degree: 2,
                },
                GraphNode {
                    id: "c".to_owned(),
                    title: "C".to_owned(),
                    x: 0.0,
                    y: 0.0,
                    degree: 1,
                },
            ]
        };
        let edges = [(0, 1), (1, 2), (2, 99)];
        let mut first = make();
        let mut second = make();
        layout_graph(&mut first, &edges);
        layout_graph(&mut second, &edges);
        for (a, b) in first.iter().zip(&second) {
            assert!(a.x.is_finite() && a.y.is_finite());
            assert_eq!(a.x, b.x);
            assert_eq!(a.y, b.y);
        }
        assert_ne!(first[0].x, first[1].x);

        let mut single = vec![GraphNode {
            id: "only".to_owned(),
            title: "Only".to_owned(),
            x: 12.0,
            y: -8.0,
            degree: 0,
        }];
        layout_graph(&mut single, &[]);
        assert_eq!((single[0].x, single[0].y), (0.0, 0.0));
    }

    #[test]
    fn drag_previews_describe_the_block() {
        let heading = ProseMirrorNode {
            node_type: "heading".to_owned(),
            attrs: Some(serde_json::json!({ "level": 2 })),
            content: Some(vec![ProseMirrorNode::text_node("A section", None)]),
            marks: None,
            text: None,
        };
        let (label, snippet) = block_drag_preview(&heading);
        assert_eq!(label, "Heading 2");
        assert_eq!(snippet, "A section");

        let long =
            ProseMirrorNode::paragraph(vec![ProseMirrorNode::text_node("a".repeat(80), None)]);
        let (_, snippet) = block_drag_preview(&long);
        assert!(snippet.ends_with('…'));
        assert_eq!(snippet.chars().count(), 65);

        let (_, empty) = block_drag_preview(&ProseMirrorNode::paragraph(vec![]));
        assert_eq!(empty, "Empty block");
    }

    #[test]
    fn whiteboard_layout_helpers_measure_frames_and_mindmaps() {
        let frame = WhiteboardElement {
            id: "frame".to_owned(),
            kind: "frame".to_owned(),
            x: 0.0,
            y: 0.0,
            w: 400.0,
            h: 240.0,
            text: String::new(),
            extra: serde_json::Map::new(),
        };
        let inside = WhiteboardElement {
            id: "inside".to_owned(),
            kind: "sticky".to_owned(),
            x: 50.0,
            y: 50.0,
            w: 100.0,
            h: 80.0,
            text: String::new(),
            extra: serde_json::Map::new(),
        };
        let outside = WhiteboardElement {
            x: 380.0,
            y: 200.0,
            ..inside.clone()
        };
        assert!(whiteboard_center_inside(&inside, &frame));
        assert!(!whiteboard_center_inside(&outside, &frame));
        assert!(
            whiteboard_distance_to_segment(
                egui::pos2(5.0, 5.0),
                egui::pos2(0.0, 0.0),
                egui::pos2(10.0, 0.0)
            ) < 8.0
        );

        let parent = WhiteboardElement {
            id: "root".to_owned(),
            kind: "mm-node".to_owned(),
            x: 100.0,
            y: 80.0,
            w: 140.0,
            h: 44.0,
            text: "Root".to_owned(),
            extra: serde_json::Map::new(),
        };
        assert_eq!(mindmap_child_position(&parent, &[]), (264.0, 80.0));
        let sibling = WhiteboardElement {
            id: "child".to_owned(),
            kind: "mm-node".to_owned(),
            x: 264.0,
            y: 80.0,
            w: 140.0,
            h: 44.0,
            text: String::new(),
            extra: serde_json::Map::new(),
        };
        assert_eq!(mindmap_child_position(&parent, &[&sibling]), (264.0, 148.0));
    }

    #[test]
    fn whiteboard_presentation_and_export_helpers_work() {
        let sticky = WhiteboardElement {
            id: "sticky".to_owned(),
            kind: "sticky".to_owned(),
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 80.0,
            text: String::new(),
            extra: serde_json::Map::new(),
        };
        let bottom = WhiteboardElement {
            id: "bottom".to_owned(),
            kind: "frame".to_owned(),
            x: 50.0,
            y: 200.0,
            w: 400.0,
            h: 240.0,
            text: "Second".to_owned(),
            extra: serde_json::Map::new(),
        };
        let right = WhiteboardElement {
            id: "right".to_owned(),
            kind: "frame".to_owned(),
            x: 300.0,
            y: 0.0,
            w: 400.0,
            h: 240.0,
            text: "Right".to_owned(),
            extra: serde_json::Map::new(),
        };
        let left = WhiteboardElement {
            id: "left".to_owned(),
            kind: "frame".to_owned(),
            x: 100.0,
            y: 0.0,
            w: 400.0,
            h: 240.0,
            text: "Left".to_owned(),
            extra: serde_json::Map::new(),
        };
        let elements = vec![sticky, bottom, right, left];
        assert_eq!(whiteboard_frame_order(&elements), vec![3, 2, 1]);

        let viewport = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(800.0, 600.0));
        let (pan, zoom) = fit_frame_camera(&elements[3], viewport);
        assert!((zoom - 1.84).abs() < 0.001);
        let center = pan
            + egui::vec2(
                (elements[3].x + 200.0) * zoom,
                (elements[3].y + 120.0) * zoom,
            );
        assert!((center.x - 400.0).abs() < 0.01 && (center.y - 300.0).abs() < 0.01);

        let view = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(400.0, 240.0));
        let (pan, zoom) = fit_whiteboard_view(view, viewport);
        assert!((zoom - 2.0).abs() < 0.001);
        let mapped = whiteboard_view_screen(view, viewport, pan, zoom);
        assert!((mapped.width() - 800.0).abs() < 0.01);
        assert!((mapped.height() - 480.0).abs() < 0.01);

        let image = egui::ColorImage::filled([8, 8], egui::Color32::from_rgb(10, 20, 30));
        let crop = egui::Rect::from_min_max(egui::pos2(1.0, 1.0), egui::pos2(5.0, 4.0));
        let png = encode_whiteboard_png(&image, crop, 1.0).expect("encode png");
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
        assert_eq!(
            whiteboard_export_filename("Getting started"),
            "Getting started-whiteboard.png"
        );
        assert_eq!(
            whiteboard_export_filename("ideas/2026"),
            "ideas_2026-whiteboard.png"
        );
        assert_eq!(
            whiteboard_export_filename(" ... "),
            "whiteboard-whiteboard.png"
        );
    }

    #[test]
    fn whiteboard_resize_handles_clamp_and_move_endpoints() {
        let rect = WhiteboardElement {
            id: "rect".to_owned(),
            kind: "rect".to_owned(),
            x: 100.0,
            y: 50.0,
            w: 200.0,
            h: 100.0,
            text: String::new(),
            extra: serde_json::Map::new(),
        };
        assert_eq!(
            apply_whiteboard_resize(&rect, ResizeHandle::SouthEast, egui::pos2(350.0, 200.0)),
            (100.0, 50.0, 250.0, 150.0)
        );
        assert_eq!(
            apply_whiteboard_resize(&rect, ResizeHandle::NorthWest, egui::pos2(80.0, 20.0)),
            (80.0, 20.0, 220.0, 130.0)
        );
        assert_eq!(
            apply_whiteboard_resize(&rect, ResizeHandle::West, egui::pos2(500.0, 0.0)),
            (276.0, 50.0, 24.0, 100.0)
        );
        assert_eq!(
            apply_whiteboard_resize(&rect, ResizeHandle::North, egui::pos2(0.0, 140.0)),
            (100.0, 126.0, 200.0, 24.0)
        );
        assert_eq!(
            apply_whiteboard_resize(&rect, ResizeHandle::East, egui::pos2(50.0, 0.0)),
            (100.0, 50.0, 24.0, 100.0)
        );

        let arrow = WhiteboardElement {
            id: "arrow".to_owned(),
            kind: "arrow".to_owned(),
            x: 10.0,
            y: 20.0,
            w: 100.0,
            h: 0.0,
            text: String::new(),
            extra: serde_json::Map::new(),
        };
        assert_eq!(
            apply_whiteboard_resize(&arrow, ResizeHandle::End, egui::pos2(200.0, 100.0)),
            (10.0, 20.0, 190.0, 80.0)
        );
        assert_eq!(
            apply_whiteboard_resize(&arrow, ResizeHandle::Start, egui::pos2(210.0, -5.0)),
            (210.0, -5.0, -100.0, 25.0)
        );

        let origin = egui::pos2(0.0, 0.0);
        let positions = whiteboard_handle_positions(&rect, origin, egui::Vec2::ZERO, 1.0);
        assert_eq!(positions.len(), 8);
        assert!(positions.contains(&(ResizeHandle::NorthWest, egui::pos2(100.0, 50.0))));
        assert!(positions.contains(&(ResizeHandle::SouthEast, egui::pos2(300.0, 150.0))));
        assert_eq!(
            whiteboard_handle_at(
                &rect,
                egui::pos2(302.0, 148.0),
                origin,
                egui::Vec2::ZERO,
                1.0
            ),
            Some(ResizeHandle::SouthEast)
        );
        assert_eq!(
            whiteboard_handle_at(
                &rect,
                egui::pos2(200.0, 100.0),
                origin,
                egui::Vec2::ZERO,
                1.0
            ),
            None
        );
        let arrow_positions = whiteboard_handle_positions(&arrow, origin, egui::Vec2::ZERO, 1.0);
        assert_eq!(
            arrow_positions,
            vec![
                (ResizeHandle::Start, egui::pos2(10.0, 20.0)),
                (ResizeHandle::End, egui::pos2(110.0, 20.0)),
            ]
        );
    }

    #[test]
    fn whiteboard_drag_create_geometry_and_defaults_work() {
        assert_eq!(
            apply_whiteboard_create("rect", egui::pos2(200.0, 150.0), egui::pos2(120.0, 90.0)),
            (120.0, 90.0, 80.0, 60.0)
        );
        assert_eq!(
            apply_whiteboard_create("arrow", egui::pos2(100.0, 100.0), egui::pos2(40.0, 160.0)),
            (100.0, 100.0, -60.0, 60.0)
        );
        assert_eq!(
            whiteboard_default_element("sticky"),
            (180.0, 120.0, "New note")
        );
        assert_eq!(whiteboard_default_element("rect"), (160.0, 100.0, ""));
        assert_eq!(whiteboard_default_element("frame"), (400.0, 240.0, "Frame"));
        assert_eq!(whiteboard_default_element("embed"), (220.0, 56.0, ""));
        assert_eq!(whiteboard_default_element("mm-node"), (140.0, 44.0, "Idea"));
        assert_eq!(whiteboard_tool_label("mm-node"), "Mind map");
        assert_eq!(whiteboard_tool_label("unknown"), "Select");

        let arrow = WhiteboardElement {
            id: "arrow".to_owned(),
            kind: "arrow".to_owned(),
            x: 100.0,
            y: 100.0,
            w: -60.0,
            h: 60.0,
            text: String::new(),
            extra: serde_json::Map::new(),
        };
        let origin = egui::pos2(0.0, 0.0);
        assert_eq!(
            whiteboard_arrow_points(&arrow, origin, egui::Vec2::ZERO, 1.0),
            (egui::pos2(100.0, 100.0), egui::pos2(40.0, 160.0))
        );
        assert_eq!(
            whiteboard_bounds(&[arrow]),
            Some(egui::Rect::from_min_max(
                egui::pos2(40.0, 100.0),
                egui::pos2(100.0, 160.0)
            ))
        );
    }

    #[test]
    fn mindmap_subtree_delete_drag_helpers_and_tidy_layout() {
        let node = |id: &str, x: f32, y: f32, parent: Option<&str>| {
            let mut extra = serde_json::Map::new();
            if let Some(parent) = parent {
                extra.insert(
                    "parentId".to_owned(),
                    serde_json::Value::String(parent.to_owned()),
                );
            }
            WhiteboardElement {
                id: id.to_owned(),
                kind: "mm-node".to_owned(),
                x,
                y,
                w: 140.0,
                h: 44.0,
                text: id.to_owned(),
                extra,
            }
        };
        let mut nodes = vec![
            node("root", 0.0, 0.0, None),
            node("other", 1000.0, 50.0, None),
            node("child1", 300.0, 100.0, Some("root")),
            node("child2", 300.0, 300.0, Some("root")),
            node("grandchild", 600.0, 50.0, Some("child1")),
        ];
        let mut descendants = mindmap_descendant_ids(&nodes, "root");
        descendants.sort();
        assert_eq!(descendants, vec!["child1", "child2", "grandchild"]);

        assert!(align_mindmap(&mut nodes, Some("root")));
        let by_id = |nodes: &[WhiteboardElement], id: &str| {
            nodes
                .iter()
                .find(|element| element.id == id)
                .expect("node")
                .clone()
        };
        let child1 = by_id(&nodes, "child1");
        let child2 = by_id(&nodes, "child2");
        let grandchild = by_id(&nodes, "grandchild");
        let other = by_id(&nodes, "other");
        assert_eq!((child1.x, child1.y), (164.0, -34.0));
        assert_eq!((child2.x, child2.y), (164.0, 34.0));
        assert_eq!((grandchild.x, grandchild.y), (328.0, -34.0));
        assert_eq!((other.x, other.y), (1000.0, 50.0));
        assert!(!align_mindmap(&mut nodes, Some("root")));

        let child2_index = nodes
            .iter()
            .position(|element| element.id == "child2")
            .unwrap();
        nodes[child2_index].x += 80.0;
        assert!(align_mindmap(&mut nodes, Some("child2")));
        assert_eq!(by_id(&nodes, "child2").x, 164.0);

        let mut copy = nodes.clone();
        remove_whiteboard_element(&mut copy, "child1");
        assert!(!copy.iter().any(|element| element.id == "child1"));
        assert!(!copy.iter().any(|element| element.id == "grandchild"));
        assert!(copy.iter().any(|element| element.id == "child2"));
        assert!(copy.iter().any(|element| element.id == "root"));
        let mut root_copy = nodes.clone();
        remove_whiteboard_element(&mut root_copy, "root");
        assert!(!root_copy.iter().any(|element| element.id == "root"));
        assert!(!root_copy.iter().any(|element| element.id == "child2"));
        assert!(root_copy.iter().any(|element| element.id == "other"));
    }

    #[test]
    fn monochrome_desaturation_is_neutral() {
        let gray = crate::brand::grayscale(egui::Color32::from_rgb(200, 100, 50));
        assert_eq!(gray.r(), gray.g());
        assert_eq!(gray.g(), gray.b());
        assert!((gray.r() as i32 - 122).abs() <= 2);
        let accent = crate::brand::grayscale(crate::brand::ACCENT);
        assert!(accent.r() == accent.g() && accent.g() == accent.b());
    }

    #[test]
    fn markdown_import_and_export_names_are_safe() {
        assert_eq!(
            export_markdown_filename("Project ideas"),
            "Project ideas.md"
        );
        assert_eq!(export_markdown_filename("a/b"), "a_b.md");
        assert_eq!(export_markdown_filename("   "), "note.md");
        assert_eq!(
            imported_note_title(std::path::Path::new("/tmp/My Note.md")),
            "My Note"
        );
        assert_eq!(
            imported_note_title(std::path::Path::new("")),
            "Imported note"
        );
    }

    #[test]
    fn bookmark_urls_are_normalized_and_restricted() {
        assert_eq!(
            normalize_bookmark_url("example.com/path"),
            Ok("https://example.com/path".to_owned())
        );
        assert_eq!(
            normalize_bookmark_url(" http://localhost:8080/x "),
            Ok("http://localhost:8080/x".to_owned())
        );
        assert!(normalize_bookmark_url("").is_err());
        assert!(normalize_bookmark_url("file:///etc/passwd").is_err());
        assert!(normalize_bookmark_url("https://exa mple.com").is_err());
        assert!(
            normalize_bookmark_url(&format!("https://example.com/{}", "a".repeat(2100))).is_err()
        );
        assert!(safe_bookmark_url("javascript:alert(1)").is_none());
        assert_eq!(bookmark_host("https://www.example.com/a/b"), "example.com");
        assert_eq!(
            bookmark_display_title("https://example.com/x"),
            "example.com"
        );
    }

    #[test]
    fn insertion_nodes_have_the_expected_shape() {
        let heading = empty_block_node(SlashCommand::Heading2).expect("heading node");
        assert_eq!(heading.node_type, "heading");
        assert_eq!(
            heading
                .attrs
                .as_ref()
                .and_then(|attrs| attrs.get("level"))
                .and_then(serde_json::Value::as_u64),
            Some(2)
        );

        let task = empty_block_node(SlashCommand::TaskList).expect("task list node");
        assert_eq!(task.node_type, "taskList");
        assert_eq!(task.children()[0].node_type, "taskItem");
        assert_eq!(
            task.children()[0]
                .attrs
                .as_ref()
                .and_then(|attrs| attrs.get("checked"))
                .and_then(serde_json::Value::as_bool),
            Some(false)
        );
        assert_eq!(task.children()[0].children()[0].node_type, "paragraph");
        assert!(empty_block_node(SlashCommand::CodeBlock).is_some());
        let callout = empty_block_node(SlashCommand::Callout).expect("callout node");
        assert_eq!(callout.node_type, "callout");
        assert_eq!(
            callout
                .attrs
                .as_ref()
                .and_then(|attrs| attrs.get("type"))
                .and_then(serde_json::Value::as_str),
            Some("info")
        );
        assert_eq!(callout.children()[0].node_type, "paragraph");
        let toggle = empty_block_node(SlashCommand::ToggleBlock).expect("toggle node");
        assert_eq!(toggle.node_type, "toggleBlock");
        assert_eq!(toggle.children()[0].node_type, "toggleSummary");
        assert_eq!(toggle.children()[1].node_type, "paragraph");
        assert!(empty_block_node(SlashCommand::Table).is_none());
        assert!(empty_block_node(SlashCommand::PageEmbed).is_none());
        assert!(empty_block_node(SlashCommand::PageLink).is_some());
        assert!(empty_block_node(SlashCommand::Image).is_none());
        assert!(empty_block_node(SlashCommand::Video).is_none());
        assert!(empty_block_node(SlashCommand::File).is_none());
        assert!(empty_block_node(SlashCommand::Database).is_none());
    }

    #[test]
    fn built_in_templates_are_valid_documents() {
        for template in NoteTemplate::ALL {
            let Some(content) = template.content() else {
                continue;
            };
            let doc = ProseMirrorDoc::from_json_str(&content.to_string())
                .unwrap_or_else(|error| panic!("{} template: {error}", template.label()));
            assert!(
                !doc.content.is_empty(),
                "{} template has content",
                template.label()
            );
        }
        assert!(NoteTemplate::Blank.content().is_none());
    }

    #[test]
    fn list_row_helpers_truncate_and_ignore_bad_dates() {
        assert_eq!(clip_text("abcdef", 4), "abc…");
        assert_eq!(clip_text("abc", 4), "abc");
        assert_eq!(time_ago("not a timestamp"), "");
    }

    #[test]
    fn command_palette_and_view_settings_parse_expected_values() {
        assert!(palette_matches("Open page · Getting started", "started"));
        assert!(palette_matches("Lock vault", "LOCK"));
        assert!(!palette_matches("New note", "archive"));
        assert!(palette_matches("New note", ""));
        assert_eq!(NoteLayout::parse("gallery"), NoteLayout::Gallery);
        assert_eq!(NoteLayout::parse("bogus"), NoteLayout::List);
        assert_eq!(NoteLayout::parse("icons"), NoteLayout::Icons);
        assert_eq!(NoteSort::parse("title"), NoteSort::Title);
        assert_eq!(NoteSort::parse("bogus"), NoteSort::Updated);
    }

    #[test]
    fn first_character_after_a_list_input_rule_is_not_dropped() {
        let context = egui::Context::default();
        let mut editor = Editor::new(empty_doc());
        let mut actions = Vec::new();
        let mut focus = ViewFocus::default();
        let mut focus_request = Some(vec![0]);
        let input = ViewInput::default();
        let mut first_frame = context.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Text("- ".to_owned())],
                ..Default::default()
            },
            |ui| {
                let mut path = vec![0];
                render_block(
                    ui,
                    &editor.doc().content[0],
                    0,
                    &mut path,
                    &mut actions,
                    &input,
                    &mut focus,
                    &mut focus_request,
                );
            },
        );
        first_frame.textures_delta.clear();
        let Some(EditorAction::Replace { path, text }) = actions.pop() else {
            panic!("the focused paragraph should receive the marker input");
        };
        assert_eq!(text, "- ");
        assert!(replace_text(&mut editor, &path, &text));
        assert_eq!(editor.doc().content[0].node_type, "bulletList");
        let new_path = editor.selection().path.clone();

        let mut next_actions = Vec::new();
        let mut focus_request = Some(new_path.clone());
        let mut second_frame = context.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Text("L".to_owned())],
                ..Default::default()
            },
            |ui| {
                let mut path = Vec::new();
                for (index, node) in editor.doc().content.iter().enumerate() {
                    path.push(index);
                    render_block(
                        ui,
                        node,
                        0,
                        &mut path,
                        &mut next_actions,
                        &input,
                        &mut focus,
                        &mut focus_request,
                    );
                    path.pop();
                }
            },
        );
        second_frame.textures_delta.clear();
        assert!(
            next_actions.iter().any(|action| matches!(
                action,
                EditorAction::Replace { path, text } if *path == new_path && text == "L"
            )),
            "the replacement text must reach the newly focused list-item widget in this frame"
        );
    }

    #[test]
    fn markdown_input_rules_convert_an_empty_paragraph() {
        let path = vec![0];
        let mut editor = Editor::new(empty_doc());
        assert!(replace_text(&mut editor, &path, "# "));
        let block = &editor.doc().content[0];
        assert_eq!(block.node_type, "heading");
        assert_eq!(attr_i64(block, "level"), Some(1));

        let mut editor = Editor::new(empty_doc());
        assert!(replace_text(&mut editor, &path, "- "));
        assert_eq!(editor.doc().content[0].node_type, "bulletList");

        let mut editor = Editor::new(empty_doc());
        assert!(replace_text(&mut editor, &path, "[] "));
        assert_eq!(editor.doc().content[0].node_type, "taskList");

        // A marker in the middle of existing text is not an input rule.
        let mut editor = Editor::new(ProseMirrorDoc {
            node_type: "doc".to_owned(),
            content: vec![ProseMirrorNode::paragraph(vec![ProseMirrorNode {
                node_type: "text".to_owned(),
                attrs: None,
                content: None,
                marks: None,
                text: Some("hi".to_owned()),
            }])],
        });
        assert!(replace_text(&mut editor, &path, "hi - "));
        assert_eq!(editor.doc().content[0].node_type, "paragraph");
    }

    #[test]
    fn bold_marks_use_the_bold_face() {
        let node = ProseMirrorNode {
            node_type: "paragraph".to_owned(),
            attrs: None,
            content: Some(vec![ProseMirrorNode {
                node_type: "text".to_owned(),
                attrs: None,
                content: None,
                marks: Some(vec![ProseMirrorMark::new("bold")]),
                text: Some("strong".to_owned()),
            }]),
            marks: None,
            text: None,
        };
        let context = egui::Context::default();
        let mut job = None;
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            job = Some(text_layout(ui, &node, "strong", 400.0, None, false, 1.0));
        });
        output.textures_delta.clear();
        let job = job.expect("layout job");
        assert!(
            job.sections.iter().any(|section| matches!(
                &section.format.font_id.family,
                egui::FontFamily::Name(name) if name.as_ref() == "enclave-sans-bold"
            )),
            "a bold run is laid out in the bold face, not recoloured regular text"
        );
    }

    #[test]
    fn whiteboard_round_trip_preserves_fields_it_does_not_render() {
        let source = serde_json::json!({
            "camera": { "x": 4.0, "y": 8.0, "zoom": 1.0 },
            "elements": [{
                "id": "mm-1",
                "type": "mm-node",
                "x": 12.0,
                "y": 24.0,
                "w": 120.0,
                "h": 40.0,
                "text": "Branch",
                "parentId": "root",
                "docId": "doc-9"
            }]
        });
        let doc: WhiteboardDoc = serde_json::from_value(source).expect("old whiteboard parses");
        let saved = serde_json::to_value(&doc).expect("whiteboard serialises");
        assert_eq!(saved["elements"][0]["parentId"], "root");
        assert_eq!(saved["elements"][0]["docId"], "doc-9");
        assert_eq!(saved["elements"][0]["type"], "mm-node");
        assert_eq!(saved["camera"]["x"], 4.0);
    }

    #[test]
    fn file_picker_lists_directories_first_and_filters_by_purpose() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
        std::fs::write(dir.path().join("note.md"), "hello").expect("write md");
        std::fs::write(dir.path().join("image.png"), [0u8; 4]).expect("write png");
        std::fs::write(dir.path().join("photo.jpg"), [0u8; 4]).expect("write jpg");
        std::fs::write(dir.path().join("anim.gif"), [0u8; 4]).expect("write gif");
        std::fs::write(dir.path().join("pic.webp"), [0u8; 4]).expect("write webp");
        std::fs::write(dir.path().join("backup.db"), b"encrypted").expect("write db");
        std::fs::write(dir.path().join("backup.enclave"), b"container").expect("write container");
        std::fs::write(dir.path().join(".hidden.db"), b"hidden").expect("write hidden");

        let markdown =
            read_picker_entries(dir.path(), FilePickerPurpose::ImportMarkdown).expect("entries");
        let names: Vec<&str> = markdown.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, ["sub", "note.md"]);
        assert!(markdown[0].is_dir);
        assert!(!markdown[1].is_dir);

        let backups =
            read_picker_entries(dir.path(), FilePickerPurpose::RestoreBackup).expect("entries");
        let names: Vec<&str> = backups.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, ["sub", "backup.db", "backup.enclave"]);
        assert!(!names.contains(&".hidden.db"));

        let images = read_picker_entries(dir.path(), FilePickerPurpose::InsertImage { after: 0 })
            .expect("entries");
        let names: Vec<&str> = images.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(
            names,
            ["sub", "anim.gif", "image.png", "photo.jpg", "pic.webp"]
        );

        std::fs::write(dir.path().join("report.pdf"), b"%PDF-1.4").expect("write pdf");
        let attachments =
            read_picker_entries(dir.path(), FilePickerPurpose::InsertAttachment { after: 0 })
                .expect("entries");
        let names: Vec<&str> = attachments
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "sub",
                "anim.gif",
                "backup.db",
                "backup.enclave",
                "image.png",
                "note.md",
                "photo.jpg",
                "pic.webp",
                "report.pdf"
            ],
            "the attachment picker shows every regular file"
        );
        assert_eq!(
            decode_embedded_image(&format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(b"\x89PNG\r\n\x1a\nproof")
            )),
            Some(b"\x89PNG\r\n\x1a\nproof".to_vec())
        );
        assert_eq!(embedded_image_uri(b"same"), embedded_image_uri(b"same"));
        assert_ne!(embedded_image_uri(b"a"), embedded_image_uri(b"b"));
    }

    #[test]
    fn embedded_images_detect_and_validate_raster_formats() {
        let png = b"\x89PNG\r\n\x1a\nrest";
        let jpeg = b"\xFF\xD8\xFF\xE0rest";
        let gif = b"GIF89aproof";
        let webp = b"RIFF\x00\x00\x00\x00WEBPproof";
        assert_eq!(detect_embedded_image_mime(png), Some("image/png"));
        assert_eq!(detect_embedded_image_mime(jpeg), Some("image/jpeg"));
        assert_eq!(detect_embedded_image_mime(gif), Some("image/gif"));
        assert_eq!(detect_embedded_image_mime(webp), Some("image/webp"));
        assert_eq!(detect_embedded_image_mime(b"GIF87ap"), Some("image/gif"));
        assert!(detect_embedded_image_mime(b"<svg></svg>").is_none());
        assert!(detect_embedded_image_mime(b"RIFF\x00\x00\x00\x00WAVE").is_none());
        assert!(is_image_extension("jpeg"));
        assert!(is_image_extension("webp"));
        assert!(!is_image_extension("svg"));

        let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
        for (mime, bytes) in [
            ("image/png", png.as_slice()),
            ("image/jpeg", jpeg.as_slice()),
            ("image/gif", gif.as_slice()),
            ("image/webp", webp.as_slice()),
        ] {
            let uri = format!("data:{mime};base64,{}", encode(bytes));
            assert_eq!(decode_embedded_image(&uri), Some(bytes.to_vec()));
        }
        // A mismatched MIME label or unsupported type is refused.
        assert!(
            decode_embedded_image(&format!("data:image/png;base64,{}", encode(jpeg))).is_none()
        );
        assert!(
            decode_embedded_image(&format!("data:image/svg+xml;base64,{}", encode(b"<svg/>")))
                .is_none()
        );
        assert!(decode_embedded_image("data:image/jpeg;base64,!!!").is_none());
    }

    #[test]
    fn page_icon_images_validate_and_encode() {
        let png = b"\x89PNG\r\n\x1a\nicon";
        let uri = page_icon_data_uri(png).expect("png icon");
        assert!(uri.starts_with("data:image/png;base64,"));
        assert!(is_custom_icon(&uri));
        assert_eq!(decode_embedded_image(&uri), Some(png.to_vec()));
        let jpeg = b"\xFF\xD8\xFF\xE0icon";
        assert!(page_icon_data_uri(jpeg)
            .expect("jpeg icon")
            .starts_with("data:image/jpeg;base64,"));
        assert!(page_icon_data_uri(b"<svg></svg>").is_err());
        assert!(page_icon_data_uri(&vec![0u8; MAX_PAGE_ICON_BYTES + 1]).is_err());
        assert!(!is_custom_icon("🎯"));
        assert!(page_icon_image("🎯", 20.0).is_none());
        assert!(page_icon_image(&uri, 20.0).is_some());
    }

    #[test]
    fn clipboard_rgb_images_encode_to_png_and_reject_bad_data() {
        let rgb = [255u8, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
        let png = rgb_image_to_png(2, 2, &rgb).expect("encode png");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let uri = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&png)
        );
        let decoded = decode_embedded_image(&uri).expect("decode data uri");
        assert_eq!(decoded, png);
        assert!(rgb_image_to_png(2, 2, &rgb[..6]).is_err());
        assert!(encode_rgba_png(0, 2, &[]).is_err());
    }

    #[test]
    fn page_link_trigger_finds_open_links_at_the_caret() {
        assert_eq!(
            page_link_trigger("See [[proj", 10),
            Some((4, "proj".to_owned()))
        );
        assert_eq!(page_link_trigger("[[", 2), Some((0, String::new())));
        assert_eq!(page_link_trigger("é[[x", 4), Some((1, "x".to_owned())));
        assert_eq!(page_link_trigger("[[a] closed", 11), None);
        assert_eq!(page_link_trigger("[[a [b", 6), None);
        assert_eq!(page_link_trigger("no link", 7), None);
        assert_eq!(page_link_trigger("[[abc", 3), Some((0, "a".to_owned())));
    }

    #[test]
    fn page_link_matches_filter_by_title_and_cap_at_eight() {
        let notes: Vec<NoteSummary> = (0..10)
            .map(|index| NoteSummary {
                id: format!("n{index}"),
                title: if index == 0 {
                    String::new()
                } else {
                    format!("Project {index}")
                },
                preview: String::new(),
                emoji: None,
                is_favorite: false,
                folder_id: None,
                tags: Vec::new(),
                created_at: String::new(),
                updated_at: String::new(),
            })
            .collect();
        let project = page_link_matches(&notes, "PROJECT");
        assert_eq!(project.len(), 8);
        assert_eq!(project[0].id, "n1");
        assert_eq!(page_link_matches(&notes, "untitled")[0].id, "n0");
        assert_eq!(page_link_matches(&notes, "missing").len(), 0);
    }

    #[test]
    fn inserting_a_page_link_replaces_the_trigger_and_moves_the_caret() {
        let mut editor = Editor::new(empty_doc());
        assert!(replace_text(&mut editor, &vec![0], "See [[proj"));
        // The trigger begins at char 4 and ends at the caret (char 10).
        assert!(editor.replace_range(vec![0], 4, 10, "[[Project]] "));
        assert_eq!(editor.doc().content[0].inline_text(), "See [[Project]] ");
        assert_eq!(editor.selection().head, 16);
        assert!(editor.undo());
        assert_eq!(editor.doc().content[0].inline_text(), "See [[proj");
    }

    #[test]
    fn emoji_catalog_finds_presets_and_keywords() {
        let all = filter_emojis("", 1000);
        assert!(
            all.len() >= 100,
            "catalog has enough entries: {}",
            all.len()
        );
        for preset in ["📄", "📝", "✅", "💡", "🎯", "📚", "🧠", "🔥", "📌", "🔒"]
        {
            assert!(all.contains(&preset), "missing preset {preset}");
        }
        assert!(filter_emojis("idea", 10).contains(&"💡"));
        assert!(filter_emojis("  CHECK ", 10).contains(&"✅"));
        assert!(filter_emojis("travel", 100).contains(&"✈"));
        assert!(filter_emojis("💡", 10) == vec!["💡"]);
        assert!(filter_emojis("zzzz-no-such-emoji", 10).is_empty());
        assert_eq!(filter_emojis("", 5).len(), 5);
        assert_eq!(filter_emojis("", 1000).len(), all.len());
    }

    #[test]
    fn attachment_nodes_and_local_file_urls_are_well_formed() {
        assert_eq!(
            local_file_url("/tmp/a b/report.pdf"),
            "file:///tmp/a%20b/report.pdf"
        );
        assert_eq!(
            local_file_url(r"C:\Users\me\My Docs\a.pdf"),
            "file:///C:/Users/me/My%20Docs/a.pdf"
        );
        let node = attachment_node("report.pdf", "/data/attachments/d1/report.pdf");
        assert_eq!(node.node_type, "file");
        assert_eq!(attr_str(&node, "name"), Some("report.pdf"));
        assert_eq!(
            attr_str(&node, "path"),
            Some("/data/attachments/d1/report.pdf")
        );
        let preview = block_drag_preview(&node);
        assert_eq!(preview.0, "File attachment");
        assert!(preview.1.contains("report.pdf"));
    }

    #[test]
    fn folder_tree_helpers_order_nest_and_block_cycles() {
        let folders = vec![
            FolderSummary {
                id: "root".to_owned(),
                name: "Projects".to_owned(),
                parent_id: None,
            },
            FolderSummary {
                id: "child-b".to_owned(),
                name: "beta".to_owned(),
                parent_id: Some("root".to_owned()),
            },
            FolderSummary {
                id: "child-a".to_owned(),
                name: "Alpha".to_owned(),
                parent_id: Some("root".to_owned()),
            },
            FolderSummary {
                id: "grand".to_owned(),
                name: "2026".to_owned(),
                parent_id: Some("child-a".to_owned()),
            },
            FolderSummary {
                id: "other".to_owned(),
                name: "Personal".to_owned(),
                parent_id: None,
            },
        ];
        let order: Vec<(&str, usize)> = folder_tree_order(&folders)
            .into_iter()
            .map(|(index, depth)| (folders[index].id.as_str(), depth))
            .collect();
        assert_eq!(
            order,
            vec![
                ("other", 0),
                ("root", 0),
                ("child-a", 1),
                ("grand", 2),
                ("child-b", 1),
            ],
            "children sort by name at each level and stay under their parent"
        );
        let descendants = folder_descendants(&folders, "root");
        assert!(descendants.contains("root"));
        assert!(descendants.contains("child-a"));
        assert!(descendants.contains("grand"));
        assert!(descendants.contains("child-b"));
        assert!(!descendants.contains("other"));
        assert_eq!(folder_path(&folders, "grand"), "Projects / Alpha / 2026");
        assert_eq!(folder_path(&folders, "personal"), "Folder");

        // A broken parent reference or cycle does not loop forever.
        let cyclic = vec![
            FolderSummary {
                id: "a".to_owned(),
                name: "A".to_owned(),
                parent_id: Some("b".to_owned()),
            },
            FolderSummary {
                id: "b".to_owned(),
                name: "B".to_owned(),
                parent_id: Some("a".to_owned()),
            },
            FolderSummary {
                id: "c".to_owned(),
                name: "C".to_owned(),
                parent_id: Some("missing".to_owned()),
            },
        ];
        assert_eq!(folder_tree_order(&cyclic).len(), 3);
        assert_eq!(folder_path(&cyclic, "c"), "C");
        assert!(!folder_path(&cyclic, "a").is_empty());
    }
}
