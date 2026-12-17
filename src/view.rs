//! The main window: header, banners, editor, preview, find bar, status bar and toasts.

use crate::app::{Action, App, ToastKind, Waiter, commands};
use crate::markdown::{self, Highlights};
use crate::settings::ViewMode;
use crate::text;
use crate::widgets::{self, Icon};
use egui::text::CCursor;
use egui::{Align, Color32, CornerRadius, FontId, Frame, Id, Layout, Margin, Panel, RichText, Sense, Stroke, Ui, vec2};
use std::hash::{Hash, Hasher};

pub const HEADER_HEIGHT: f32 = 46.0;
const STATUS_HEIGHT: f32 = 28.0;

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.refresh_palette(&ctx);
        self.handle_ipc(&ctx);
        self.handle_dropped_files(&ctx);
        self.handle_shortcuts(&ctx);
        if self.settings.library_open {
            self.refresh_library();
        }
        if self.find.open {
            self.update_matches();
        }
        frame.set_traffic_lights_position(&ctx, egui::Rangef::new(0.0, HEADER_HEIGHT), 18.0);

        self.header(ui);
        if self.docs.len() > 1 {
            self.tab_strip(ui);
        }
        self.status_bar(ui);
        if self.settings.library_open {
            self.library_panel(ui);
        }
        self.central(ui);
        self.dialogs(&ctx);
        self.toasts_overlay(&ctx);

        self.apply_actions(&ctx);
        self.tick_backups(&ctx);
        self.poll_disk(&ctx);
        self.handle_close(&ctx);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.palette.chrome.to_normalized_gamma_f32()
    }
}

impl App {
    fn header(&mut self, ui: &mut Ui) {
        let palette = self.palette;
        Panel::top("header")
            .exact_size(HEADER_HEIGHT)
            .show_separator_line(false)
            .frame(Frame::new().fill(palette.chrome).inner_margin(Margin::symmetric(10, 0)))
            .show(ui, |ui| {
                let ctx = ui.ctx().clone();
                let drag = ui.interact(ui.max_rect(), Id::unique("header-drag"), Sense::click_and_drag());
                if drag.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if drag.double_clicked() {
                    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                }
                ui.horizontal_centered(|ui| {
                    if cfg!(target_os = "macos") {
                        ui.add_space(70.0);
                    }
                    let library_open = self.settings.library_open;
                    let shortcut =
                        ctx.format_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Period));
                    if widgets::icon_button(ui, &palette, Icon::Sidebar, &format!("Library ({shortcut})"), library_open)
                        .clicked()
                    {
                        self.actions.push(Action::ToggleLibrary);
                    }
                    ui.add_space(6.0);

                    // Right side first so the title can take whatever is left.
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.main_menu(ui);
                        ui.add_space(4.0);
                        let selected = match self.view {
                            ViewMode::Editor => 0,
                            ViewMode::Preview => 1,
                            ViewMode::Split => 2,
                        };
                        let choice = widgets::segmented(
                            ui,
                            &palette,
                            &[
                                ("Write", "Editor (⌥⌘1)"),
                                ("Preview", "Preview (⌥⌘2)"),
                                ("Split", "Editor and preview side by side (⌥⌘3)"),
                            ],
                            selected,
                        );
                        if let Some(i) = choice {
                            self.actions.push(Action::View([ViewMode::Editor, ViewMode::Preview, ViewMode::Split][i]));
                        }
                        ui.add_space(8.0);
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| self.header_title(ui));
                    });
                });
            });
    }

    fn header_title(&mut self, ui: &mut Ui) {
        let palette = self.palette;
        let Some(doc) = self.current_doc() else { return };
        let title = doc.title();
        let tooltip = match &doc.record.path {
            Some(p) => p.display().to_string(),
            None => "Local draft, backed up on this device. Save to write it to a file.".into(),
        };
        let (status, color) = doc_status(doc, &palette);
        let response = ui
            .add(
                egui::Label::new(RichText::new(&title).size(13.5).strong().color(palette.text))
                    .truncate()
                    .sense(Sense::click()),
            )
            .on_hover_text(format!("{tooltip}\nClick to switch prompt (⌘K)"));
        if response.clicked() {
            self.actions.push(Action::QuickSwitch);
        }
        if !status.is_empty() {
            ui.add_space(2.0);
            ui.label(RichText::new(status).size(11.5).color(color));
        }
    }

    fn main_menu(&mut self, ui: &mut Ui) {
        let palette = self.palette;
        let response = widgets::icon_button(ui, &palette, Icon::More, "Menu", false);
        let commands = commands();
        let settings = self.settings.clone();
        let waiting = self.current_doc().is_some_and(|d| d.waiter.is_some());
        egui::Popup::menu(&response).show(|ui| {
            ui.set_min_width(250.0);
            for group in ["File", "Edit", "Section", "View", "Tools"] {
                ui.menu_button(group, |ui| {
                    ui.set_min_width(270.0);
                    for command in commands.iter().filter(|c| c.group == group) {
                        if command.action == Action::SaveAndReturn && !waiting {
                            continue;
                        }
                        let checked = match &command.action {
                            Action::ToggleWrap => Some(settings.wrap),
                            Action::ToggleWidth => Some(settings.comfortable_width),
                            Action::ToggleMonospace => Some(settings.monospace),
                            Action::ToggleLibrary => Some(settings.library_open),
                            Action::Theme(mode) => Some(*mode == settings.theme),
                            Action::View(mode) => Some(*mode == self.view),
                            _ => None,
                        };
                        let label = match checked {
                            Some(true) => format!("✓  {}", command.label),
                            Some(false) => format!("     {}", command.label),
                            None => command.label.to_string(),
                        };
                        let mut button = egui::Button::new(label);
                        if let Some(shortcut) = &command.shortcut {
                            button = button.shortcut_text(ui.ctx().format_shortcut(shortcut));
                        }
                        if ui.add(button).clicked() {
                            self.actions.push(command.action.clone());
                        }
                        if matches!(
                            command.action,
                            Action::CloseCurrent
                                | Action::CopyAll
                                | Action::Format("`", "`")
                                | Action::Outline
                                | Action::View(ViewMode::Split)
                                | Action::LineSpacing(-1.0)
                                | Action::Snippets
                                | Action::ImportSnippet
                                | Action::SaveAsTemplate
                        ) {
                            ui.separator();
                        }
                    }
                });
            }
            ui.separator();
            let shortcut = ui.ctx().format_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT),
                egui::Key::P,
            ));
            if ui.add(egui::Button::new("Command palette…").shortcut_text(shortcut)).clicked() {
                self.actions.push(Action::Palette);
            }
        });
        let _ = palette;
    }

    fn tab_strip(&mut self, ui: &mut Ui) {
        let palette = self.palette;
        Panel::top("tabs")
            .exact_size(34.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(palette.chrome).inner_margin(Margin { left: 10, right: 10, top: 0, bottom: 6 }))
            .show(ui, |ui| {
                egui::ScrollArea::horizontal()
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for (i, doc) in self.docs.iter().enumerate() {
                                let selected = i == self.current;
                                let title = doc.title();
                                let label = if title.chars().count() > 28 {
                                    format!("{}…", title.chars().take(27).collect::<String>())
                                } else {
                                    title
                                };
                                let font = FontId::proportional(12.5);
                                let text_w = ui.fonts_mut(|f| {
                                    f.layout_no_wrap(label.clone(), font.clone(), Color32::WHITE).size().x
                                });
                                let marker_w = 18.0;
                                let (rect, response) =
                                    ui.allocate_exact_size(vec2(text_w + 22.0 + marker_w, 26.0), Sense::click());
                                let hovered = response.hovered();
                                let fill = if selected {
                                    palette.canvas
                                } else if hovered {
                                    palette.surface
                                } else {
                                    Color32::TRANSPARENT
                                };
                                ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
                                if selected {
                                    ui.painter().rect_stroke(
                                        rect,
                                        CornerRadius::same(7),
                                        Stroke::new(1.0, palette.border),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                let color = if selected { palette.text } else { palette.secondary };
                                ui.painter().text(
                                    rect.left_center() + vec2(11.0, 0.0),
                                    egui::Align2::LEFT_CENTER,
                                    &label,
                                    font,
                                    color,
                                );
                                // Close button, or a dot when the prompt has unsaved changes.
                                let close_rect = egui::Rect::from_center_size(
                                    rect.right_center() - vec2(13.0, 0.0),
                                    vec2(16.0, 16.0),
                                );
                                let close =
                                    ui.interact(close_rect, Id::unique(("tab-close", &doc.record.id)), Sense::click());
                                let unsaved = doc.record.path.is_some() && doc.dirty();
                                if close.hovered() || (hovered && !unsaved) {
                                    if close.hovered() {
                                        ui.painter().rect_filled(close_rect, CornerRadius::same(4), palette.surface);
                                    }
                                    let c = close_rect.center();
                                    let s = Stroke::new(1.2, palette.secondary);
                                    ui.painter().line_segment([c + vec2(-3.5, -3.5), c + vec2(3.5, 3.5)], s);
                                    ui.painter().line_segment([c + vec2(3.5, -3.5), c + vec2(-3.5, 3.5)], s);
                                } else if unsaved {
                                    ui.painter().circle_filled(close_rect.center(), 3.5, palette.accent);
                                } else if doc.waiter.is_some() {
                                    ui.painter().circle_stroke(
                                        close_rect.center(),
                                        3.5,
                                        Stroke::new(1.2, palette.accent),
                                    );
                                }
                                if close.clicked() {
                                    self.actions.push(Action::CloseTab(i));
                                } else if response.clicked() {
                                    self.actions.push(Action::SwitchTo(i));
                                } else if response.middle_clicked() {
                                    self.actions.push(Action::CloseTab(i));
                                }
                                response.on_hover_text(
                                    doc.record
                                        .path
                                        .as_ref()
                                        .map(|p| p.display().to_string())
                                        .unwrap_or_else(|| "Local draft".into()),
                                );
                            }
                        });
                    });
            });
    }

    fn banners(&mut self, ui: &mut Ui) {
        let palette = self.palette;
        let Some(doc) = self.current_doc() else { return };
        let waiting = doc.waiter.is_some();
        let external = doc.changed_externally && !doc.external_dismissed;
        if waiting {
            let local = matches!(doc.waiter, Some(Waiter::Local));
            banner(ui, palette.accent_soft, |ui| {
                ui.label(RichText::new("●").color(palette.accent).size(10.0));
                ui.label(
                    RichText::new(if local {
                        "Your terminal is waiting for this prompt."
                    } else {
                        "A tool is waiting for this prompt."
                    })
                    .color(palette.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let shortcut = ui.ctx().format_shortcut(&egui::KeyboardShortcut::new(
                        egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT),
                        egui::Key::Enter,
                    ));
                    if widgets::primary_button(ui, &palette, &format!("Save and return  {shortcut}")).clicked() {
                        self.actions.push(Action::SaveAndReturn);
                    }
                    if widgets::secondary_button(ui, &palette, "Cancel")
                        .on_hover_text("Tell the waiting tool nothing changed")
                        .clicked()
                    {
                        self.actions.push(Action::CancelWait);
                    }
                });
            });
        }
        if external {
            banner(ui, palette.warning.gamma_multiply(0.16), |ui| {
                ui.label(RichText::new("⚠").color(palette.warning));
                ui.label(RichText::new("This file changed on disk since you opened it.").color(palette.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::secondary_button(ui, &palette, "Keep my version").clicked() {
                        self.actions.push(Action::KeepMine);
                    }
                    if widgets::secondary_button(ui, &palette, "Reload from disk").clicked() {
                        self.actions.push(Action::ReloadFromDisk);
                    }
                });
            });
        }
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        let palette = self.palette;
        Panel::bottom("status")
            .exact_size(STATUS_HEIGHT)
            .show_separator_line(false)
            .frame(Frame::new().fill(palette.chrome).inner_margin(Margin::symmetric(14, 0)))
            .show(ui, |ui| {
                let Some(doc) = self.docs.get(self.current) else { return };
                ui.horizontal_centered(|ui| {
                    let (state, color) = save_state(doc, &palette);
                    let (dot_rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(dot_rect.center(), 3.5, color);
                    ui.label(RichText::new(state).size(11.5).color(palette.secondary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let words = match &self.stats_cache {
                            Some((id, rev, words)) if *id == doc.record.id && *rev == doc.revision => *words,
                            _ => {
                                let words = text::word_count(&doc.text);
                                self.stats_cache = Some((doc.record.id.clone(), doc.revision, words));
                                words
                            }
                        };
                        let chars = doc.text.chars().count();
                        let (start, end) = doc.selection;
                        let (line, col) = text::line_col(&doc.text, end);
                        let mut info =
                            format!("{words} word{}  ·  {chars} characters", if words == 1 { "" } else { "s" });
                        if end > start {
                            info = format!("{} selected  ·  {info}", end - start);
                        }
                        info = format!("Ln {line}, Col {col}  ·  {info}");
                        ui.label(RichText::new(info).size(11.5).color(palette.faint));
                    });
                });
            });
    }

    fn central(&mut self, ui: &mut Ui) {
        let palette = self.palette;
        egui::CentralPanel::default()
            .frame(Frame::new().fill(palette.chrome).inner_margin(Margin { left: 8, right: 8, top: 0, bottom: 0 }))
            .show(ui, |ui| {
                Frame::new()
                    .fill(palette.canvas)
                    .stroke(Stroke::new(1.0, palette.border))
                    .corner_radius(CornerRadius::same(12))
                    .show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        self.banners(ui);
                        if self.find.open && self.view != ViewMode::Preview {
                            self.find_bar(ui);
                        }
                        match self.view {
                            ViewMode::Editor => self.editor(ui),
                            ViewMode::Preview => self.preview(ui),
                            ViewMode::Split => {
                                let rect = ui.available_rect_before_wrap();
                                let half = rect.width() / 2.0;
                                let left = egui::Rect::from_min_size(rect.min, vec2(half, rect.height()));
                                let right =
                                    egui::Rect::from_min_max(egui::pos2(rect.left() + half, rect.top()), rect.max);
                                ui.painter().vline(
                                    rect.left() + half,
                                    rect.y_range().shrink(12.0),
                                    Stroke::new(1.0, palette.border),
                                );
                                let mut left_ui = ui.new_child(egui::UiBuilder::new().max_rect(left));
                                self.editor(&mut left_ui);
                                let mut right_ui = ui.new_child(egui::UiBuilder::new().max_rect(right));
                                self.preview(&mut right_ui);
                                ui.allocate_rect(rect, Sense::hover());
                            }
                        }
                    });
            });
    }

    fn column_geometry(&self, available: f32) -> (f32, f32) {
        let side_min = 28.0;
        let max =
            if self.settings.comfortable_width { (self.settings.font_size * 46.0).max(560.0) } else { f32::INFINITY };
        let column = (available - side_min * 2.0).min(max).max(120.0);
        let side = ((available - column) / 2.0).max(8.0);
        (column, side)
    }

    fn editor(&mut self, ui: &mut Ui) {
        let palette = self.palette;
        let style = self.editor_style();
        let wrap = self.settings.wrap;
        let highlights = if self.find.open {
            Highlights { matches: self.find.matches.ranges.clone(), current: self.find.current }
        } else {
            Highlights::default()
        };
        let focus = self.modal.is_none() && std::mem::take(&mut self.focus_editor);
        let scroll_to = self.scroll_to.take();
        let (column, side) = self.column_geometry(ui.available_width());
        let viewport_height = ui.available_height();
        let index = self.current;
        let cache = &mut self.highlight_cache;
        let actions = &mut self.actions;
        let Some(doc) = self.docs.get_mut(index) else { return };
        let id = doc.editor_id();
        let mut changed = false;
        let mut selection = None;

        let mut layouter = |ui: &Ui, buffer: &dyn egui::TextBuffer, wrap_width: f32| {
            let source = buffer.as_str();
            let mut hasher = std::hash::DefaultHasher::new();
            source.hash(&mut hasher);
            palette.dark.hash(&mut hasher);
            style.font_size.to_bits().hash(&mut hasher);
            style.line_spacing.to_bits().hash(&mut hasher);
            style.monospace.hash(&mut hasher);
            highlights.matches.hash(&mut hasher);
            highlights.current.hash(&mut hasher);
            let key = hasher.finish();
            if cache.as_ref().map(|c| c.0) != Some(key) {
                *cache = Some((key, markdown::highlight(source, &palette, style, &highlights)));
            }
            let mut job = cache.as_ref().expect("filled above").1.clone();
            job.wrap.max_width = if wrap { wrap_width } else { f32::INFINITY };
            ui.fonts_mut(|f| f.layout_job(job))
        };

        let scroll = if wrap { egui::ScrollArea::vertical() } else { egui::ScrollArea::both() };
        scroll.id_salt(("editor-scroll", &doc.record.id)).auto_shrink(false).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.add_space(side);
                ui.vertical(|ui| {
                    let top = 26.0;
                    ui.add_space(top);
                    let output = egui::TextEdit::multiline(&mut doc.text)
                        .id(id)
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .background_color(Color32::TRANSPARENT)
                        .hint_text(
                            RichText::new(
                                "Write your prompt here. Markdown works: # headings, - lists, **bold**, `code`.",
                            )
                            .color(palette.faint),
                        )
                        .desired_width(if wrap { column } else { f32::INFINITY })
                        .min_size(vec2(column, (viewport_height - top - 40.0).max(80.0)))
                        .lock_focus(true)
                        .layouter(&mut layouter)
                        .show(ui);
                    let response = &output.response.response;
                    if response.changed() {
                        changed = true;
                    }
                    if focus {
                        response.request_focus();
                    }
                    if let Some(range) = output.cursor_range {
                        let (a, b) = (range.primary.index.0, range.secondary.index.0);
                        selection = Some((a.min(b), a.max(b)));
                    }
                    if let Some(c) = scroll_to {
                        let rect =
                            output.galley.pos_from_cursor(CCursor::new(c)).translate(output.galley_pos.to_vec2());
                        ui.scroll_to_rect(rect.expand(48.0), Some(Align::Center));
                    }
                    response.context_menu(|ui| {
                        ui.set_min_width(200.0);
                        for (label, action) in [
                            ("Bold", Action::Format("**", "**")),
                            ("Italic", Action::Format("*", "*")),
                            ("Inline code", Action::Format("`", "`")),
                        ] {
                            if ui.button(label).clicked() {
                                actions.push(action);
                            }
                        }
                        ui.menu_button("Turn into", |ui| {
                            for (label, prefix) in [
                                ("Heading 1", "# "),
                                ("Heading 2", "## "),
                                ("Heading 3", "### "),
                                ("Bullet list", "- "),
                                ("Numbered list", "1. "),
                                ("Quote", "> "),
                            ] {
                                if ui.button(label).clicked() {
                                    actions.push(Action::TurnInto(prefix));
                                }
                            }
                        });
                        ui.separator();
                        if ui.button("Create snippet from selection…").clicked() {
                            actions.push(Action::CreateSnippet);
                        }
                        if ui.button("Copy entire prompt").clicked() {
                            actions.push(Action::CopyAll);
                        }
                    });
                    ui.add_space(40.0);
                });
                ui.add_space(side);
            });
        });

        if changed {
            self.on_text_changed();
        }
        if let (Some(sel), Some(doc)) = (selection, self.docs.get_mut(index)) {
            doc.selection = sel;
        }
    }

    fn preview(&mut self, ui: &mut Ui) {
        let palette = self.palette;
        let Some(doc) = self.docs.get(self.current) else { return };
        let fresh = matches!(&self.preview_cache, Some((id, rev, _)) if *id == doc.record.id && *rev == doc.revision);
        if !fresh {
            self.preview_cache = Some((doc.record.id.clone(), doc.revision, markdown::parse_blocks(&doc.text)));
        }
        let id = doc.record.id.clone();
        let (column, side) = self.column_geometry(ui.available_width());
        let base = self.settings.font_size;
        let Some((_, _, blocks)) = &self.preview_cache else { return };
        egui::ScrollArea::vertical().id_salt(("preview-scroll", id)).auto_shrink(false).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_width(column);
                    ui.add_space(26.0);
                    markdown::show_preview(ui, blocks, &palette, base);
                    ui.add_space(48.0);
                });
            });
        });
    }

    fn find_bar(&mut self, ui: &mut Ui) {
        let palette = self.palette;
        let mut actions = Vec::new();
        Frame::new().inner_margin(Margin { left: 14, right: 14, top: 10, bottom: 10 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                widgets::icon(ui, Icon::Search, palette.faint);
                let find_id = Id::unique("find-query");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.find.query)
                        .id(find_id)
                        .hint_text("Find in prompt")
                        .desired_width((ui.available_width() - 330.0).clamp(140.0, 420.0)),
                );
                if std::mem::take(&mut self.find.focus_query) {
                    response.request_focus();
                    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), find_id) {
                        let len = self.find.query.chars().count();
                        state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::two(CCursor::new(0), CCursor::new(len))));
                        egui::TextEdit::store_state(ui.ctx(), find_id, state);
                    }
                }
                if response.changed() {
                    self.find.key = None;
                }
                if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    actions.push(if ui.input(|i| i.modifiers.shift) { Action::FindPrevious } else { Action::FindNext });
                    response.request_focus();
                }
                if response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    actions.push(Action::CloseFind);
                }
                let count = self.find.matches.ranges.len();
                let label = if let Some(error) = &self.find.matches.error {
                    RichText::new(error.chars().take(40).collect::<String>()).color(palette.warning)
                } else if self.find.query.is_empty() {
                    RichText::new("").color(palette.faint)
                } else if count == 0 {
                    RichText::new("No matches").color(palette.warning)
                } else {
                    let current = self.find.current.map_or(0, |c| c + 1);
                    RichText::new(format!("{current} of {count}{}", if self.find.matches.truncated { "+" } else { "" }))
                        .color(palette.secondary)
                };
                // A fixed-width slot, so the buttons don't jump as the count or an error changes.
                let error = self.find.matches.error.clone();
                ui.allocate_ui_with_layout(vec2(124.0, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.set_min_width(124.0);
                    let response = ui.add(egui::Label::new(label.size(12.0)).truncate());
                    if let Some(error) = error {
                        response.on_hover_text(error);
                    }
                });
                if widgets::icon_button(ui, &palette, Icon::ChevronUp, "Previous match (⇧⌘G)", false).clicked() {
                    actions.push(Action::FindPrevious);
                }
                if widgets::icon_button(ui, &palette, Icon::ChevronDown, "Next match (⌘G)", false).clicked() {
                    actions.push(Action::FindNext);
                }
                ui.add_space(4.0);
                let mut options_changed = false;
                if widgets::chip(ui, &palette, "Aa", self.find.options.case_sensitive, "Match case").clicked() {
                    self.find.options.case_sensitive ^= true;
                    options_changed = true;
                }
                if widgets::chip(ui, &palette, "Word", self.find.options.whole_word, "Whole words only").clicked() {
                    self.find.options.whole_word ^= true;
                    options_changed = true;
                }
                if widgets::chip(ui, &palette, ".*", self.find.options.regex, "Regular expression").clicked() {
                    self.find.options.regex ^= true;
                    options_changed = true;
                }
                if self.find.scope.is_some()
                    && widgets::chip(
                        ui,
                        &palette,
                        "In selection",
                        self.find.in_selection,
                        "Search only the text that was selected",
                    )
                    .clicked()
                {
                    self.find.in_selection ^= true;
                    options_changed = true;
                }
                if options_changed {
                    self.find.key = None;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::icon_button(ui, &palette, Icon::Close, "Close (Esc)", false).clicked() {
                        actions.push(Action::CloseFind);
                    }
                    if !self.find.replace
                        && ui
                            .add(
                                egui::Button::new(RichText::new("Replace…").size(12.5).color(palette.secondary))
                                    .frame(false),
                            )
                            .clicked()
                    {
                        self.find.replace = true;
                    }
                });
            });
            if self.find.replace {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(26.0);
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.find.replacement)
                            .hint_text(if self.find.options.regex {
                                "Replace with ($1 for groups)"
                            } else {
                                "Replace with"
                            })
                            .desired_width((ui.available_width() - 330.0 + 26.0).clamp(140.0, 420.0)),
                    );
                    if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        actions.push(Action::ReplaceOne);
                        response.request_focus();
                    }
                    if widgets::secondary_button(ui, &palette, "Replace").clicked() {
                        actions.push(Action::ReplaceOne);
                    }
                    if widgets::secondary_button(ui, &palette, "Replace all").clicked() {
                        actions.push(Action::ReplaceAll);
                    }
                });
            }
        });
        let rect = ui.min_rect();
        ui.painter().hline(rect.x_range().shrink(1.0), ui.cursor().top(), Stroke::new(1.0, palette.border));
        self.actions.extend(actions);
    }

    fn toasts_overlay(&mut self, ctx: &egui::Context) {
        let now = std::time::Instant::now();
        self.toasts.retain(|t| t.until > now);
        if self.toasts.is_empty() {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        let palette = self.palette;
        egui::Area::new(Id::unique("toasts"))
            .anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -(STATUS_HEIGHT + 14.0)))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                for toast in &self.toasts {
                    let accent = match toast.kind {
                        ToastKind::Info => palette.accent,
                        ToastKind::Success => palette.success,
                        ToastKind::Warning => palette.warning,
                    };
                    Frame::new()
                        .fill(if palette.dark { palette.surface } else { Color32::from_rgb(0x2B, 0x29, 0x31) })
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(14, 9))
                        .shadow(egui::Shadow {
                            offset: [0, 4],
                            blur: 16,
                            spread: 0,
                            color: Color32::from_black_alpha(60),
                        })
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").size(9.0).color(accent));
                                ui.label(
                                    RichText::new(&toast.text).size(12.5).color(Color32::from_rgb(0xF2, 0xEF, 0xF6)),
                                );
                            });
                        });
                    ui.add_space(6.0);
                }
            });
    }
}

fn banner(ui: &mut Ui, fill: Color32, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius { nw: 11, ne: 11, sw: 0, se: 0 })
        .inner_margin(Margin::symmetric(14, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(add);
        });
}

fn doc_status(doc: &crate::app::Doc, palette: &crate::theme::Palette) -> (&'static str, Color32) {
    if doc.changed_externally {
        ("Changed on disk", palette.warning)
    } else if doc.record.path.is_some() && doc.dirty() {
        ("Edited", palette.secondary)
    } else if doc.record.path.is_none() {
        ("Draft", palette.faint)
    } else {
        ("", palette.faint)
    }
}

fn save_state(doc: &crate::app::Doc, palette: &crate::theme::Palette) -> (String, Color32) {
    let backed_up = doc.backed_up == doc.revision;
    match (&doc.record.path, doc.dirty()) {
        _ if doc.changed_externally => {
            ("The file changed on disk: reload it or save to choose".into(), palette.warning)
        }
        (Some(_), false) => ("Saved to file".into(), palette.success),
        (Some(_), true) if backed_up => ("Unsaved changes, backed up on this device".into(), palette.accent),
        (Some(_), true) => ("Unsaved changes".into(), palette.accent),
        (None, _) if doc.text.is_empty() => ("New draft".into(), palette.faint),
        (None, _) if backed_up => ("Draft backed up on this device, not saved to a file".into(), palette.faint),
        (None, _) => ("Draft".into(), palette.faint),
    }
}
