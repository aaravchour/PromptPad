//! The library side panel: drafts, templates and folders.

use crate::app::{Action, App, LibraryFilter};
use crate::widgets::{self, Icon};
use egui::{Frame, Margin, Panel, RichText, Ui};

impl App {
    pub fn library_panel(&mut self, ui: &mut Ui) {
        let palette = self.palette;
        let response = Panel::left("library")
            .resizable(true)
            .default_size(self.settings.library_width)
            .size_range(240.0..=460.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(palette.chrome).inner_margin(Margin { left: 12, right: 6, top: 2, bottom: 8 }))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Library").size(15.0).strong().color(palette.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::icon_button(ui, &palette, Icon::Plus, "New prompt (⌘N)", false).clicked() {
                            self.actions.push(Action::NewPrompt);
                        }
                    });
                });
                ui.add_space(4.0);
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.library.search)
                        .hint_text("Search prompts and templates")
                        .desired_width(f32::INFINITY),
                );
                if search.changed() {
                    self.library.dirty = true;
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (label, filter) in [
                        ("All", LibraryFilter::All),
                        ("Prompts", LibraryFilter::Prompts),
                        ("Templates", LibraryFilter::Templates),
                        ("Starred", LibraryFilter::Starred),
                    ] {
                        if widgets::chip(ui, &palette, label, self.library.filter == filter, label).clicked() {
                            self.library.filter = filter;
                            self.library.dirty = true;
                        }
                    }
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    widgets::caption(ui, &palette, "Folders");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("New folder").size(11.5).color(palette.accent))
                                    .frame(false),
                            )
                            .clicked()
                        {
                            self.actions.push(Action::NewFolder);
                        }
                    });
                });
                let folders = self.library.folders.clone();
                let selected_folder = self.library.folder.clone();
                if widgets::list_row(
                    ui,
                    &palette,
                    selected_folder.is_none(),
                    Some((Icon::Template, palette.secondary)),
                    "All items",
                    "",
                    None,
                )
                .clicked()
                {
                    self.library.folder = None;
                    self.library.dirty = true;
                }
                for folder in &folders {
                    let selected = selected_folder.as_deref() == Some(folder.id.as_str());
                    let row = widgets::list_row(
                        ui,
                        &palette,
                        selected,
                        Some((Icon::Folder, palette.secondary)),
                        &folder.title,
                        "",
                        None,
                    );
                    if row.clicked() {
                        self.library.folder = Some(folder.id.clone());
                        self.library.dirty = true;
                    }
                    row.context_menu(|ui| {
                        if ui.button("Rename…").clicked() {
                            self.actions.push(Action::RenameFolder(folder.id.clone()));
                        }
                        if ui.button("Remove folder").clicked() {
                            self.actions.push(Action::DeleteFolder(folder.id.clone()));
                        }
                    });
                }
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);

                let current_id = self.current_doc().map(|d| d.record.id.clone());
                let items = self.library.items.clone();
                let footer_height = 44.0;
                egui::ScrollArea::vertical()
                    .max_height((ui.available_height() - footer_height).max(60.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if items.is_empty() {
                            ui.add_space(12.0);
                            let message = if !self.library.search.is_empty() {
                                "Nothing matches your search."
                            } else if self.library.folder.is_some() {
                                "This folder is empty. Right-click a prompt to move it here."
                            } else {
                                "Your prompts and templates appear here."
                            };
                            ui.label(RichText::new(message).size(12.5).color(palette.faint));
                        }
                        for item in &items {
                            let selected = current_id.as_deref() == Some(item.id.as_str());
                            let icon = if item.template {
                                (Icon::Template, palette.accent)
                            } else if item.starred {
                                (Icon::StarFilled, palette.accent)
                            } else {
                                (Icon::Document, palette.secondary)
                            };
                            let trailing = if item.open && !selected { Some("open") } else { None };
                            let row = widgets::list_row(
                                ui,
                                &palette,
                                selected,
                                Some(icon),
                                &item.title,
                                &item.subtitle,
                                trailing,
                            );
                            if row.clicked() {
                                self.actions.push(if item.template {
                                    Action::OpenTemplate(item.id.clone())
                                } else {
                                    Action::OpenDraft(item.id.clone())
                                });
                            }
                            row.context_menu(|ui| {
                                ui.set_min_width(190.0);
                                if item.template {
                                    if ui.button("New prompt from template").clicked() {
                                        self.actions.push(Action::OpenTemplate(item.id.clone()));
                                    }
                                } else {
                                    if ui.button("Open").clicked() {
                                        self.actions.push(Action::OpenDraft(item.id.clone()));
                                    }
                                    if ui.button(if item.starred { "Remove star" } else { "Star" }).clicked() {
                                        self.actions.push(Action::ToggleStar(item.id.clone()));
                                    }
                                    if ui.button("Duplicate").clicked() {
                                        self.actions.push(Action::DuplicateDraft(item.id.clone()));
                                    }
                                }
                                ui.menu_button("Move to folder", |ui| {
                                    if ui.button("No folder").clicked() {
                                        self.actions.push(Action::MoveToFolder {
                                            id: item.id.clone(),
                                            template: item.template,
                                            folder: None,
                                        });
                                    }
                                    for folder in &folders {
                                        let mark = if item.folder_id.as_deref() == Some(folder.id.as_str()) {
                                            "✓ "
                                        } else {
                                            ""
                                        };
                                        if ui.button(format!("{mark}{}", folder.title)).clicked() {
                                            self.actions.push(Action::MoveToFolder {
                                                id: item.id.clone(),
                                                template: item.template,
                                                folder: Some(folder.id.clone()),
                                            });
                                        }
                                    }
                                    if folders.is_empty() {
                                        ui.label(RichText::new("No folders yet").color(palette.faint));
                                    }
                                });
                                ui.separator();
                                if item.template {
                                    if ui.button("Delete template").clicked() {
                                        self.actions.push(Action::DeleteTemplate(item.id.clone()));
                                    }
                                } else if ui.button("Remove from library…").clicked() {
                                    self.actions.push(Action::DeleteDraft(item.id.clone()));
                                }
                            });
                        }
                    });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if widgets::secondary_button(ui, &palette, "Save as template")
                        .on_hover_text("Keep this prompt as a reusable starting point")
                        .clicked()
                    {
                        self.actions.push(Action::SaveAsTemplate);
                    }
                    if widgets::secondary_button(ui, &palette, "Snippets").clicked() {
                        self.actions.push(Action::Snippets);
                    }
                });
            });
        let width = response.response.rect.width();
        if (width - self.settings.library_width).abs() > 1.0 && width > 0.0 {
            self.settings.library_width = width;
        }
    }
}
