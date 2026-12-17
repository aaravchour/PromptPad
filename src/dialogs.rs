//! Modal sheets: command palette, outline, snippets, checkpoints, agent files,
//! text input, confirmations and messages. All support the keyboard: arrows
//! move, Enter chooses, Escape closes.

use crate::app::{Action, App, Modal, commands};
use crate::outline;
use crate::text;
use crate::widgets::{self, Icon};
use egui::{Color32, CornerRadius, Frame, Id, Key, Margin, Modifiers, RichText, Ui};

enum Outcome {
    Keep,
    Close,
    Then(Action),
}

fn sheet_frame(palette: &crate::theme::Palette) -> Frame {
    Frame::new()
        .fill(palette.canvas)
        .stroke(egui::Stroke::new(1.0, palette.border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(18))
        .shadow(egui::Shadow {
            offset: [0, 12],
            blur: 40,
            spread: 0,
            color: Color32::from_black_alpha(if palette.dark { 120 } else { 45 }),
        })
}

fn title(ui: &mut Ui, palette: &crate::theme::Palette, text: &str) {
    ui.label(RichText::new(text).size(16.0).strong().color(palette.text));
    ui.add_space(8.0);
}

/// Arrow keys move the selection within `count` items; returns true if Enter was pressed.
fn list_keys(ui: &Ui, selected: &mut usize, count: usize) -> bool {
    ui.input_mut(|i| {
        if count > 0 {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                *selected = (*selected + 1).min(count - 1);
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                *selected = selected.saturating_sub(1);
            }
        }
        i.consume_key(Modifiers::NONE, Key::Enter)
    })
}

fn search_field(ui: &mut Ui, query: &mut String, hint: &str, id: &str) -> egui::Response {
    let response =
        ui.add(egui::TextEdit::singleline(query).id(Id::unique(id)).hint_text(hint).desired_width(f32::INFINITY));
    if !response.has_focus() && !ui.ctx().memory(|m| m.focused().is_some()) {
        response.request_focus();
    }
    response
}

impl App {
    pub fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut modal) = self.modal.take() else { return };
        let palette = self.palette;
        let width = match modal {
            Modal::Checkpoints { .. } => (ctx.content_rect().width() - 80.0).clamp(420.0, 980.0),
            Modal::Palette { .. } | Modal::Outline { .. } | Modal::AgentFiles { .. } | Modal::Snippets { .. } => 520.0,
            _ => 420.0,
        };
        let mut outcome = Outcome::Keep;
        let response = egui::Modal::new(Id::unique("modal"))
            .frame(sheet_frame(&palette))
            .backdrop_color(Color32::from_black_alpha(if palette.dark { 110 } else { 60 }))
            .show(ctx, |ui| {
                ui.set_width(width);
                outcome = match &mut modal {
                    Modal::Palette { query, selected, docs_only } => self.palette_sheet(ui, query, selected, *docs_only),
                    Modal::Outline { query, selected } => self.outline_sheet(ui, query, selected),
                    Modal::Snippets { query, selected, items, preview } => self.snippets_sheet(ui, query, selected, items, preview),
                    Modal::Checkpoints { items, selected, content } => self.checkpoints_sheet(ui, items, selected, content),
                    Modal::AgentFiles { query, agents } => self.agent_sheet(ui, query, agents),
                    Modal::Input { title: heading, label, value, confirm, focus, .. } => {
                        title(ui, &palette, heading);
                        ui.label(RichText::new(label.as_str()).size(12.0).color(palette.secondary));
                        let response = ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY));
                        if std::mem::take(focus) {
                            response.request_focus();
                        }
                        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        ui.add_space(14.0);
                        let mut result = Outcome::Keep;
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let enabled = !value.trim().is_empty();
                            if ui.add_enabled_ui(enabled, |ui| widgets::primary_button(ui, &palette, confirm)).inner.clicked() || (enter && enabled) {
                                result = Outcome::Then(Action::SubmitInput);
                            }
                            if widgets::secondary_button(ui, &palette, "Cancel").clicked() {
                                result = Outcome::Close;
                            }
                        });
                        result
                    }
                    Modal::Confirm { title: heading, body, confirm, action, destructive } => {
                        title(ui, &palette, heading);
                        ui.label(RichText::new(body.as_str()).color(palette.secondary));
                        ui.add_space(16.0);
                        let mut result = Outcome::Keep;
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let button = if *destructive {
                                ui.add(
                                    egui::Button::new(RichText::new(confirm.as_str()).color(Color32::WHITE).strong())
                                        .fill(Color32::from_rgb(0xC2, 0x41, 0x3B))
                                        .corner_radius(CornerRadius::same(7))
                                        .min_size(egui::vec2(0.0, 28.0)),
                                )
                            } else {
                                widgets::primary_button(ui, &palette, confirm)
                            };
                            if button.clicked() {
                                result = Outcome::Then(action.clone());
                            }
                            if widgets::secondary_button(ui, &palette, "Cancel").clicked() {
                                result = Outcome::Close;
                            }
                        });
                        result
                    }
                    Modal::Message { title: heading, body } => {
                        title(ui, &palette, heading);
                        ui.label(RichText::new(body.as_str()).color(palette.secondary));
                        ui.add_space(16.0);
                        let mut result = Outcome::Keep;
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::primary_button(ui, &palette, "OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                                result = Outcome::Close;
                            }
                        });
                        result
                    }
                    Modal::Conflict { doc_id, message } => {
                        title(ui, &palette, "The file changed outside PromptPad");
                        ui.label(RichText::new(format!("{message}\n\nYour text is still backed up on this device. Choose how to continue.")).color(palette.secondary));
                        ui.add_space(16.0);
                        let mut result = Outcome::Keep;
                        ui.horizontal(|ui| {
                            if widgets::secondary_button(ui, &palette, "Keep editing").clicked() {
                                result = Outcome::Close;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if widgets::primary_button(ui, &palette, "Save as a new file…").clicked() {
                                    result = Outcome::Then(Action::SaveAs);
                                }
                                if widgets::secondary_button(ui, &palette, "Overwrite").on_hover_text("Replace the file on disk with your version").clicked() {
                                    result = Outcome::Then(Action::Overwrite(doc_id.clone()));
                                }
                                if widgets::secondary_button(ui, &palette, "Reload theirs").on_hover_text("Discard your changes and load the file from disk").clicked() {
                                    result = Outcome::Then(Action::ReloadFromDisk);
                                }
                            });
                        });
                        result
                    }
                    Modal::QuitWithoutBackup => {
                        title(ui, &palette, "Local backup failed");
                        ui.label(RichText::new("PromptPad could not back up your latest changes. If you quit now, unsaved text may be lost.").color(palette.secondary));
                        ui.add_space(16.0);
                        let mut result = Outcome::Keep;
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::secondary_button(ui, &palette, "Quit anyway").clicked() {
                                result = Outcome::Then(Action::QuitAnyway);
                            }
                            if widgets::primary_button(ui, &palette, "Keep PromptPad open").clicked() {
                                result = Outcome::Close;
                            }
                        });
                        result
                    }
                };
            });
        if response.should_close() && matches!(outcome, Outcome::Keep) {
            outcome = Outcome::Close;
        }
        match outcome {
            Outcome::Keep => self.modal = Some(modal),
            Outcome::Close => {
                self.focus_editor = true;
            }
            Outcome::Then(action) => {
                // Input submission reads the modal back, so put it in place first.
                if action == Action::SubmitInput {
                    self.modal = Some(modal);
                }
                self.focus_editor = true;
                self.actions.push(action);
            }
        }
    }

    fn palette_sheet(&mut self, ui: &mut Ui, query: &mut String, selected: &mut usize, docs_only: bool) -> Outcome {
        let palette = self.palette;
        let response = search_field(
            ui,
            query,
            if docs_only { "Switch to a prompt" } else { "Type a command or prompt name" },
            "palette-search",
        );
        if response.changed() {
            *selected = 0;
        }
        ui.add_space(8.0);
        let needle = query.to_lowercase();
        let mut entries: Vec<(String, String, Action)> = Vec::new();
        for (i, doc) in self.docs.iter().enumerate() {
            let title = doc.title();
            if title.to_lowercase().contains(&needle) {
                entries.push((title, "Open prompt".into(), Action::SwitchTo(i)));
            }
        }
        if !docs_only {
            for command in commands() {
                if command.label.to_lowercase().contains(&needle) || command.group.to_lowercase().contains(&needle) {
                    let shortcut = command.shortcut.map(|s| ui.ctx().format_shortcut(&s)).unwrap_or_default();
                    entries.push((
                        command.label.to_string(),
                        format!("{} {}", command.group, shortcut).trim().to_string(),
                        command.action,
                    ));
                }
            }
        }
        let open_ids: Vec<String> = self.docs.iter().map(|d| d.record.id.clone()).collect();
        for draft in self.store.list_drafts(false, query) {
            if !open_ids.contains(&draft.id) {
                entries.push((draft.title, "Library".into(), Action::OpenDraft(draft.id)));
            }
        }
        let enter = list_keys(ui, selected, entries.len());
        let mut outcome = Outcome::Keep;
        egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
            if entries.is_empty() {
                ui.label(RichText::new("No matches").color(palette.faint));
            }
            for (i, (label, detail, action)) in entries.iter().enumerate() {
                let is_selected = i == *selected;
                let row = widgets::list_row(ui, &palette, is_selected, None, label, "", Some(detail));
                if is_selected && enter || row.clicked() {
                    outcome = Outcome::Then(action.clone());
                }
                if is_selected {
                    row.scroll_to_me(None);
                }
            }
        });
        outcome
    }

    fn outline_sheet(&mut self, ui: &mut Ui, query: &mut String, selected: &mut usize) -> Outcome {
        let palette = self.palette;
        title(ui, &palette, "Jump to heading");
        let response = search_field(ui, query, "Filter headings", "outline-search");
        if response.changed() {
            *selected = 0;
        }
        ui.add_space(8.0);
        let Some(doc) = self.current_doc() else { return Outcome::Close };
        let headings = outline::parse(&doc.text);
        let current = outline::section_at(&headings, doc.caret_byte());
        let needle = query.to_lowercase();
        let visible: Vec<(usize, &outline::Heading)> =
            headings.iter().enumerate().filter(|(_, h)| h.title.to_lowercase().contains(&needle)).collect();
        if query.is_empty()
            && !response.changed()
            && *selected == 0
            && let Some(c) = current
            && let Some(pos) = visible.iter().position(|(i, _)| *i == c)
        {
            *selected = pos;
        }
        let enter = list_keys(ui, selected, visible.len());
        let mut outcome = Outcome::Keep;
        egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show(ui, |ui| {
            if headings.is_empty() {
                ui.label(
                    RichText::new("This prompt has no headings yet. Start a line with # to add one.")
                        .color(palette.faint),
                );
            }
            for (pos, (_, heading)) in visible.iter().enumerate() {
                let is_selected = pos == *selected;
                ui.horizontal(|ui| {
                    ui.add_space((heading.level.saturating_sub(1)) as f32 * 16.0);
                    let label = if heading.title.is_empty() { "(empty heading)" } else { heading.title.as_str() };
                    let row = widgets::list_row(
                        ui,
                        &palette,
                        is_selected,
                        None,
                        label,
                        "",
                        Some(&format!("H{}", heading.level)),
                    );
                    if is_selected && enter || row.clicked() {
                        outcome = Outcome::Then(Action::JumpTo(heading.start));
                    }
                    if is_selected {
                        row.scroll_to_me(None);
                    }
                });
            }
        });
        outcome
    }

    fn snippets_sheet(
        &mut self,
        ui: &mut Ui,
        query: &mut String,
        selected: &mut usize,
        items: &mut [crate::store::SnippetRecord],
        preview: &mut Option<(String, String)>,
    ) -> Outcome {
        let palette = self.palette;
        title(ui, &palette, "Snippets");
        let response = search_field(ui, query, "Search snippets", "snippet-search");
        if response.changed() {
            *selected = 0;
        }
        ui.add_space(8.0);
        let needle = query.to_lowercase();
        let visible: Vec<&crate::store::SnippetRecord> =
            items.iter().filter(|s| s.title.to_lowercase().contains(&needle)).collect();
        let enter = list_keys(ui, selected, visible.len());
        let mut outcome = Outcome::Keep;
        egui::ScrollArea::vertical().id_salt("snippet-list").max_height(220.0).auto_shrink([false, true]).show(
            ui,
            |ui| {
                if visible.is_empty() {
                    ui.label(
                        RichText::new(if items.is_empty() {
                            "No snippets yet. Select text in a prompt and choose “From selection”."
                        } else {
                            "No matches"
                        })
                        .color(palette.faint),
                    );
                }
                for (i, snippet) in visible.iter().enumerate() {
                    let is_selected = i == *selected;
                    let row = widgets::list_row(
                        ui,
                        &palette,
                        is_selected,
                        Some((Icon::Document, palette.secondary)),
                        &snippet.title,
                        "",
                        None,
                    );
                    if row.clicked() {
                        *selected = i;
                    }
                    if row.double_clicked() || (is_selected && enter) {
                        outcome = Outcome::Then(Action::InsertSnippet(snippet.id.clone()));
                    }
                    row.context_menu(|ui| {
                        if ui.button("Remove snippet").clicked() {
                            self.actions.push(Action::RemoveSnippet(snippet.id.clone()));
                        }
                    });
                }
            },
        );
        let chosen = visible.get(*selected).map(|s| (*s).clone());
        if let Some(snippet) = &chosen {
            if preview.as_ref().map(|p| &p.0) != Some(&snippet.id) {
                let content = crate::fileio::read(&snippet.path).map(|r| r.text).unwrap_or_else(|e| e);
                *preview = Some((snippet.id.clone(), content));
            }
            if let Some((_, content)) = preview {
                ui.add_space(8.0);
                Frame::new()
                    .fill(palette.code_bg)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical().id_salt("snippet-preview").max_height(120.0).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(content.as_str()).monospace().size(12.0).color(palette.secondary));
                        });
                    });
            }
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let has_selection = self.current_doc().is_some_and(|d| d.selection.0 != d.selection.1);
            if ui
                .add_enabled_ui(has_selection, |ui| widgets::secondary_button(ui, &palette, "From selection"))
                .inner
                .clicked()
            {
                outcome = Outcome::Then(Action::CreateSnippet);
            }
            if widgets::secondary_button(ui, &palette, "Import…").clicked() {
                outcome = Outcome::Then(Action::ImportSnippet);
            }
            if let Some(snippet) = &chosen
                && widgets::secondary_button(ui, &palette, "Export…").clicked()
            {
                self.actions.push(Action::ExportSnippet(snippet.id.clone()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled_ui(chosen.is_some(), |ui| widgets::primary_button(ui, &palette, "Insert"))
                    .inner
                    .clicked()
                    && let Some(snippet) = &chosen
                {
                    outcome = Outcome::Then(Action::InsertSnippet(snippet.id.clone()));
                }
            });
        });
        outcome
    }

    fn checkpoints_sheet(
        &mut self,
        ui: &mut Ui,
        items: &mut [crate::store::CheckpointRecord],
        selected: &mut usize,
        content: &mut Option<(i64, String)>,
    ) -> Outcome {
        let palette = self.palette;
        title(ui, &palette, "Compare and restore checkpoints");
        let before = *selected;
        list_keys(ui, selected, items.len());
        let mut outcome = Outcome::Keep;
        let offset = crate::app::local_offset_seconds();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(220.0);
                egui::ScrollArea::vertical().id_salt("checkpoint-list").max_height(420.0).show(ui, |ui| {
                    for (i, item) in items.iter().enumerate() {
                        let local = item.created_at + offset;
                        let (y, m, d) = crate::app::civil_from_days(local.div_euclid(86_400));
                        let secs = local.rem_euclid(86_400);
                        let when = format!("{y}-{m:02}-{d:02} {:02}:{:02}", secs / 3600, (secs % 3600) / 60);
                        if widgets::list_row(ui, &palette, i == *selected, None, &item.name, &when, None).clicked() {
                            *selected = i;
                        }
                    }
                });
            });
            if (before != *selected || content.as_ref().map(|c| c.0) != items.get(*selected).map(|i| i.id))
                && let Some(item) = items.get(*selected)
            {
                *content = Some((item.id, self.store.load_checkpoint(item.id)));
            }
            let current_text = self.current_doc().map(|d| d.disk_text()).unwrap_or_default();
            let old_text = content.as_ref().map(|c| c.1.clone()).unwrap_or_default();
            let column = ((ui.available_width() - 12.0) / 2.0).max(120.0);
            for (heading, this, other, removed_color) in [
                ("Checkpoint", &old_text, &current_text, palette.warning.gamma_multiply(0.18)),
                ("Current prompt", &current_text, &old_text, palette.success.gamma_multiply(0.18)),
            ] {
                ui.vertical(|ui| {
                    ui.set_width(column);
                    widgets::caption(ui, &palette, heading);
                    Frame::new()
                        .fill(palette.code_bg)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt(heading)
                                .max_height(380.0)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    let other_lines: std::collections::HashSet<&str> = other.lines().collect();
                                    for line in this.lines() {
                                        let differs = !other_lines.contains(line);
                                        let text = RichText::new(if line.is_empty() { " " } else { line })
                                            .monospace()
                                            .size(12.0)
                                            .color(palette.text);
                                        let text = if differs { text.background_color(removed_color) } else { text };
                                        ui.label(text);
                                    }
                                });
                        });
                });
            }
        });
        ui.label(RichText::new("Highlighted lines appear in only one version.").size(11.5).color(palette.faint));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if widgets::secondary_button(ui, &palette, "New checkpoint…").clicked() {
                outcome = Outcome::Then(Action::Checkpoint);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(item) = items.get(*selected)
                    && widgets::primary_button(ui, &palette, "Restore this checkpoint")
                        .on_hover_text("Your current text is kept as a checkpoint first")
                        .clicked()
                {
                    outcome = Outcome::Then(Action::RestoreCheckpoint(item.id));
                }
                if widgets::secondary_button(ui, &palette, "Close").clicked() {
                    outcome = Outcome::Close;
                }
            });
        });
        outcome
    }

    fn agent_sheet(&mut self, ui: &mut Ui, query: &mut String, agents: &mut [crate::agents::Agent]) -> Outcome {
        let palette = self.palette;
        title(ui, &palette, "Agent files");
        ui.label(
            RichText::new("Instruction files your coding agents read: rules, memories, sub-agents, commands and skills. Nothing changes until you save.")
                .size(12.0)
                .color(palette.secondary),
        );
        ui.add_space(8.0);
        search_field(ui, query, "Filter files", "agent-search");
        ui.add_space(8.0);
        let needle = query.to_lowercase();
        let mut outcome = Outcome::Keep;
        let home = dirs::home_dir().unwrap_or_default();
        egui::ScrollArea::vertical().max_height(400.0).auto_shrink([false, true]).show(ui, |ui| {
            if agents.is_empty() {
                ui.label(RichText::new("No supported agents were found in your home folder. Add a folder to browse its Markdown files.").color(palette.faint));
            }
            for agent in agents.iter() {
                let files: Vec<_> = agent
                    .files
                    .iter()
                    .filter(|f| needle.is_empty() || f.relative_path.to_lowercase().contains(&needle) || agent.name.to_lowercase().contains(&needle))
                    .collect();
                if files.is_empty() && !needle.is_empty() {
                    continue;
                }
                let root = agent.root.strip_prefix(&home).map(|p| format!("~/{}", p.display())).unwrap_or_else(|_| agent.root.display().to_string());
                egui::CollapsingHeader::new(RichText::new(format!("{}   {}", agent.name, root)).color(palette.text))
                    .id_salt(&agent.id)
                    .default_open(true)
                    .show(ui, |ui| {
                        if agent.custom
                            && ui.add(egui::Button::new(RichText::new("Remove this folder").size(11.5).color(palette.secondary)).frame(false)).clicked() {
                                self.actions.push(Action::RemoveAgentFolder(agent.root.clone()));
                            }
                        if files.is_empty() {
                            ui.label(RichText::new("No Markdown files yet").color(palette.faint));
                        }
                        for file in files {
                            let subtitle = if file.exists { "" } else { "Not created yet; save to create it" };
                            let icon = if file.exists { (Icon::Document, palette.secondary) } else { (Icon::Plus, palette.accent) };
                            if widgets::list_row(ui, &palette, false, Some(icon), &file.relative_path, subtitle, None).on_hover_text(file.path.display().to_string()).clicked() {
                                outcome = Outcome::Then(Action::OpenAgentFile(file.path.clone(), file.exists));
                            }
                        }
                    });
            }
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if widgets::secondary_button(ui, &palette, "Add folder…").clicked() {
                outcome = Outcome::Then(Action::AddAgentFolder);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::secondary_button(ui, &palette, "Close").clicked() {
                    outcome = Outcome::Close;
                }
            });
        });
        let _ = text::word_count;
        outcome
    }
}
