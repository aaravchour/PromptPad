//! Small custom-painted widgets: icon buttons, segmented control, list rows.

use crate::theme::Palette;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Sidebar,
    More,
    Close,
    Plus,
    Folder,
    Document,
    Template,
    StarFilled,
    Search,
    ChevronUp,
    ChevronDown,
}

fn paint_icon(ui: &Ui, icon: Icon, rect: Rect, color: Color32) {
    let p = ui.painter();
    let c = rect.center();
    let s = Stroke::new(1.4, color);
    match icon {
        Icon::Sidebar => {
            let r = Rect::from_center_size(c, vec2(15.0, 12.0));
            p.rect_stroke(r, CornerRadius::same(3), s, egui::StrokeKind::Inside);
            p.vline(r.left() + 5.0, r.y_range().shrink(1.5), s);
        }
        Icon::More => {
            for dx in [-5.0, 0.0, 5.0] {
                p.circle_filled(c + vec2(dx, 0.0), 1.5, color);
            }
        }
        Icon::Close => {
            let d = 4.0;
            p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], s);
            p.line_segment([c + vec2(d, -d), c + vec2(-d, d)], s);
        }
        Icon::Plus => {
            let d = 5.0;
            p.hline((c.x - d)..=(c.x + d), c.y, s);
            p.vline(c.x, (c.y - d)..=(c.y + d), s);
        }
        Icon::Folder => {
            let r = Rect::from_center_size(c + vec2(0.0, 0.5), vec2(14.0, 10.0));
            p.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Inside);
            p.hline((r.left() + 1.0)..=(r.left() + 6.0), r.top() - 1.5, s);
        }
        Icon::Document => {
            let r = Rect::from_center_size(c, vec2(10.0, 13.0));
            p.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Inside);
            for dy in [-1.5, 1.5] {
                p.hline((r.left() + 2.5)..=(r.right() - 2.5), c.y + dy, Stroke::new(1.0, color));
            }
        }
        Icon::Template => {
            for (dx, dy) in [(-3.0, -3.0), (3.0, -3.0), (-3.0, 3.0), (3.0, 3.0)] {
                let r = Rect::from_center_size(c + vec2(dx, dy), vec2(4.6, 4.6));
                p.rect_stroke(r, CornerRadius::same(1), Stroke::new(1.2, color), egui::StrokeKind::Inside);
            }
        }
        Icon::StarFilled => {
            let mut points = Vec::new();
            for i in 0..10 {
                let angle = std::f32::consts::PI * (i as f32) / 5.0 - std::f32::consts::FRAC_PI_2;
                let r = if i % 2 == 0 { 6.0 } else { 2.6 };
                points.push(c + vec2(angle.cos() * r, angle.sin() * r));
            }
            // A star is not convex, but every point sees the centre: fill it as a fan of triangles.
            for i in 0..points.len() {
                let next = points[(i + 1) % points.len()];
                p.add(egui::Shape::convex_polygon(vec![c, points[i], next], color, Stroke::NONE));
            }
            p.add(egui::Shape::closed_line(points, Stroke::new(1.2, color)));
        }
        Icon::Search => {
            p.circle_stroke(c + vec2(-1.5, -1.5), 4.2, s);
            p.line_segment([c + vec2(1.6, 1.6), c + vec2(5.0, 5.0)], s);
        }
        Icon::ChevronUp | Icon::ChevronDown => {
            let dir = if icon == Icon::ChevronUp { -1.0 } else { 1.0 };
            p.line_segment([c + vec2(-4.0, -2.0 * dir), c + vec2(0.0, 2.0 * dir)], s);
            p.line_segment([c + vec2(0.0, 2.0 * dir), c + vec2(4.0, -2.0 * dir)], s);
        }
    }
}

/// A square, borderless icon button with a hover background and tooltip.
pub fn icon_button(ui: &mut Ui, palette: &Palette, icon: Icon, tooltip: &str, active: bool) -> Response {
    let size = vec2(28.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tooltip));
    let hovered = response.hovered();
    if active || hovered {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(7),
            if active { palette.accent_soft } else { palette.surface },
        );
    }
    let color = if active {
        palette.accent
    } else if hovered {
        palette.text
    } else {
        palette.secondary
    };
    paint_icon(ui, icon, rect, color);
    response.on_hover_text(tooltip)
}

pub fn icon(ui: &mut Ui, icon: Icon, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
    paint_icon(ui, icon, rect, color);
}

/// A segmented control; returns the newly chosen index if the user clicked one.
pub fn segmented(ui: &mut Ui, palette: &Palette, labels: &[(&str, &str)], selected: usize) -> Option<usize> {
    let font = FontId::proportional(12.5);
    let padding = 10.0;
    let height = 26.0;
    let widths: Vec<f32> = labels
        .iter()
        .map(|(l, _)| {
            ui.fonts_mut(|f| f.layout_no_wrap(l.to_string(), font.clone(), Color32::WHITE).size().x) + padding * 2.0
        })
        .collect();
    let total = widths.iter().sum::<f32>() + 4.0;
    let (outer, _) = ui.allocate_exact_size(vec2(total, height), Sense::hover());
    ui.painter().rect_filled(outer, CornerRadius::same(8), palette.surface);
    let mut x = outer.left() + 2.0;
    let mut chosen = None;
    for (i, ((label, tip), w)) in labels.iter().zip(&widths).enumerate() {
        let rect = Rect::from_min_size(pos2(x, outer.top() + 2.0), vec2(*w, height - 4.0));
        let response = ui.interact(rect, ui.scope_id().with(("segment", i)), Sense::click()).on_hover_text(*tip);
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, i == selected, *label));
        if i == selected {
            ui.painter().rect_filled(rect, CornerRadius::same(6), palette.canvas);
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.0, palette.border),
                egui::StrokeKind::Inside,
            );
        }
        let color = if i == selected || response.hovered() { palette.text } else { palette.secondary };
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, *label, font.clone(), color);
        if response.clicked() && i != selected {
            chosen = Some(i);
        }
        x += w;
    }
    chosen
}

/// A two-line, full-width selectable row for lists.
pub fn list_row(
    ui: &mut Ui,
    palette: &Palette,
    selected: bool,
    leading: Option<(Icon, Color32)>,
    title: &str,
    subtitle: &str,
    trailing: Option<&str>,
) -> Response {
    let height = if subtitle.is_empty() { 30.0 } else { 44.0 };
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, enabled, selected, title));
    let painter = ui.painter_at(rect);
    if selected {
        painter.rect_filled(rect, CornerRadius::same(8), palette.accent_soft);
    } else if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(8), palette.surface);
    }
    let mut x = rect.left() + 10.0;
    if let Some((icon, color)) = leading {
        let icon_rect = Rect::from_center_size(pos2(x + 9.0, rect.center().y), vec2(18.0, 18.0));
        paint_icon(ui, icon, icon_rect, color);
        x += 26.0;
    }
    let trailing_width = trailing
        .map(|t| {
            ui.fonts_mut(|f| f.layout_no_wrap(t.to_string(), FontId::proportional(11.0), Color32::WHITE).size().x)
                + 12.0
        })
        .unwrap_or(0.0);
    let text_width = (rect.right() - 10.0 - trailing_width - x).max(10.0);
    let title_color = if selected { palette.accent } else { palette.text };
    let title_pos = if subtitle.is_empty() { pos2(x, rect.center().y) } else { pos2(x, rect.top() + 14.0) };
    let title_galley = elide(ui, title, FontId::proportional(13.5), title_color, text_width);
    painter.galley(Pos2::new(title_pos.x, title_pos.y - title_galley.size().y / 2.0), title_galley, title_color);
    if !subtitle.is_empty() {
        let sub = elide(ui, subtitle, FontId::proportional(11.5), palette.faint, text_width);
        painter.galley(pos2(x, rect.top() + 23.0), sub, palette.faint);
    }
    if let Some(t) = trailing {
        painter.text(
            pos2(rect.right() - 10.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            t,
            FontId::proportional(11.0),
            palette.faint,
        );
    }
    response
}

fn elide(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap =
        egui::text::TextWrapping {
            max_width: width, max_rows: 1, break_anywhere: true, overflow_character: Some('…')
        };
    ui.fonts_mut(|f| f.layout_job(job))
}

/// A small uppercase section caption.
pub fn caption(ui: &mut Ui, palette: &Palette, text: &str) {
    ui.label(egui::RichText::new(text.to_uppercase()).size(10.5).color(palette.faint).extra_letter_spacing(0.6));
}

/// A filled accent button for the primary action in a group.
pub fn primary_button(ui: &mut Ui, palette: &Palette, label: &str) -> Response {
    let text_color = if palette.dark { Color32::from_rgb(0x1E, 0x1A, 0x2A) } else { Color32::WHITE };
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(text_color).strong())
            .fill(palette.accent)
            .corner_radius(CornerRadius::same(7))
            .min_size(Vec2::new(0.0, 28.0)),
    )
}

/// A bordered secondary button.
pub fn secondary_button(ui: &mut Ui, palette: &Palette, label: &str) -> Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(palette.text))
            .fill(palette.canvas)
            .stroke(Stroke::new(1.0, palette.border))
            .corner_radius(CornerRadius::same(7))
            .min_size(Vec2::new(0.0, 28.0)),
    )
}

/// A toggle chip used for find options and library filters.
pub fn chip(ui: &mut Ui, palette: &Palette, label: &str, on: bool, tooltip: &str) -> Response {
    let fill = if on { palette.accent_soft } else { Color32::TRANSPARENT };
    let color = if on { palette.accent } else { palette.secondary };
    let response = ui
        .add(
            egui::Button::new(egui::RichText::new(label).color(color).size(12.5))
                .fill(fill)
                .stroke(if on { Stroke::NONE } else { Stroke::new(1.0, palette.border) })
                .corner_radius(CornerRadius::same(13))
                .min_size(Vec2::new(0.0, 24.0)),
        )
        .on_hover_text(tooltip);
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, on, tooltip));
    response
}
