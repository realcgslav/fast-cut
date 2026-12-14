//! App look: dark, deep navy with the brand violet, TikTok Sans typefaces, Phosphor icons.

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, TextStyle, Visuals};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(0x0A, 0x0A, 0x12);
pub const PANEL: Color32 = Color32::from_rgb(0x11, 0x11, 0x1C);
pub const RAISED: Color32 = Color32::from_rgb(0x18, 0x18, 0x26);
pub const RAISED2: Color32 = Color32::from_rgb(0x20, 0x20, 0x31);
pub const LINE: Color32 = Color32::from_rgb(0x26, 0x26, 0x3A);
pub const LINE2: Color32 = Color32::from_rgb(0x33, 0x33, 0x4C);
pub const TEXT: Color32 = Color32::from_rgb(0xEC, 0xEC, 0xF4);
pub const DIM: Color32 = Color32::from_rgb(0x8E, 0x8E, 0xA8);
pub const FAINT: Color32 = Color32::from_rgb(0x5C, 0x5C, 0x76);
pub const ACCENT: Color32 = Color32::from_rgb(0x7C, 0x4D, 0xFF);
pub const ACCENT_HI: Color32 = Color32::from_rgb(0x9C, 0x7B, 0xFF);
pub const BRAND: Color32 = Color32::from_rgb(0x4F, 0x00, 0xFF);
pub const RED: Color32 = Color32::from_rgb(0xFF, 0x1F, 0x4F);
pub const GREEN: Color32 = Color32::from_rgb(0x2E, 0xE5, 0x9D);
pub const AMBER: Color32 = Color32::from_rgb(0xFF, 0xB0, 0x2E);
pub const CAP_LANE: Color32 = Color32::from_rgb(0x3A, 0x2A, 0x7A);
pub const OVL_LANE: Color32 = Color32::from_rgb(0x1F, 0x5A, 0x7A);
pub const VID_LANE: Color32 = Color32::from_rgb(0x2B, 0x2B, 0x55);
pub const AUD_LANE: Color32 = Color32::from_rgb(0x15, 0x4A, 0x3C);

pub const R_SM: u8 = 7;
/// height of all controls (buttons, lists, fields, sliders)
pub const CTRL_H: f32 = 30.0;
/// width of controls in inspector rows
pub const CTRL_W: f32 = 176.0;
pub const FIELD: Color32 = Color32::from_rgb(0x0D, 0x0D, 0x17);
pub const R_MD: u8 = 10;
pub const R_LG: u8 = 14;

pub fn medium() -> FontFamily {
    FontFamily::Name("medium".into())
}
pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}
pub fn mono() -> FontFamily {
    FontFamily::Monospace
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let add = |f: &mut FontDefinitions, name: &str, bytes: &'static [u8]| {
        f.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
    };
    add(&mut fonts, "tt400", include_bytes!("../../assets/ui-fonts/TikTokSans-400.ttf"));
    add(&mut fonts, "tt500", include_bytes!("../../assets/ui-fonts/TikTokSans-500.ttf"));
    add(&mut fonts, "tt700", include_bytes!("../../assets/ui-fonts/TikTokSans-700.ttf"));
    add(&mut fonts, "phosphor", egui_phosphor::Variant::Regular.font_bytes());
    add(&mut fonts, "phosphor-fill", egui_phosphor::Variant::Fill.font_bytes());
    let base: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let fam = |first: &str| -> Vec<String> {
        let mut v = vec![first.to_string(), "phosphor".to_string()];
        v.extend(base.iter().cloned());
        v
    };
    fonts.families.insert(FontFamily::Proportional, fam("tt400"));
    fonts.families.insert(medium(), fam("tt500"));
    fonts.families.insert(bold(), fam("tt700"));
    let mut fill = vec!["tt400".to_string(), "phosphor-fill".to_string()];
    fill.extend(base.iter().cloned());
    fonts.families.insert(FontFamily::Name("fill".into()), fill);
    if let Some(m) = fonts.families.get_mut(&FontFamily::Monospace) {
        m.push("phosphor".into());
    }
    ctx.set_fonts(fonts);

    let mut v = Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = RAISED;
    v.dark_mode = true;
    v.extreme_bg_color = FIELD;
    v.text_edit_bg_color = Some(FIELD);
    v.weak_text_color = Some(DIM);
    v.faint_bg_color = RAISED;
    v.code_bg_color = RAISED;
    v.window_stroke = Stroke::new(1.0, LINE2);
    v.window_corner_radius = CornerRadius::same(R_LG);
    v.menu_corner_radius = CornerRadius::same(R_MD);
    v.selection.bg_fill = ACCENT.gamma_multiply(0.55);
    v.selection.stroke = Stroke::new(1.0, ACCENT_HI);
    v.hyperlink_color = ACCENT_HI;
    v.override_text_color = None;
    v.widgets.noninteractive.bg_fill = PANEL;
    v.widgets.noninteractive.weak_bg_fill = PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(R_SM);
    v.widgets.inactive.bg_fill = RAISED2;
    v.widgets.inactive.weak_bg_fill = RAISED;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.corner_radius = CornerRadius::same(R_SM);
    v.widgets.hovered.bg_fill = Color32::from_rgb(0x2A, 0x2A, 0x40);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x24, 0x24, 0x38);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, LINE2);
    // panel dividers take their hover and drag colour from fg_stroke: accent instead of white
    v.widgets.hovered.fg_stroke = Stroke::new(1.5, ACCENT_HI);
    v.widgets.hovered.corner_radius = CornerRadius::same(R_SM);
    v.widgets.hovered.expansion = 0.0;
    v.widgets.active.bg_fill = ACCENT;
    v.widgets.active.weak_bg_fill = Color32::from_rgb(0x30, 0x30, 0x4A);
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT_HI);
    v.widgets.active.fg_stroke = Stroke::new(2.0, ACCENT);
    v.widgets.active.corner_radius = CornerRadius::same(R_SM);
    v.widgets.active.expansion = 0.0;
    v.widgets.open = v.widgets.hovered;
    v.widgets.open.bg_fill = RAISED2;
    v.widgets.open.weak_bg_fill = RAISED2;
    v.widgets.open.bg_stroke = Stroke::new(1.0, ACCENT.gamma_multiply(0.8));
    v.widgets.open.fg_stroke = Stroke::new(1.0, TEXT);
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    v.striped = false;
    v.popup_shadow = egui::epaint::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(140) };
    v.window_shadow = egui::epaint::Shadow { offset: [0, 16], blur: 48, spread: 0, color: Color32::from_black_alpha(160) };
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, v.clone());
    ctx.set_visuals_of(egui::Theme::Light, v);

    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(13.5, medium())),
            (TextStyle::Heading, FontId::new(22.0, bold())),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.button_padding = egui::vec2(10.0, 7.0);
        s.spacing.interact_size = egui::vec2(CTRL_H, CTRL_H);
        s.spacing.combo_height = 320.0;
        s.spacing.text_edit_width = CTRL_W;
        s.spacing.slider_width = CTRL_W;
        s.spacing.combo_width = CTRL_W;
        s.spacing.menu_margin = Margin::same(8);
        s.spacing.window_margin = Margin::same(16);
        s.spacing.scroll = egui::style::ScrollStyle::floating();
        s.interaction.tooltip_delay = 0.35;
        s.animation_time = 0.12;
    });
}

pub fn c32(c: crate::core::style::Rgb) -> Color32 {
    Color32::from_rgb(c.0, c.1, c.2)
}
pub fn rgb(c: Color32) -> crate::core::style::Rgb {
    crate::core::style::Rgb(c.r(), c.g(), c.b())
}

/// Quick palette for the colour picker (brand + classic caption colours).
pub const SWATCHES: [Color32; 14] = [
    Color32::from_rgb(0xFF, 0xFF, 0xFF),
    Color32::from_rgb(0x00, 0x00, 0x00),
    Color32::from_rgb(0x4F, 0x00, 0xFF),
    Color32::from_rgb(0x9C, 0x7B, 0xFF),
    Color32::from_rgb(0xDC, 0xCF, 0xFF),
    Color32::from_rgb(0xFF, 0x1F, 0x4F),
    Color32::from_rgb(0xFF, 0xD6, 0x00),
    Color32::from_rgb(0xFF, 0x8A, 0x00),
    Color32::from_rgb(0x2E, 0xE5, 0x9D),
    Color32::from_rgb(0x00, 0xC2, 0xFF),
    Color32::from_rgb(0x18, 0x1A, 0x35),
    Color32::from_rgb(0xFF, 0x6B, 0xD6),
    Color32::from_rgb(0xB8, 0xFF, 0x3C),
    Color32::from_rgb(0x88, 0x88, 0x99),
];
