//! Colours, fonts and egui styling shared by the whole window.

use egui::epaint::text::{FontData, FontInsert, FontPriority, InsertFontFamily, VariationCoords};
use egui::{Color32, CornerRadius, FontFamily, Stroke, Visuals};

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    /// Writing surface.
    pub canvas: Color32,
    /// Window chrome around the writing surface (header, library, status bar).
    pub chrome: Color32,
    /// Raised controls and hovered rows.
    pub surface: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub border: Color32,
    pub selection: Color32,
    pub match_bg: Color32,
    pub code_bg: Color32,
    pub warning: Color32,
    pub success: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

impl Palette {
    pub fn new(dark: bool) -> Palette {
        if dark {
            Palette {
                dark,
                canvas: hex(0x25242B),
                chrome: hex(0x1E1D23),
                surface: hex(0x38343E),
                text: hex(0xEEEAF3),
                secondary: hex(0xB5AEBE),
                faint: hex(0x7D7686),
                accent: hex(0xC1ABFA),
                accent_soft: hex(0x3A3150),
                border: hex(0x3A3640),
                selection: hex(0x4A3B65),
                match_bg: hex(0x5C4A1E),
                code_bg: hex(0x2E2C34),
                warning: hex(0xF2B866),
                success: hex(0x8FD6A8),
            }
        } else {
            Palette {
                dark,
                canvas: hex(0xFFFEFB),
                chrome: hex(0xF6F3F8),
                surface: hex(0xEDE8F2),
                text: hex(0x302E36),
                secondary: hex(0x726B7A),
                faint: hex(0xA49DAB),
                accent: hex(0x7055B5),
                accent_soft: hex(0xEEE8F8),
                border: hex(0xE2DDE8),
                selection: hex(0xDDD2F5),
                match_bg: hex(0xFCE9A8),
                code_bg: hex(0xF4F1F6),
                warning: hex(0xB4690E),
                success: hex(0x2E7D4F),
            }
        }
    }
}

pub fn weight(value: f32) -> VariationCoords {
    VariationCoords::new([(b"wght", value)])
}

/// Loads the platform's UI fonts when available; egui's bundled fonts stay as fallbacks.
pub fn install_fonts(ctx: &egui::Context) {
    let candidates: &[(&str, FontFamily)] = &[
        ("/System/Library/Fonts/SFNS.ttf", FontFamily::Proportional),
        ("/System/Library/Fonts/SFNSMono.ttf", FontFamily::Monospace),
        ("C:\\Windows\\Fonts\\segoeui.ttf", FontFamily::Proportional),
        ("C:\\Windows\\Fonts\\consola.ttf", FontFamily::Monospace),
        ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", FontFamily::Proportional),
        ("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", FontFamily::Monospace),
    ];
    let mut loaded_proportional = false;
    let mut loaded_monospace = false;
    for (path, family) in candidates {
        let already = match family {
            FontFamily::Monospace => loaded_monospace,
            _ => loaded_proportional,
        };
        if already {
            continue;
        }
        let Ok(bytes) = std::fs::read(path) else { continue };
        ctx.add_font(FontInsert::new(
            path,
            FontData::from_owned(bytes),
            vec![InsertFontFamily { family: family.clone(), priority: FontPriority::Highest }],
        ));
        match family {
            FontFamily::Monospace => loaded_monospace = true,
            _ => loaded_proportional = true,
        }
    }
}

fn visuals(palette: &Palette) -> Visuals {
    let mut visuals = if palette.dark { Visuals::dark() } else { Visuals::light() };
    visuals.panel_fill = palette.chrome;
    visuals.window_fill = palette.canvas;
    visuals.extreme_bg_color = palette.canvas;
    visuals.faint_bg_color = palette.surface;
    visuals.override_text_color = Some(palette.text);
    visuals.hyperlink_color = palette.accent;
    visuals.selection.bg_fill = palette.selection;
    visuals.selection.stroke = Stroke::new(1.0, palette.accent);
    visuals.text_cursor.stroke = Stroke::new(2.0, palette.accent);
    visuals.window_stroke = Stroke::new(1.0, palette.border);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.window_shadow.color = Color32::from_black_alpha(if palette.dark { 110 } else { 38 });
    visuals.popup_shadow.color = Color32::from_black_alpha(if palette.dark { 90 } else { 30 });

    let radius = CornerRadius::same(7);
    let w = &mut visuals.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, palette.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, palette.text);
    w.noninteractive.corner_radius = radius;
    w.inactive.bg_fill = palette.surface;
    w.inactive.weak_bg_fill = Color32::TRANSPARENT;
    w.inactive.bg_stroke = Stroke::NONE;
    w.inactive.fg_stroke = Stroke::new(1.0, palette.secondary);
    w.inactive.corner_radius = radius;
    w.hovered.bg_fill = palette.surface;
    w.hovered.weak_bg_fill = palette.surface;
    w.hovered.bg_stroke = Stroke::NONE;
    w.hovered.fg_stroke = Stroke::new(1.0, palette.text);
    w.hovered.corner_radius = radius;
    w.hovered.expansion = 0.0;
    w.active.bg_fill = palette.accent_soft;
    w.active.weak_bg_fill = palette.accent_soft;
    w.active.bg_stroke = Stroke::NONE;
    w.active.fg_stroke = Stroke::new(1.0, palette.accent);
    w.active.corner_radius = radius;
    w.active.expansion = 0.0;
    w.open.weak_bg_fill = palette.surface;
    w.open.bg_fill = palette.surface;
    w.open.corner_radius = radius;

    visuals
}

/// Configures both the light and the dark theme; egui switches between them with the system.
pub fn apply(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.menu_margin = egui::Margin::same(6);
        style.spacing.interact_size.y = 28.0;
        style.interaction.selectable_labels = false;
        use egui::{FontId, TextStyle};
        style.text_styles = [
            (TextStyle::Small, FontId::proportional(11.5)),
            (TextStyle::Body, FontId::proportional(13.5)),
            (TextStyle::Button, FontId::proportional(13.5)),
            (TextStyle::Heading, FontId::proportional(17.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
    });
    ctx.set_visuals_of(egui::Theme::Light, visuals(&Palette::new(false)));
    ctx.set_visuals_of(egui::Theme::Dark, visuals(&Palette::new(true)));
}
