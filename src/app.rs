//! Application state, document lifecycle and every user action.
//!
//! Rendering lives in `view.rs`, `library.rs` and `dialogs.rs`; they push
//! [`Action`]s which are applied here after the frame's widgets are drawn.

use crate::fileio::{self, SaveError};
use crate::find;
use crate::ipc;
use crate::markdown::Block;
use crate::outline;
use crate::settings::{Settings, ThemeMode, ViewMode};
use crate::store::{self, DraftRecord, SnippetRecord, Store, TemplateRecord};
use crate::text;
use crate::theme::{self, Palette};
use egui::text::{CCursor, CCursorRange};
use egui::{Id, Key, KeyboardShortcut, Modifiers};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant, SystemTime};

pub enum Waiter {
    /// Another process is blocked in `promptpad --wait` on this document.
    Remote { token: u64, done: Sender<bool> },
    /// This process itself was started with `--wait`.
    Local,
}

pub struct Doc {
    pub record: DraftRecord,
    /// Live text. CRLF files are edited as LF when that round-trips exactly.
    pub text: String,
    /// The text as last saved to (or read from) the file; empty for new drafts.
    pub baseline: String,
    pub crlf: bool,
    pub revision: u64,
    pub backed_up: u64,
    pub changed_externally: bool,
    pub external_dismissed: bool,
    pub waiter: Option<Waiter>,
    pub disk_stamp: Option<(SystemTime, u64)>,
    /// Last known selection as char indices (start, end), ordered.
    pub selection: (usize, usize),
}

impl Doc {
    pub fn dirty(&self) -> bool {
        self.text != self.baseline
    }

    pub fn disk_text(&self) -> String {
        if self.crlf { self.text.replace('\n', "\r\n") } else { self.text.clone() }
    }

    pub fn title(&self) -> String {
        match &self.record.path {
            Some(path) => {
                path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
            }
            None => text::derive_title(&self.text),
        }
    }

    pub fn editor_id(&self) -> Id {
        Id::unique(("prompt-editor", &self.record.id))
    }

    pub fn caret_byte(&self) -> usize {
        text::char_to_byte(&self.text, self.selection.1.max(self.selection.0))
    }

    pub fn selection_bytes(&self) -> (usize, usize) {
        (text::char_to_byte(&self.text, self.selection.0), text::char_to_byte(&self.text, self.selection.1))
    }

    fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
        std::fs::metadata(path).ok().and_then(|m| Some((m.modified().ok()?, m.len())))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionAction {
    Select,
    Copy,
    Duplicate,
    MoveUp,
    MoveDown,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    NewPrompt,
    Open,
    Save,
    SaveAs,
    SaveAndReturn,
    CancelWait,
    CloseCurrent,
    CloseTab(usize),
    SwitchTo(usize),
    Find,
    Replace,
    FindNext,
    FindPrevious,
    ReplaceOne,
    ReplaceAll,
    CloseFind,
    CopyAll,
    Format(&'static str, &'static str),
    TurnInto(&'static str),
    Section(SectionAction),
    Outline,
    JumpTo(usize),
    View(ViewMode),
    ToggleWrap,
    ToggleWidth,
    ToggleMonospace,
    TextSize(f32),
    LineSpacing(f32),
    Theme(ThemeMode),
    ToggleLibrary,
    Snippets,
    InsertSnippet(String),
    CreateSnippet,
    ImportSnippet,
    ExportSnippet(String),
    RemoveSnippet(String),
    AgentFiles,
    OpenAgentFile(PathBuf, bool),
    AddAgentFolder,
    RemoveAgentFolder(PathBuf),
    Palette,
    QuickSwitch,
    Checkpoint,
    Checkpoints,
    RestoreCheckpoint(i64),
    ClearHistory,
    ConfirmClearHistory,
    ReloadFromDisk,
    KeepMine,
    Overwrite(String),
    OpenDraft(String),
    OpenTemplate(String),
    SaveAsTemplate,
    NewFolder,
    RenameFolder(String),
    DeleteFolder(String),
    ToggleStar(String),
    DuplicateDraft(String),
    DeleteDraft(String),
    ConfirmDeleteDraft(String),
    DeleteTemplate(String),
    MoveToFolder { id: String, template: bool, folder: Option<String> },
    SubmitInput,
    QuitAnyway,
}

pub struct Command {
    pub label: &'static str,
    pub group: &'static str,
    pub shortcut: Option<KeyboardShortcut>,
    pub action: Action,
}

const fn sc(modifiers: Modifiers, key: Key) -> Option<KeyboardShortcut> {
    Some(KeyboardShortcut::new(modifiers, key))
}

const CMD: Modifiers = Modifiers::COMMAND;
const CMD_SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::COMMAND };
const CMD_ALT: Modifiers = Modifiers { alt: true, ..Modifiers::COMMAND };

/// Every command, in menu order. Menus, the palette and shortcuts all read this list.
pub fn commands() -> Vec<Command> {
    use Action as A;
    let c = |group, label, shortcut, action| Command { label, group, shortcut, action };
    vec![
        c("File", "New prompt", sc(CMD, Key::N), A::NewPrompt),
        c("File", "Open…", sc(CMD, Key::O), A::Open),
        c("File", "Save", sc(CMD, Key::S), A::Save),
        c("File", "Save As…", sc(CMD_SHIFT, Key::S), A::SaveAs),
        c("File", "Save and return", sc(CMD_SHIFT, Key::Enter), A::SaveAndReturn),
        c("File", "Close prompt", sc(CMD, Key::W), A::CloseCurrent),
        c("Edit", "Find…", sc(CMD, Key::F), A::Find),
        c("Edit", "Find and replace…", sc(CMD_ALT, Key::F), A::Replace),
        c("Edit", "Find next", sc(CMD, Key::G), A::FindNext),
        c("Edit", "Find previous", sc(CMD_SHIFT, Key::G), A::FindPrevious),
        c("Edit", "Copy entire prompt", sc(CMD, Key::Enter), A::CopyAll),
        c("Edit", "Bold", sc(CMD, Key::B), A::Format("**", "**")),
        c("Edit", "Italic", sc(CMD, Key::I), A::Format("*", "*")),
        c("Edit", "Underline", sc(CMD, Key::U), A::Format("<u>", "</u>")),
        c("Edit", "Inline code", sc(CMD, Key::E), A::Format("`", "`")),
        c("Edit", "Turn into heading 1", None, A::TurnInto("# ")),
        c("Edit", "Turn into heading 2", None, A::TurnInto("## ")),
        c("Edit", "Turn into heading 3", None, A::TurnInto("### ")),
        c("Edit", "Turn into bullet list", None, A::TurnInto("- ")),
        c("Edit", "Turn into numbered list", None, A::TurnInto("1. ")),
        c("Edit", "Turn into quote", None, A::TurnInto("> ")),
        c("Section", "Jump to heading…", sc(CMD_SHIFT, Key::O), A::Outline),
        c("Section", "Select section", None, A::Section(SectionAction::Select)),
        c("Section", "Copy section", None, A::Section(SectionAction::Copy)),
        c("Section", "Duplicate section", None, A::Section(SectionAction::Duplicate)),
        c("Section", "Move section up", sc(CMD_ALT, Key::ArrowUp), A::Section(SectionAction::MoveUp)),
        c("Section", "Move section down", sc(CMD_ALT, Key::ArrowDown), A::Section(SectionAction::MoveDown)),
        c("View", "Editor", sc(CMD_ALT, Key::Num1), A::View(ViewMode::Editor)),
        c("View", "Preview", sc(CMD_ALT, Key::Num2), A::View(ViewMode::Preview)),
        c("View", "Split preview", sc(CMD_ALT, Key::Num3), A::View(ViewMode::Split)),
        c("View", "Show library", sc(CMD, Key::Period), A::ToggleLibrary),
        c("View", "Wrap lines", None, A::ToggleWrap),
        c("View", "Comfortable writing width", None, A::ToggleWidth),
        c("View", "Monospace editor font", None, A::ToggleMonospace),
        c("View", "Larger text", sc(CMD_SHIFT, Key::Equals), A::TextSize(1.0)),
        c("View", "Smaller text", sc(CMD_SHIFT, Key::Minus), A::TextSize(-1.0)),
        c("View", "More line spacing", None, A::LineSpacing(1.0)),
        c("View", "Less line spacing", None, A::LineSpacing(-1.0)),
        c("View", "Appearance: system", None, A::Theme(ThemeMode::System)),
        c("View", "Appearance: light", None, A::Theme(ThemeMode::Light)),
        c("View", "Appearance: dark", None, A::Theme(ThemeMode::Dark)),
        c("Tools", "Command palette…", sc(CMD_SHIFT, Key::P), A::Palette),
        c("Tools", "Switch prompt…", sc(CMD, Key::K), A::QuickSwitch),
        c("Tools", "Agent files…", sc(CMD_SHIFT, Key::A), A::AgentFiles),
        c("Tools", "Snippets…", None, A::Snippets),
        c("Tools", "Create snippet from selection…", None, A::CreateSnippet),
        c("Tools", "Import snippet…", None, A::ImportSnippet),
        c("Tools", "Save as template…", None, A::SaveAsTemplate),
        c("Tools", "Create checkpoint…", None, A::Checkpoint),
        c("Tools", "Compare and restore checkpoints…", None, A::Checkpoints),
        c("Tools", "Clear checkpoints and closed drafts…", None, A::ClearHistory),
    ]
}

/// Commands with shortcuts, most specific first. egui matches shortcuts
/// "logically", ignoring ⇧ and ⌥ when a shortcut doesn't name them, so ⌘F
/// would otherwise swallow ⌘⌥F, ⌘G swallow ⇧⌘G, ⌘S swallow ⇧⌘S, and so on.
pub fn shortcut_order() -> Vec<Command> {
    let mut list: Vec<Command> = commands().into_iter().filter(|c| c.shortcut.is_some()).collect();
    list.sort_by_key(|c| {
        let m = c.shortcut.map(|s| s.modifiers).unwrap_or_default();
        std::cmp::Reverse(u8::from(m.alt) + u8::from(m.shift))
    });
    list
}

pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub until: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
}

/// (doc id, revision, query, options, scope) a set of find matches belongs to.
pub type FindKey = (String, u64, String, find::Options, Option<(usize, usize)>);

#[derive(Default)]
pub struct FindState {
    pub open: bool,
    pub replace: bool,
    pub query: String,
    pub replacement: String,
    pub options: find::Options,
    pub in_selection: bool,
    pub scope: Option<(usize, usize)>,
    pub matches: find::Matches,
    pub current: Option<usize>,
    /// What the current matches were computed for.
    pub key: Option<FindKey>,
    pub focus_query: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum LibraryFilter {
    #[default]
    All,
    Prompts,
    Templates,
    Starred,
}

#[derive(Clone)]
pub struct LibraryItem {
    pub id: String,
    pub template: bool,
    pub title: String,
    pub subtitle: String,
    pub starred: bool,
    pub folder_id: Option<String>,
    pub open: bool,
}

#[derive(Default)]
pub struct LibraryState {
    pub search: String,
    pub filter: LibraryFilter,
    pub folder: Option<String>,
    pub items: Vec<LibraryItem>,
    pub folders: Vec<store::FolderRecord>,
    pub dirty: bool,
}

pub enum InputPurpose {
    NewSnippet(String),
    ImportSnippet { content: String },
    Checkpoint,
    NewFolder,
    RenameFolder(String),
    SaveTemplate(String),
}

pub enum Modal {
    Palette { query: String, selected: usize, docs_only: bool },
    Outline { query: String, selected: usize },
    Snippets { query: String, selected: usize, items: Vec<SnippetRecord>, preview: Option<(String, String)> },
    Checkpoints { items: Vec<store::CheckpointRecord>, selected: usize, content: Option<(i64, String)> },
    AgentFiles { query: String, agents: Vec<crate::agents::Agent> },
    Input { title: String, label: String, value: String, confirm: String, purpose: InputPurpose, focus: bool },
    Confirm { title: String, body: String, confirm: String, action: Action, destructive: bool },
    Message { title: String, body: String },
    Conflict { doc_id: String, message: String },
    QuitWithoutBackup,
}

pub struct Startup {
    pub command: ipc::Command,
    pub profile: PathBuf,
    pub exit_code: Arc<AtomicI32>,
    pub events: Receiver<ipc::Event>,
    pub server: Option<ipc::Server>,
}

pub struct App {
    pub store: Store,
    pub profile: PathBuf,
    pub settings: Settings,
    pub palette: Palette,
    pub docs: Vec<Doc>,
    pub current: usize,
    pub view: ViewMode,
    pub find: FindState,
    pub library: LibraryState,
    pub modal: Option<Modal>,
    pub toasts: Vec<Toast>,
    pub actions: Vec<Action>,
    pub focus_editor: bool,
    /// Char index to scroll into view in the current editor this frame.
    pub scroll_to: Option<usize>,
    pub preview_cache: Option<(String, u64, Vec<Block>)>,
    pub highlight_cache: Option<(u64, egui::text::LayoutJob)>,
    pub stats_cache: Option<(String, u64, usize)>,
    events: Receiver<ipc::Event>,
    _server: Option<ipc::Server>,
    exit_code: Arc<AtomicI32>,
    next_token: u64,
    last_edit: Option<Instant>,
    first_unbacked: Option<Instant>,
    last_disk_poll: Instant,
    allow_close: bool,
    startup_blank: Option<String>,
    pub request_close: bool,
    themes_applied: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, store: Store, startup: Startup) -> App {
        theme::install_fonts(&cc.egui_ctx);
        let settings = Settings::load(&startup.profile);
        let dark = match settings.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => cc.egui_ctx.theme() == egui::Theme::Dark,
        };
        let mut app = App {
            store,
            profile: startup.profile,
            palette: Palette::new(dark),
            settings,
            docs: Vec::new(),
            current: 0,
            view: ViewMode::Editor,
            find: FindState::default(),
            library: LibraryState { dirty: true, ..Default::default() },
            modal: None,
            toasts: Vec::new(),
            actions: Vec::new(),
            focus_editor: true,
            scroll_to: None,
            preview_cache: None,
            highlight_cache: None,
            stats_cache: None,
            events: startup.events,
            _server: startup.server,
            exit_code: startup.exit_code,
            next_token: 1,
            last_edit: None,
            first_unbacked: None,
            last_disk_poll: Instant::now(),
            allow_close: false,
            startup_blank: None,
            request_close: false,
            themes_applied: false,
        };
        app.apply_theme_preference(&cc.egui_ctx);
        app.restore_session();
        match startup.command {
            ipc::Command::Activate => {}
            ipc::Command::New => {
                app.new_prompt();
            }
            ipc::Command::Open(path) => {
                if let Err(e) = app.open_path(&path, false) {
                    app.message("Could not open file", &e);
                }
            }
            ipc::Command::Wait(path) => match app.open_path(&path, true) {
                Ok(id) => {
                    if let Some(doc) = app.docs.iter_mut().find(|d| d.record.id == id) {
                        doc.waiter = Some(Waiter::Local);
                    }
                }
                Err(e) => {
                    app.exit_code.store(2, Ordering::SeqCst);
                    app.message("Could not open file", &e);
                }
            },
        }
        if app.docs.is_empty() {
            let id = app.new_prompt();
            app.startup_blank = Some(id);
        }
        app
    }

    // ------------------------------------------------------------------
    // Appearance

    pub fn apply_theme_preference(&mut self, ctx: &egui::Context) {
        if !self.themes_applied {
            theme::apply(ctx);
            self.themes_applied = true;
        }
        ctx.set_theme(match self.settings.theme {
            ThemeMode::System => egui::ThemePreference::System,
            ThemeMode::Light => egui::ThemePreference::Light,
            ThemeMode::Dark => egui::ThemePreference::Dark,
        });
    }

    pub fn refresh_palette(&mut self, ctx: &egui::Context) {
        let dark = ctx.theme() == egui::Theme::Dark;
        if self.palette.dark != dark {
            self.palette = Palette::new(dark);
            self.highlight_cache = None;
        }
    }

    pub fn editor_style(&self) -> crate::markdown::EditorStyle {
        crate::markdown::EditorStyle {
            font_size: self.settings.font_size,
            line_spacing: self.settings.line_spacing,
            monospace: self.settings.monospace,
        }
    }

    // ------------------------------------------------------------------
    // Notices

    pub fn toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        let text = text.into();
        self.toasts.retain(|t| t.text != text);
        let seconds = if kind == ToastKind::Warning { 6 } else { 3 };
        self.toasts.push(Toast { text, kind, until: Instant::now() + Duration::from_secs(seconds) });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }

    pub fn message(&mut self, title: &str, body: &str) {
        self.modal = Some(Modal::Message { title: title.into(), body: body.into() });
    }

    // ------------------------------------------------------------------
    // Documents

    pub fn current_doc(&self) -> Option<&Doc> {
        self.docs.get(self.current)
    }

    pub fn current_doc_mut(&mut self) -> Option<&mut Doc> {
        self.docs.get_mut(self.current)
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        self.docs.iter().position(|d| d.record.id == id)
    }

    fn push_doc(&mut self, record: DraftRecord, disk_text: String, baseline_disk: Option<String>) -> String {
        let crlf = fileio::detect_eol(&disk_text) == fileio::Eol::CrLf && text::is_pure_crlf(&disk_text);
        let internal = |t: String| if crlf { t.replace("\r\n", "\n") } else { t };
        let text = internal(disk_text);
        let baseline = baseline_disk.map(internal).unwrap_or_default();
        let caret_byte = find::floor_boundary(&text, record.caret.min(text.len()));
        let caret = text::byte_to_char(&text, caret_byte);
        let disk_stamp = record.path.as_deref().and_then(Doc::stamp);
        let id = record.id.clone();
        let doc = Doc {
            record,
            text,
            baseline,
            crlf,
            revision: 1,
            backed_up: 1,
            changed_externally: false,
            external_dismissed: false,
            waiter: None,
            disk_stamp,
            selection: (caret, caret),
        };
        self.docs.push(doc);
        self.switch_to(self.docs.len() - 1);
        self.library.dirty = true;
        id
    }

    pub fn switch_to(&mut self, index: usize) {
        if index < self.docs.len() {
            self.current = index;
            self.focus_editor = true;
            self.find.key = None;
            self.highlight_cache = None;
        }
    }

    fn restore_session(&mut self) {
        let mut recovered = 0;
        for summary in self.store.list_drafts(true, "") {
            let Some(mut record) = self.store.load_draft(&summary.id) else { continue };
            let content = std::mem::take(&mut record.content);
            let (text, baseline, was_recovered) = match &record.path {
                Some(path) if !record.modified => match fileio::read(path) {
                    Ok(read) => {
                        let changed = !record.saved_hash.is_empty() && read.sha256 != record.saved_hash;
                        record.saved_hash = read.sha256;
                        record.bom = read.utf8_bom;
                        let _ = changed;
                        (read.text.clone(), Some(read.text), false)
                    }
                    Err(_) => (content, None, true),
                },
                Some(path) => {
                    // Unsaved edits to a file: restore the backup, compare against disk.
                    let disk = fileio::read(path).ok();
                    let baseline = disk.as_ref().map(|d| d.text.clone());
                    (content.clone(), baseline, !content.is_empty())
                }
                None => (content, Some(String::new()), false),
            };
            if was_recovered {
                recovered += 1;
            }
            let saved_hash = record.saved_hash.clone();
            let path = record.path.clone();
            self.push_doc(record, text, baseline);
            if let (Some(path), false) = (path, saved_hash.is_empty())
                && let Some(doc) = self.docs.last_mut()
            {
                doc.changed_externally = match fileio::read(&path) {
                    Ok(read) => read.sha256 != saved_hash,
                    Err(_) => path.exists(),
                };
            }
        }
        if recovered > 0 {
            self.toast(format!("{recovered} unsaved draft(s) recovered from local backup"), ToastKind::Info);
        }
        if !self.docs.is_empty() {
            self.current = 0;
        }
    }

    pub fn new_prompt(&mut self) -> String {
        self.new_draft_with("New prompt", String::new())
    }

    fn new_draft_with(&mut self, title: &str, content: String) -> String {
        let record =
            DraftRecord { id: uuid::Uuid::new_v4().to_string(), title: title.into(), open: true, ..Default::default() };
        let id = self.push_doc(record, content, Some(String::new()));
        if let Some(doc) = self.docs.last_mut() {
            doc.revision += 1; // make sure it gets backed up
        }
        self.mark_edited();
        id
    }

    /// Opens a file, or focuses it if it is already open.
    pub fn open_path(&mut self, path: &Path, allow_missing: bool) -> Result<String, String> {
        let absolute = fileio::canonical_or_absolute(path);
        if let Some(i) = self.docs.iter().position(|d| d.record.path.as_deref() == Some(absolute.as_path())) {
            self.switch_to(i);
            return Ok(self.docs[i].record.id.clone());
        }
        let (text, hash, bom) = if absolute.exists() {
            let read = fileio::read(&absolute)?;
            (read.text, read.sha256, read.utf8_bom)
        } else if allow_missing {
            (String::new(), Vec::new(), false)
        } else {
            return Err("This file does not exist.".into());
        };
        let record = DraftRecord {
            id: uuid::Uuid::new_v4().to_string(),
            title: absolute.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            path: Some(absolute),
            saved_hash: hash,
            bom,
            open: true,
            ..Default::default()
        };
        let id = self.push_doc(record, text.clone(), Some(text));
        if let Some(doc) = self.docs.last_mut() {
            doc.revision += 1;
        }
        self.mark_edited();
        self.replace_startup_blank(&id);
        Ok(id)
    }

    /// A file opened right after launch replaces the untouched blank draft.
    fn replace_startup_blank(&mut self, opened: &str) {
        let Some(blank) = self.startup_blank.take() else { return };
        if blank == opened {
            return;
        }
        if let Some(i) = self.index_of(&blank) {
            let doc = &self.docs[i];
            if doc.record.path.is_none() && doc.text.is_empty() && self.docs.len() > 1 {
                let _ = self.store.remove_draft(&blank);
                self.docs.remove(i);
                if let Some(j) = self.index_of(opened) {
                    self.current = j;
                }
            }
        }
    }

    pub fn mark_edited(&mut self) {
        let now = Instant::now();
        self.last_edit = Some(now);
        self.first_unbacked.get_or_insert(now);
    }

    pub fn on_text_changed(&mut self) {
        if let Some(doc) = self.current_doc_mut() {
            doc.revision += 1;
        }
        self.mark_edited();
    }

    /// Writes every open document to local recovery storage. Never touches the user's files.
    pub fn flush_backups(&mut self) -> bool {
        self.last_edit = None;
        self.first_unbacked = None;
        for index in 0..self.docs.len() {
            let doc = &self.docs[index];
            let mut snapshot = doc.record.clone();
            snapshot.open = true;
            snapshot.tab_order = index;
            snapshot.caret = doc.caret_byte();
            snapshot.modified = doc.record.path.is_some() && doc.dirty();
            if doc.record.path.is_none() {
                snapshot.title = text::derive_title(&doc.text);
            }
            if snapshot.modified || snapshot.path.is_none() {
                snapshot.content = doc.disk_text();
            }
            if let Err(e) = self.store.save_draft(&snapshot) {
                self.toast(format!("Could not back up draft: {e}"), ToastKind::Warning);
                return false;
            }
            let doc = &mut self.docs[index];
            doc.record.title = snapshot.title;
            doc.record.modified = snapshot.modified;
            doc.backed_up = doc.revision;
        }
        self.library.dirty = true;
        true
    }

    fn backups_pending(&self) -> bool {
        self.docs.iter().any(|d| d.backed_up != d.revision)
    }

    /// Debounced backups: 650 ms after the last edit, and at least every 5 s while typing.
    pub fn tick_backups(&mut self, ctx: &egui::Context) {
        if !self.backups_pending() {
            return;
        }
        let now = Instant::now();
        let last = self.last_edit.unwrap_or(now);
        let first = self.first_unbacked.unwrap_or(now);
        if now.duration_since(last) >= Duration::from_millis(650) || now.duration_since(first) >= Duration::from_secs(5)
        {
            self.flush_backups();
        } else {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    /// Notices files changed by other programs.
    pub fn poll_disk(&mut self, ctx: &egui::Context) {
        ctx.request_repaint_after(Duration::from_millis(1500));
        if self.last_disk_poll.elapsed() < Duration::from_millis(1500) {
            return;
        }
        self.last_disk_poll = Instant::now();
        let mut notice = false;
        for (index, doc) in self.docs.iter_mut().enumerate() {
            let Some(path) = doc.record.path.clone() else { continue };
            let stamp = Doc::stamp(&path);
            if stamp == doc.disk_stamp {
                continue;
            }
            doc.disk_stamp = stamp;
            let changed = match fileio::read(&path) {
                Ok(read) => read.sha256 != doc.record.saved_hash,
                Err(_) => !doc.record.saved_hash.is_empty(),
            };
            if changed && !doc.changed_externally {
                doc.changed_externally = true;
                doc.external_dismissed = false;
                notice |= index == self.current;
            }
        }
        if notice {
            self.toast("The file changed outside PromptPad", ToastKind::Warning);
        }
    }

    pub fn close_tab(&mut self, index: usize) {
        if index >= self.docs.len() {
            return;
        }
        if !self.flush_backups() {
            self.message("Could not back up draft", "The local backup failed. Keep this prompt open and try again.");
            return;
        }
        let id = self.docs[index].record.id.clone();
        if let Err(e) = self.store.set_open(&id, false) {
            self.message("Could not close draft", &e);
            return;
        }
        let doc = self.docs.remove(index);
        self.finish_waiter(doc.waiter, false);
        // An empty, never-saved draft is not worth keeping in the library.
        if doc.record.path.is_none() && doc.text.trim().is_empty() {
            let _ = self.store.remove_draft(&id);
        }
        if self.docs.is_empty() {
            self.new_prompt();
        } else {
            self.switch_to(self.current.min(self.docs.len() - 1).saturating_sub(usize::from(index < self.current)));
        }
        self.library.dirty = true;
    }

    fn finish_waiter(&mut self, waiter: Option<Waiter>, success: bool) {
        match waiter {
            Some(Waiter::Remote { done, .. }) => {
                let _ = done.send(success);
            }
            Some(Waiter::Local) => {
                self.exit_code.store(if success { 0 } else { 2 }, Ordering::SeqCst);
                self.allow_close = true;
                self.request_close = true;
            }
            None => {}
        }
    }

    // ------------------------------------------------------------------
    // Saving

    fn pick_save_path(&self, doc: &Doc) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new().add_filter("Markdown", &["md"]).add_filter("Text", &["txt"]);
        match &doc.record.path {
            Some(path) => {
                if let Some(dir) = path.parent() {
                    dialog = dialog.set_directory(dir);
                }
                dialog = dialog
                    .set_file_name(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            }
            None => {
                let base: String = text::derive_title(&doc.text)
                    .chars()
                    .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { ' ' })
                    .collect::<String>()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join("-")
                    .to_lowercase();
                let base = if base.is_empty() || base == "untitled-prompt" { "prompt".into() } else { base };
                if let Some(home) = dirs::home_dir() {
                    dialog = dialog.set_directory(home);
                }
                dialog = dialog.set_file_name(format!("{base}.md"));
            }
        }
        dialog.save_file()
    }

    pub fn save_current(&mut self, save_as: bool) -> bool {
        self.save_doc(self.current, save_as, None)
    }

    /// Saves to the user's file. `force_expected` overrides the conflict check after the user chose to overwrite.
    fn save_doc(&mut self, index: usize, save_as: bool, force_expected: Option<Option<Vec<u8>>>) -> bool {
        let Some(doc) = self.docs.get(index) else { return false };
        let mut path = doc.record.path.clone();
        if save_as || path.is_none() {
            let Some(chosen) = self.pick_save_path(doc) else { return false };
            let chosen = fileio::canonical_or_absolute(&chosen);
            if self
                .docs
                .iter()
                .enumerate()
                .any(|(i, d)| i != index && d.record.path.as_deref() == Some(chosen.as_path()))
            {
                self.message(
                    "File already open",
                    "This file is already open in PromptPad. Close it first or choose another name.",
                );
                return false;
            }
            path = Some(chosen);
        }
        let path = path.expect("path chosen above");
        let doc = &self.docs[index];
        let new_destination = doc.record.path.as_deref() != Some(path.as_path());
        let (expected, expect_absent) = match force_expected {
            Some(hash) => {
                let absent = hash.is_none();
                (hash, absent)
            }
            None if new_destination => {
                if path.exists() {
                    match fileio::read(&path) {
                        Ok(existing) => (Some(existing.sha256), false),
                        Err(e) => {
                            self.message("Could not replace file", &e);
                            return false;
                        }
                    }
                } else {
                    (None, true)
                }
            }
            None => {
                let hash = (!doc.record.saved_hash.is_empty()).then(|| doc.record.saved_hash.clone());
                let absent = hash.is_none();
                (hash, absent)
            }
        };
        // Agent files such as memories/USER.md may live in a folder that does not exist yet.
        if let Some(parent) = path.parent()
            && !parent.is_dir()
            && std::fs::create_dir_all(parent).is_err()
        {
            self.message("Could not save", &format!("Could not create the folder {}.", parent.display()));
            return false;
        }
        let disk_text = doc.disk_text();
        match fileio::save(&path, &disk_text, doc.record.bom, expected.as_deref(), expect_absent) {
            Ok(saved) => {
                let doc = &mut self.docs[index];
                doc.record.path = Some(saved.canonical_path.clone());
                doc.record.title =
                    saved.canonical_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                doc.record.saved_hash = saved.sha256;
                doc.baseline = doc.text.clone();
                doc.changed_externally = false;
                doc.external_dismissed = false;
                doc.disk_stamp = Doc::stamp(&saved.canonical_path);
                doc.revision += 1;
                if !self.flush_backups() {
                    self.message("Saved to file", "The file was saved, but the local session backup failed.");
                }
                self.toast(format!("Saved to {}", self.docs[index].title()), ToastKind::Success);
                true
            }
            Err(SaveError::Conflict(message)) => {
                let doc_id = self.docs[index].record.id.clone();
                self.modal = Some(Modal::Conflict { doc_id, message });
                false
            }
            Err(SaveError::Other(message)) => {
                self.message("Could not save", &message);
                false
            }
        }
    }

    fn save_and_return(&mut self) {
        let index = self.current;
        let Some(doc) = self.docs.get(index) else { return };
        if doc.waiter.is_none() {
            self.toast("No tool is waiting for this prompt", ToastKind::Info);
            return;
        }
        if !self.save_doc(index, false, None) {
            return;
        }
        let waiter = self.docs[index].waiter.take();
        let local = matches!(waiter, Some(Waiter::Local));
        self.finish_waiter(waiter, true);
        if !local {
            self.toast("Sent back to the waiting tool", ToastKind::Success);
        }
    }

    fn reload_from_disk(&mut self) {
        let Some(doc) = self.current_doc() else { return };
        let Some(path) = doc.record.path.clone() else { return };
        match fileio::read(&path) {
            Ok(read) => {
                if let Some(doc) = self.current_doc_mut() {
                    let crlf = fileio::detect_eol(&read.text) == fileio::Eol::CrLf && text::is_pure_crlf(&read.text);
                    let text = if crlf { read.text.replace("\r\n", "\n") } else { read.text };
                    doc.crlf = crlf;
                    doc.text = text.clone();
                    doc.baseline = text;
                    doc.record.saved_hash = read.sha256;
                    doc.record.bom = read.utf8_bom;
                    doc.changed_externally = false;
                    doc.external_dismissed = false;
                    doc.disk_stamp = Doc::stamp(&path);
                    let len = doc.text.chars().count();
                    doc.selection = (doc.selection.0.min(len), doc.selection.1.min(len));
                }
                self.on_text_changed();
                self.toast("Reloaded from disk", ToastKind::Info);
            }
            Err(e) => self.message("Could not reload", &e),
        }
    }

    // ------------------------------------------------------------------
    // Editing helpers

    pub fn set_selection(&mut self, ctx: &egui::Context, start: usize, end: usize) {
        let Some(doc) = self.current_doc_mut() else { return };
        doc.selection = (start.min(end), start.max(end));
        let id = doc.editor_id();
        let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(start), CCursor::new(end))));
        egui::TextEdit::store_state(ctx, id, state);
    }

    /// Replaces a byte range in the current document and selects the given byte range afterwards.
    fn replace_bytes(
        &mut self,
        ctx: &egui::Context,
        start: usize,
        end: usize,
        replacement: &str,
        select: (usize, usize),
    ) {
        let Some(doc) = self.current_doc_mut() else { return };
        doc.text.replace_range(start..end, replacement);
        let a = text::byte_to_char(&doc.text, select.0);
        let b = text::byte_to_char(&doc.text, select.1);
        self.on_text_changed();
        self.set_selection(ctx, a, b);
        self.scroll_to = Some(b);
        self.focus_editor = true;
    }

    fn format_selection(&mut self, ctx: &egui::Context, prefix: &str, suffix: &str) {
        let Some(doc) = self.current_doc() else { return };
        let (start, end) = doc.selection_bytes();
        let selected = &doc.text[start..end];
        // Toggle off when the selection is already wrapped.
        if selected.len() >= prefix.len() + suffix.len()
            && selected.starts_with(prefix)
            && selected.ends_with(suffix)
            && !selected.is_empty()
        {
            let inner = selected[prefix.len()..selected.len() - suffix.len()].to_string();
            let new_end = start + inner.len();
            self.replace_bytes(ctx, start, end, &inner, (start, new_end));
            return;
        }
        let wrapped = format!("{prefix}{selected}{suffix}");
        let inner_start = start + prefix.len();
        let inner_end = inner_start + selected.len();
        self.replace_bytes(ctx, start, end, &wrapped, (inner_start, inner_end));
    }

    fn turn_into(&mut self, ctx: &egui::Context, prefix: &str) {
        let Some(doc) = self.current_doc() else { return };
        let (start, end) = doc.selection_bytes();
        let line_start = doc.text[..start].rfind('\n').map_or(0, |i| i + 1);
        let line_end = doc.text[end..].find('\n').map_or(doc.text.len(), |i| end + i);
        let block = &doc.text[line_start..line_end];
        let mut number = 1;
        let lines: Vec<String> = block
            .split('\n')
            .map(|line| {
                let stripped = strip_block_marker(line);
                if stripped.trim().is_empty() && block.contains('\n') {
                    return stripped.to_string();
                }
                let marker = if prefix == "1. " {
                    let m = format!("{number}. ");
                    number += 1;
                    m
                } else {
                    prefix.to_string()
                };
                format!("{marker}{stripped}")
            })
            .collect();
        let replacement = lines.join("\n");
        let new_end = line_start + replacement.len();
        self.replace_bytes(ctx, line_start, line_end, &replacement, (new_end, new_end));
    }

    fn section_action(&mut self, ctx: &egui::Context, action: SectionAction) {
        let Some(doc) = self.current_doc() else { return };
        let source = doc.text.clone();
        let headings = outline::parse(&source);
        let Some(index) = outline::section_at(&headings, doc.caret_byte()) else {
            self.toast("Place the caret inside a section (under a heading)", ToastKind::Info);
            return;
        };
        let heading = headings[index].clone();
        let section = source[heading.start..heading.section_end].to_string();
        match action {
            SectionAction::Select => {
                let a = text::byte_to_char(&source, heading.start);
                let b = text::byte_to_char(&source, heading.section_end);
                self.set_selection(ctx, a, b);
                self.focus_editor = true;
            }
            SectionAction::Copy => {
                ctx.copy_text(section);
                self.toast("Section copied", ToastKind::Success);
            }
            SectionAction::Duplicate => {
                let mut inserted = section;
                if heading.section_end == source.len() && !inserted.ends_with('\n') {
                    inserted.insert(0, '\n');
                }
                let at = heading.section_end;
                let caret = at + inserted.len();
                self.replace_bytes(ctx, at, at, &inserted, (caret, caret));
            }
            SectionAction::MoveUp | SectionAction::MoveDown => {
                match outline::move_section(&source, &headings, index, action == SectionAction::MoveDown) {
                    Some(edit) => {
                        self.replace_bytes(ctx, edit.start, edit.end, &edit.replacement, (edit.caret, edit.caret))
                    }
                    None => self.toast("No neighbouring section at this level", ToastKind::Info),
                }
            }
        }
    }

    pub fn jump_to_byte(&mut self, ctx: &egui::Context, byte: usize) {
        let Some(doc) = self.current_doc() else { return };
        let c = text::byte_to_char(&doc.text, byte);
        if self.view == ViewMode::Preview {
            self.view = ViewMode::Editor;
        }
        self.set_selection(ctx, c, c);
        self.scroll_to = Some(c);
        self.focus_editor = true;
    }

    // ------------------------------------------------------------------
    // Find

    pub fn update_matches(&mut self) {
        let Some(doc) = self.docs.get(self.current) else { return };
        let scope = if self.find.in_selection { self.find.scope } else { None };
        let key = (doc.record.id.clone(), doc.revision, self.find.query.clone(), self.find.options.clone(), scope);
        if self.find.key.as_ref() == Some(&key) {
            return;
        }
        self.find.matches = find::find(&doc.text, &self.find.query, &self.find.options, scope);
        let caret = doc.caret_byte();
        self.find.current = if self.find.matches.ranges.is_empty() {
            None
        } else {
            Some(
                self.find
                    .matches
                    .ranges
                    .iter()
                    .position(|r| r.0 >= text::char_to_byte(&doc.text, doc.selection.0).min(caret))
                    .unwrap_or(0),
            )
        };
        self.find.key = Some(key);
    }

    fn step_match(&mut self, ctx: &egui::Context, backwards: bool) {
        if !self.find.open || self.find.query.is_empty() {
            self.open_find(ctx, false);
            return;
        }
        self.update_matches();
        let count = self.find.matches.ranges.len();
        if count == 0 {
            return;
        }
        let next = match self.find.current {
            None => 0,
            Some(i) if backwards => (i + count - 1) % count,
            Some(i) => (i + 1) % count,
        };
        self.select_match(ctx, next);
    }

    pub fn select_match(&mut self, ctx: &egui::Context, index: usize) {
        let Some(&(start, end)) = self.find.matches.ranges.get(index) else { return };
        self.find.current = Some(index);
        let Some(doc) = self.current_doc() else { return };
        let a = text::byte_to_char(&doc.text, start);
        let b = text::byte_to_char(&doc.text, end);
        self.set_selection(ctx, a, b);
        self.scroll_to = Some(a);
    }

    fn open_find(&mut self, _ctx: &egui::Context, replace: bool) {
        if self.view == ViewMode::Preview {
            self.view = ViewMode::Editor;
        }
        let Some(doc) = self.current_doc() else { return };
        let (start, end) = doc.selection_bytes();
        let selected = doc.text[start..end].to_string();
        self.find.scope = (start < end).then_some((start, end));
        if !selected.is_empty() && selected.len() < 120 && !selected.contains('\n') {
            self.find.query = selected;
            self.find.in_selection = false;
        }
        self.find.open = true;
        self.find.replace = replace || self.find.replace && self.find.open;
        if !replace {
            self.find.replace = false;
        }
        self.find.focus_query = true;
        self.find.key = None;
    }

    fn replace_one(&mut self, ctx: &egui::Context) {
        self.update_matches();
        let Some(index) = self.find.current else { return };
        let Some(&range) = self.find.matches.ranges.get(index) else { return };
        let Some(doc) = self.current_doc() else { return };
        let replacement =
            find::replacement_for(&doc.text, range, &self.find.query, &self.find.replacement, &self.find.options);
        let end = range.0 + replacement.len();
        self.replace_bytes(ctx, range.0, range.1, &replacement, (range.0, end));
        self.focus_editor = false;
        self.update_matches();
        let next = self.find.matches.ranges.iter().position(|r| r.0 >= end);
        if let Some(n) = next.or(if self.find.matches.ranges.is_empty() { None } else { Some(0) }) {
            self.select_match(ctx, n);
        }
    }

    fn replace_all(&mut self, ctx: &egui::Context) {
        let Some(doc) = self.current_doc() else { return };
        let scope = if self.find.in_selection { self.find.scope } else { None };
        let (output, count) =
            find::replace_all(&doc.text, &self.find.query, &self.find.replacement, &self.find.options, scope);
        if count == 0 {
            self.toast("No matches to replace", ToastKind::Info);
            return;
        }
        let len = doc.text.len();
        let caret = output.len().min(doc.caret_byte());
        let caret = find::floor_boundary(&output, caret);
        self.replace_bytes(ctx, 0, len, &output, (caret, caret));
        self.focus_editor = false;
        self.toast(format!("Replaced {count} match{}", if count == 1 { "" } else { "es" }), ToastKind::Success);
    }

    // ------------------------------------------------------------------
    // Library

    pub fn refresh_library(&mut self) {
        if !self.library.dirty {
            return;
        }
        self.library.dirty = false;
        self.library.folders = self.store.folders();
        let now = store::now();
        let open_ids: Vec<&str> = self.docs.iter().map(|d| d.record.id.as_str()).collect();
        let mut items = Vec::new();
        let filter = self.library.filter;
        if filter != LibraryFilter::Templates {
            for d in self.store.list_drafts(false, &self.library.search) {
                if filter == LibraryFilter::Starred && !d.starred {
                    continue;
                }
                let place = match &d.path {
                    Some(p) => p
                        .parent()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    None => "Local draft".into(),
                };
                items.push(LibraryItem {
                    open: open_ids.contains(&d.id.as_str()),
                    id: d.id,
                    template: false,
                    title: d.title,
                    subtitle: format!("{place} · {}", text::relative_time(d.updated_at, now)),
                    starred: d.starred,
                    folder_id: d.folder_id,
                });
            }
        }
        if matches!(filter, LibraryFilter::All | LibraryFilter::Templates) {
            for t in self.store.templates(&self.library.search) {
                items.push(LibraryItem {
                    id: t.id,
                    template: true,
                    title: t.title,
                    subtitle: format!("Template · {}", text::relative_time(t.updated_at, now)),
                    starred: false,
                    folder_id: t.folder_id,
                    open: false,
                });
            }
        }
        if let Some(folder) = &self.library.folder {
            items.retain(|i| i.folder_id.as_deref() == Some(folder.as_str()));
        }
        self.library.items = items;
    }

    fn open_draft(&mut self, id: &str) {
        if let Some(i) = self.index_of(id) {
            self.switch_to(i);
            return;
        }
        let Some(mut record) = self.store.load_draft(id) else { return };
        let content = std::mem::take(&mut record.content);
        let (text, baseline) = match &record.path {
            Some(path) if !record.modified => match fileio::read(path) {
                Ok(read) => {
                    record.saved_hash = read.sha256;
                    record.bom = read.utf8_bom;
                    (read.text.clone(), Some(read.text))
                }
                Err(e) => {
                    self.message("Could not open draft", &e);
                    return;
                }
            },
            Some(path) => (content, fileio::read(path).ok().map(|r| r.text)),
            None => (content, Some(String::new())),
        };
        record.open = true;
        self.push_doc(record, text, baseline);
        if let Some(doc) = self.docs.last_mut() {
            doc.revision += 1;
        }
        self.mark_edited();
    }

    fn new_snippet_path(&self) -> (String, PathBuf) {
        let id = uuid::Uuid::new_v4().to_string();
        let path = self.store.directory().join("snippets").join(format!("{id}.md"));
        (id, path)
    }

    // ------------------------------------------------------------------
    // Frame hooks

    pub fn handle_ipc(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                ipc::Event::CallerGone(token) => {
                    for doc in &mut self.docs {
                        if matches!(doc.waiter, Some(Waiter::Remote { token: t, .. }) if t == token) {
                            doc.waiter = None;
                        }
                    }
                    self.toast("The waiting tool disconnected", ToastKind::Info);
                }
                ipc::Event::Request(request) => {
                    let response = match request.command {
                        ipc::Command::Activate => ipc::Response::Ok,
                        ipc::Command::New => {
                            self.new_prompt();
                            ipc::Response::Ok
                        }
                        ipc::Command::Open(path) => match self.open_path(&path, false) {
                            Ok(_) => ipc::Response::Ok,
                            Err(e) => {
                                self.message("Could not open file", &e);
                                ipc::Response::Error("Could not open the file.".into())
                            }
                        },
                        ipc::Command::Wait(path) => match self.open_path(&path, true) {
                            Ok(id) => {
                                let token = self.next_token;
                                self.next_token += 1;
                                let doc = self.docs.iter_mut().find(|d| d.record.id == id).expect("just opened");
                                if doc.waiter.is_some() {
                                    ipc::Response::Error("Another waiting caller owns this document.".into())
                                } else {
                                    let (done, rx) = std::sync::mpsc::channel();
                                    doc.waiter = Some(Waiter::Remote { token, done });
                                    ipc::Response::Waiting { token, done: rx }
                                }
                            }
                            Err(e) => ipc::Response::Error(e),
                        },
                    };
                    let _ = request.respond.send(response);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            }
        }
    }

    pub fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        for path in dropped {
            if let Err(e) = self.open_path(&path, false) {
                self.message("Could not open file", &e);
            }
        }
    }

    pub fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.modal.is_some() {
            return;
        }
        let commands = shortcut_order();
        ctx.input_mut(|input| {
            for command in &commands {
                if let Some(shortcut) = &command.shortcut
                    && input.consume_shortcut(shortcut)
                {
                    self.actions.push(command.action.clone());
                }
            }
            #[cfg(not(target_os = "macos"))]
            if input.consume_shortcut(&KeyboardShortcut::new(Modifiers::CTRL, Key::H)) {
                self.actions.push(Action::Replace);
            }
            if input.consume_key(Modifiers::NONE, Key::Escape) {
                if self.find.open {
                    self.actions.push(Action::CloseFind);
                } else if self.view == ViewMode::Preview {
                    self.actions.push(Action::View(ViewMode::Editor));
                }
            }
        });
    }

    pub fn handle_close(&mut self, ctx: &egui::Context) {
        if self.request_close {
            self.request_close = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if !self.allow_close && !self.flush_backups() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.modal = Some(Modal::QuitWithoutBackup);
            return;
        }
        if self.allow_close && self.backups_pending() {
            self.flush_backups();
        }
        let waiters: Vec<Waiter> = self.docs.iter_mut().filter_map(|d| d.waiter.take()).collect();
        for waiter in waiters {
            match waiter {
                Waiter::Remote { done, .. } => {
                    let _ = done.send(false);
                }
                Waiter::Local => {
                    self.exit_code.store(2, Ordering::SeqCst);
                }
            }
        }
        ctx.input(|i| {
            let viewport = i.viewport();
            if let Some(rect) = viewport.inner_rect {
                self.settings.window_size = Some([rect.width(), rect.height()]);
            }
            if let Some(rect) = viewport.outer_rect {
                self.settings.window_pos = Some([rect.left(), rect.top()]);
            }
        });
        let _ = self.settings.save(&self.profile);
    }

    pub fn save_settings(&mut self) {
        let _ = self.settings.save(&self.profile);
    }

    // ------------------------------------------------------------------
    // Actions

    pub fn apply_actions(&mut self, ctx: &egui::Context) {
        let actions = std::mem::take(&mut self.actions);
        for action in actions {
            self.apply(ctx, action);
        }
    }

    fn apply(&mut self, ctx: &egui::Context, action: Action) {
        use Action as A;
        match action {
            A::NewPrompt => {
                self.new_prompt();
            }
            A::Open => {
                let picked = rfd::FileDialog::new()
                    .add_filter("Text and Markdown", &["md", "markdown", "mdc", "txt", "xml", "json", "yaml", "yml"])
                    .add_filter("All files", &["*"])
                    .pick_files();
                for path in picked.unwrap_or_default() {
                    if let Err(e) = self.open_path(&path, false) {
                        self.message("Could not open file", &e);
                    }
                }
            }
            A::Save => {
                self.save_current(false);
            }
            A::SaveAs => {
                self.save_current(true);
            }
            A::SaveAndReturn => self.save_and_return(),
            A::CancelWait => {
                if let Some(doc) = self.current_doc_mut() {
                    let waiter = doc.waiter.take();
                    self.finish_waiter(waiter, false);
                    self.toast("Cancelled; the waiting tool was told nothing changed", ToastKind::Info);
                }
            }
            A::CloseCurrent => self.close_tab(self.current),
            A::CloseTab(i) => self.close_tab(i),
            A::SwitchTo(i) => self.switch_to(i),
            A::Find => self.open_find(ctx, false),
            A::Replace => self.open_find(ctx, true),
            A::FindNext => self.step_match(ctx, false),
            A::FindPrevious => self.step_match(ctx, true),
            A::ReplaceOne => self.replace_one(ctx),
            A::ReplaceAll => self.replace_all(ctx),
            A::CloseFind => {
                self.find.open = false;
                self.focus_editor = true;
            }
            A::CopyAll => {
                if let Some(doc) = self.current_doc() {
                    ctx.copy_text(doc.disk_text());
                    self.toast("Entire prompt copied", ToastKind::Success);
                }
            }
            A::Format(prefix, suffix) => {
                if self.view != ViewMode::Preview {
                    self.format_selection(ctx, prefix, suffix);
                }
            }
            A::TurnInto(prefix) => {
                if self.view != ViewMode::Preview {
                    self.turn_into(ctx, prefix);
                }
            }
            A::Section(action) => self.section_action(ctx, action),
            A::Outline => self.modal = Some(Modal::Outline { query: String::new(), selected: 0 }),
            A::JumpTo(byte) => self.jump_to_byte(ctx, byte),
            A::View(mode) => {
                self.view = mode;
                if mode != ViewMode::Preview {
                    self.focus_editor = true;
                }
            }
            A::ToggleWrap => {
                self.settings.wrap = !self.settings.wrap;
                self.save_settings();
            }
            A::ToggleWidth => {
                self.settings.comfortable_width = !self.settings.comfortable_width;
                self.save_settings();
            }
            A::ToggleMonospace => {
                self.settings.monospace = !self.settings.monospace;
                self.highlight_cache = None;
                self.save_settings();
            }
            A::TextSize(delta) => {
                self.settings.font_size = (self.settings.font_size + delta).clamp(11.0, 32.0);
                self.highlight_cache = None;
                self.save_settings();
            }
            A::LineSpacing(delta) => {
                self.settings.line_spacing = (self.settings.line_spacing + delta).clamp(0.0, 14.0);
                self.highlight_cache = None;
                self.save_settings();
            }
            A::Theme(mode) => {
                self.settings.theme = mode;
                self.apply_theme_preference(ctx);
                self.save_settings();
            }
            A::ToggleLibrary => {
                self.settings.library_open = !self.settings.library_open;
                self.library.dirty = true;
                self.save_settings();
            }
            A::Snippets => {
                self.modal = Some(Modal::Snippets {
                    query: String::new(),
                    selected: 0,
                    items: self.store.snippets(),
                    preview: None,
                });
            }
            A::InsertSnippet(id) => {
                let Some(snippet) = self.store.snippets().into_iter().find(|s| s.id == id) else { return };
                match fileio::read(&snippet.path) {
                    Ok(read) => {
                        let content = read.text.replace("\r\n", "\n");
                        self.modal = None;
                        if self.view == ViewMode::Preview {
                            self.view = ViewMode::Editor;
                        }
                        if let Some(doc) = self.current_doc() {
                            let (start, end) = doc.selection_bytes();
                            let caret = start + content.len();
                            self.replace_bytes(ctx, start, end, &content, (caret, caret));
                        }
                    }
                    Err(e) => self.message("Could not read snippet", &e),
                }
            }
            A::CreateSnippet => {
                let Some(doc) = self.current_doc() else { return };
                let (start, end) = doc.selection_bytes();
                if start == end {
                    self.toast("Select some text to turn into a snippet", ToastKind::Info);
                    return;
                }
                let content = doc.text[start..end].to_string();
                self.input("Create snippet", "Name", "", "Create", InputPurpose::NewSnippet(content));
            }
            A::ImportSnippet => {
                let Some(path) = rfd::FileDialog::new().add_filter("Text and Markdown", &["md", "txt"]).pick_file()
                else {
                    return;
                };
                match fileio::read(&path) {
                    Ok(read) => {
                        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                        self.input(
                            "Import snippet",
                            "Name",
                            &name,
                            "Import",
                            InputPurpose::ImportSnippet { content: read.text },
                        );
                    }
                    Err(e) => self.message("Could not import snippet", &e),
                }
            }
            A::ExportSnippet(id) => {
                let Some(snippet) = self.store.snippets().into_iter().find(|s| s.id == id) else { return };
                let read = match fileio::read(&snippet.path) {
                    Ok(r) => r,
                    Err(e) => return self.message("Could not export snippet", &e),
                };
                let Some(target) = rfd::FileDialog::new().set_file_name(format!("{}.md", snippet.title)).save_file()
                else {
                    return;
                };
                let expected = fileio::read(&target).ok().map(|r| r.sha256);
                let absent = expected.is_none();
                match fileio::save(&target, &read.text, read.utf8_bom, expected.as_deref(), absent) {
                    Ok(_) => self.toast("Snippet exported", ToastKind::Success),
                    Err(e) => self.message("Could not export snippet", &e.to_string()),
                }
            }
            A::RemoveSnippet(id) => {
                if let Some(snippet) = self.store.snippets().into_iter().find(|s| s.id == id) {
                    if let Err(e) = self.store.remove_snippet(&id) {
                        return self.message("Could not remove snippet", &e);
                    }
                    let _ = std::fs::remove_file(&snippet.path);
                }
                if let Some(Modal::Snippets { items, selected, preview, .. }) = &mut self.modal {
                    *items = self.store.snippets();
                    *selected = (*selected).min(items.len().saturating_sub(1));
                    *preview = None;
                }
            }
            A::AgentFiles => {
                let home = dirs::home_dir().unwrap_or_default();
                let agents = crate::agents::detect(&home, &self.settings.custom_agent_folders);
                self.modal = Some(Modal::AgentFiles { query: String::new(), agents });
            }
            A::OpenAgentFile(path, exists) => {
                self.modal = None;
                match self.open_path(&path, !exists) {
                    Ok(_) if !exists => self.toast("New file: save to create it for the agent", ToastKind::Info),
                    Ok(_) => {}
                    Err(e) => self.message("Could not open file", &e),
                }
            }
            A::AddAgentFolder => {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    if !self.settings.custom_agent_folders.contains(&folder) {
                        self.settings.custom_agent_folders.push(folder);
                        self.save_settings();
                    }
                    self.apply(ctx, A::AgentFiles);
                }
            }
            A::RemoveAgentFolder(folder) => {
                self.settings.custom_agent_folders.retain(|f| f != &folder);
                self.save_settings();
                self.apply(ctx, A::AgentFiles);
            }
            A::Palette => {
                self.flush_backups();
                self.modal = Some(Modal::Palette { query: String::new(), selected: 0, docs_only: false });
            }
            A::QuickSwitch => {
                self.flush_backups();
                self.modal = Some(Modal::Palette { query: String::new(), selected: 0, docs_only: true });
            }
            A::Checkpoint => {
                if !self.flush_backups() {
                    return;
                }
                let name = format!("Checkpoint {}", chrono_like_now());
                self.input("Create checkpoint", "Name", &name, "Create", InputPurpose::Checkpoint);
            }
            A::Checkpoints => {
                let Some(doc) = self.current_doc() else { return };
                let items = self.store.checkpoints(&doc.record.id);
                if items.is_empty() {
                    self.message(
                        "No checkpoints yet",
                        "Create a checkpoint from the Tools menu to keep a named snapshot of this prompt.",
                    );
                    return;
                }
                let first = items[0].id;
                let content = self.store.load_checkpoint(first);
                self.modal = Some(Modal::Checkpoints { items, selected: 0, content: Some((first, content)) });
            }
            A::RestoreCheckpoint(id) => {
                let Some(doc) = self.current_doc() else { return };
                let draft_id = doc.record.id.clone();
                let current = doc.disk_text();
                if let Err(e) = self.store.save_checkpoint(&draft_id, "Before restore", &current) {
                    return self.message("Could not preserve the current draft", &e);
                }
                let content = self.store.load_checkpoint(id).replace("\r\n", "\n");
                self.modal = None;
                let len = self.current_doc().map_or(0, |d| d.text.len());
                self.replace_bytes(ctx, 0, len, &content, (0, 0));
                self.toast("Checkpoint restored. The previous text was saved as “Before restore”.", ToastKind::Success);
            }
            A::ClearHistory => {
                self.modal = Some(Modal::Confirm {
                    title: "Clear local history?".into(),
                    body: "This removes every checkpoint and every closed local draft. Your files on disk are not touched. This cannot be undone.".into(),
                    confirm: "Clear history".into(),
                    action: A::ConfirmClearHistory,
                    destructive: true,
                });
            }
            A::ConfirmClearHistory => {
                self.modal = None;
                let result = self.store.clear_history().and_then(|_| self.store.clear_closed_drafts());
                match result {
                    Ok(()) => self.toast("Local history cleared", ToastKind::Success),
                    Err(e) => self.message("Could not clear history", &e),
                }
                self.library.dirty = true;
            }
            A::ReloadFromDisk => self.reload_from_disk(),
            A::KeepMine => {
                if let Some(doc) = self.current_doc_mut() {
                    doc.external_dismissed = true;
                }
            }
            A::Overwrite(doc_id) => {
                self.modal = None;
                if let Some(index) = self.index_of(&doc_id) {
                    let current_hash =
                        self.docs[index].record.path.as_deref().and_then(|p| fileio::read(p).ok()).map(|r| r.sha256);
                    self.save_doc(index, false, Some(current_hash));
                }
            }
            A::OpenDraft(id) => self.open_draft(&id),
            A::OpenTemplate(id) => {
                if let Some(template) = self.store.load_template(&id) {
                    let content = template.content.replace("\r\n", "\n");
                    self.new_draft_with(&template.title, content);
                }
            }
            A::SaveAsTemplate => {
                let Some(doc) = self.current_doc() else { return };
                if doc.text.trim().is_empty() {
                    self.toast("Write something first, then save it as a template", ToastKind::Info);
                    return;
                }
                let title = doc.title().trim_end_matches(".md").to_string();
                let content = doc.text.clone();
                self.input(
                    "Save as template",
                    "Template name",
                    &title,
                    "Save template",
                    InputPurpose::SaveTemplate(content),
                );
            }
            A::NewFolder => self.input("New folder", "Folder name", "", "Create folder", InputPurpose::NewFolder),
            A::RenameFolder(id) => {
                let current =
                    self.library.folders.iter().find(|f| f.id == id).map(|f| f.title.clone()).unwrap_or_default();
                self.input("Rename folder", "Folder name", &current, "Rename", InputPurpose::RenameFolder(id));
            }
            A::DeleteFolder(id) => {
                match self.store.remove_folder(&id) {
                    Ok(()) => {
                        if self.library.folder.as_deref() == Some(id.as_str()) {
                            self.library.folder = None;
                        }
                        self.toast("Folder removed; its prompts moved to All items", ToastKind::Info);
                    }
                    Err(e) => self.message("Could not remove folder", &e),
                }
                self.library.dirty = true;
            }
            A::ToggleStar(id) => {
                let starred = self.store.load_draft(&id).map(|d| d.starred).unwrap_or(false);
                if let Err(e) = self.store.set_starred(&id, !starred) {
                    return self.message("Could not update draft", &e);
                }
                if let Some(i) = self.index_of(&id) {
                    self.docs[i].record.starred = !starred;
                }
                self.library.dirty = true;
            }
            A::DuplicateDraft(id) => {
                if let Some(i) = self.index_of(&id) {
                    let content = self.docs[i].text.clone();
                    self.new_draft_with("Copy", content);
                } else if let Some(record) = self.store.load_draft(&id) {
                    let content = match &record.path {
                        Some(path) if !record.modified => fileio::read(path).map(|r| r.text).unwrap_or(record.content),
                        _ => record.content,
                    };
                    self.new_draft_with("Copy", content.replace("\r\n", "\n"));
                }
            }
            A::DeleteDraft(id) => {
                let title = self.library.items.iter().find(|i| i.id == id).map(|i| i.title.clone()).unwrap_or_default();
                let has_file = self.store.load_draft(&id).and_then(|d| d.path).is_some();
                self.modal = Some(Modal::Confirm {
                    title: format!("Remove “{title}” from the library?"),
                    body: if has_file {
                        "The file stays on disk; only PromptPad's local copy and history are removed.".into()
                    } else {
                        "This local draft and its checkpoints will be deleted. This cannot be undone.".into()
                    },
                    confirm: "Remove".into(),
                    action: A::ConfirmDeleteDraft(id),
                    destructive: true,
                });
            }
            A::ConfirmDeleteDraft(id) => {
                self.modal = None;
                if let Some(i) = self.index_of(&id) {
                    let doc = self.docs.remove(i);
                    self.finish_waiter(doc.waiter, false);
                    if self.docs.is_empty() {
                        self.new_prompt();
                    } else {
                        self.switch_to(self.current.min(self.docs.len() - 1));
                    }
                }
                if let Err(e) = self.store.remove_draft(&id) {
                    self.message("Could not remove draft", &e);
                }
                self.library.dirty = true;
            }
            A::DeleteTemplate(id) => {
                if let Err(e) = self.store.remove_template(&id) {
                    self.message("Could not remove template", &e);
                }
                self.library.dirty = true;
            }
            A::MoveToFolder { id, template, folder } => {
                let result = if template {
                    self.store.set_template_folder(&id, folder.as_deref())
                } else {
                    if let Some(i) = self.index_of(&id) {
                        self.docs[i].record.folder_id = folder.clone();
                    }
                    self.store.set_draft_folder(&id, folder.as_deref())
                };
                if let Err(e) = result {
                    self.message("Could not move item", &e);
                }
                self.library.dirty = true;
            }
            A::SubmitInput => self.submit_input(),
            A::QuitAnyway => {
                self.modal = None;
                self.allow_close = true;
                self.request_close = true;
            }
        }
    }

    fn input(&mut self, title: &str, label: &str, value: &str, confirm: &str, purpose: InputPurpose) {
        self.modal = Some(Modal::Input {
            title: title.into(),
            label: label.into(),
            value: value.into(),
            confirm: confirm.into(),
            purpose,
            focus: true,
        });
    }

    fn submit_input(&mut self) {
        let Some(Modal::Input { value, purpose, .. }) = self.modal.take() else { return };
        let name = value.trim().to_string();
        if name.is_empty() {
            return;
        }
        match purpose {
            InputPurpose::NewSnippet(content) | InputPurpose::ImportSnippet { content } => {
                let (id, path) = self.new_snippet_path();
                if let Err(e) = fileio::write_private(&path, content.as_bytes()) {
                    return self.message("Could not create snippet", &e.to_string());
                }
                if let Err(e) = self.store.save_snippet(&SnippetRecord { id, title: name, path }) {
                    return self.message("Could not create snippet", &e);
                }
                self.toast("Snippet saved", ToastKind::Success);
            }
            InputPurpose::Checkpoint => {
                let Some(doc) = self.current_doc() else { return };
                let (id, content) = (doc.record.id.clone(), doc.disk_text());
                match self.store.save_checkpoint(&id, &name, &content) {
                    Ok(()) => self.toast("Checkpoint saved locally", ToastKind::Success),
                    Err(e) => self.message("Could not create checkpoint", &e),
                }
            }
            InputPurpose::NewFolder => {
                let folder = store::FolderRecord { id: uuid::Uuid::new_v4().to_string(), title: name };
                match self.store.save_folder(&folder) {
                    Ok(()) => self.library.folder = Some(folder.id),
                    Err(e) => self.message("Could not create folder", &e),
                }
                self.library.dirty = true;
            }
            InputPurpose::RenameFolder(id) => {
                if let Err(e) = self.store.save_folder(&store::FolderRecord { id, title: name }) {
                    self.message("Could not rename folder", &e);
                }
                self.library.dirty = true;
            }
            InputPurpose::SaveTemplate(content) => {
                let template = TemplateRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    title: name,
                    folder_id: self.library.folder.clone(),
                    content,
                    updated_at: 0,
                };
                match self.store.save_template(&template) {
                    Ok(()) => self.toast("Template saved to the library", ToastKind::Success),
                    Err(e) => self.message("Could not save template", &e),
                }
                self.library.dirty = true;
            }
        }
    }
}

fn strip_block_marker(line: &str) -> &str {
    let trimmed = line.trim_start();
    let hashes = trimmed.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
        return trimmed[hashes..].trim_start();
    }
    for marker in ["- [ ] ", "- [x] ", "- ", "* ", "+ ", "> "] {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            return rest;
        }
    }
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 && trimmed[digits..].starts_with(". ") {
        return &trimmed[digits + 2..];
    }
    line
}

/// "17 Dec 14:05" in local time without a date-time dependency.
fn chrono_like_now() -> String {
    let secs = store::now();
    let offset = local_offset_seconds();
    let local = secs + offset;
    let days = local.div_euclid(86_400);
    let seconds_of_day = local.rem_euclid(86_400);
    let (_, month, day) = civil_from_days(days);
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{day} {} {:02}:{:02}", MONTHS[(month - 1) as usize], seconds_of_day / 3600, (seconds_of_day % 3600) / 60)
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(unix)]
pub fn local_offset_seconds() -> i64 {
    #[repr(C)]
    struct Tm {
        tm_sec: i32,
        tm_min: i32,
        tm_hour: i32,
        tm_mday: i32,
        tm_mon: i32,
        tm_year: i32,
        tm_wday: i32,
        tm_yday: i32,
        tm_isdst: i32,
        tm_gmtoff: std::os::raw::c_long,
        tm_zone: *const std::os::raw::c_char,
    }
    unsafe extern "C" {
        fn localtime_r(time: *const i64, result: *mut Tm) -> *mut Tm;
    }
    let now = store::now();
    let mut tm = std::mem::MaybeUninit::<Tm>::zeroed();
    // SAFETY: localtime_r writes a complete `struct tm` into the buffer we own.
    let result = unsafe { localtime_r(&now, tm.as_mut_ptr()) };
    if result.is_null() {
        return 0;
    }
    unsafe { tm.assume_init() }.tm_gmtoff
}

#[cfg(not(unix))]
pub fn local_offset_seconds() -> i64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shortcut_reaches_its_own_command() {
        let order = shortcut_order();
        for command in commands() {
            let Some(pressed) = command.shortcut else { continue };
            let first = order
                .iter()
                .find(|c| {
                    let s = c.shortcut.unwrap();
                    s.logical_key == pressed.logical_key && pressed.modifiers.matches_logically(s.modifiers)
                })
                .unwrap();
            assert_eq!(first.action, command.action, "{} is taken by {}", command.label, first.label);
        }
    }

    #[test]
    fn strips_markers() {
        assert_eq!(strip_block_marker("## Title"), "Title");
        assert_eq!(strip_block_marker("- item"), "item");
        assert_eq!(strip_block_marker("12. item"), "item");
        assert_eq!(strip_block_marker("plain"), "plain");
        assert_eq!(strip_block_marker("#tag"), "#tag");
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_439), (2025, 12, 17));
    }

    #[test]
    fn every_shortcut_is_unique() {
        let list = commands();
        let shortcuts: Vec<_> = list.iter().filter_map(|c| c.shortcut).collect();
        for (i, a) in shortcuts.iter().enumerate() {
            assert!(!shortcuts[i + 1..].contains(a), "duplicate shortcut {a:?}");
        }
    }
}
