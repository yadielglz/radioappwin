use egui::{Color32, CornerRadius, Margin, Stroke, Style, Visuals};

pub const BG_APP: Color32 = Color32::from_rgb(0x09, 0x0D, 0x14);
pub const BG_PANEL: Color32 = Color32::from_rgb(0x11, 0x18, 0x27);
pub const BG_PANEL_ALT: Color32 = Color32::from_rgb(0x15, 0x1F, 0x30);
pub const BG_CARD: Color32 = Color32::from_rgb(0x1A, 0x25, 0x3A);
pub const BG_CARD_HOVER: Color32 = Color32::from_rgb(0x23, 0x32, 0x4D);
pub const BG_DECK: Color32 = Color32::from_rgb(0x0B, 0x1C, 0x30);
pub const BG_WELL: Color32 = Color32::from_rgb(0x08, 0x12, 0x1E);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF9, 0xFA, 0xFB);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0xD1, 0xD5, 0xDB);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x9C, 0xA3, 0xAF);

pub const PRIMARY: Color32 = Color32::from_rgb(0x02, 0x84, 0xC7);
pub const PRIMARY_GLOW: Color32 = Color32::from_rgb(0x38, 0xBD, 0xF8);
pub const ACCENT_CYAN: Color32 = Color32::from_rgb(0x06, 0xB6, 0xD4);

pub const LIVE_GREEN: Color32 = Color32::from_rgb(0x10, 0xB9, 0x81);
pub const LIVE_GREEN_SOFT: Color32 = Color32::from_rgb(0x06, 0x4E, 0x3B);
pub const LIVE_GREEN_GLOW: Color32 = Color32::from_rgb(0x34, 0xD3, 0x99);

pub const WARNING_AMBER: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
pub const WARNING_AMBER_SOFT: Color32 = Color32::from_rgb(0x78, 0x35, 0x0F);

pub const DANGER_RED: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);
pub const DANGER_RED_SOFT: Color32 = Color32::from_rgb(0x7F, 0x1D, 0x1D);

pub const PURPLE_CART: Color32 = Color32::from_rgb(0x8B, 0x5C, 0xF6);
pub const PURPLE_SOFT: Color32 = Color32::from_rgb(0x2E, 0x10, 0x65);

pub const BORDER_SOFT: Color32 = Color32::from_rgb(0x1F, 0x29, 0x37);
pub const BORDER_MEDIUM: Color32 = Color32::from_rgb(0x33, 0x41, 0x55);

pub fn apply_studio_theme(ctx: &egui::Context) {
    load_native_system_fonts(ctx);

    let mut style = Style::default();
    let mut visuals = Visuals::dark();

    visuals.panel_fill = BG_APP;
    visuals.window_fill = BG_PANEL;
    visuals.extreme_bg_color = BG_WELL;
    visuals.faint_bg_color = BG_PANEL_ALT;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.selection.bg_fill = PRIMARY;
    visuals.selection.stroke = Stroke::new(1.0_f32, PRIMARY_GLOW);

    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SOFT);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = BG_CARD;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_MEDIUM);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = BG_CARD_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, PRIMARY_GLOW);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    visuals.widgets.active.bg_fill = PRIMARY;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, PRIMARY_GLOW);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    ctx.set_style(style);
}

fn load_native_system_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    #[cfg(target_os = "windows")]
    let ui_candidates = [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
    ];
    #[cfg(not(target_os = "windows"))]
    let ui_candidates = [
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    ];

    for path in ui_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                "system_ui".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "system_ui".to_owned());
            break;
        }
    }

    #[cfg(target_os = "windows")]
    let mono_candidates = [
        r"C:\Windows\Fonts\cascadiamono.ttf",
        r"C:\Windows\Fonts\consola.ttf",
    ];
    #[cfg(not(target_os = "windows"))]
    let mono_candidates = [
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
    ];

    for path in mono_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                "system_mono".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .insert(0, "system_mono".to_owned());
            break;
        }
    }

    ctx.set_fonts(fonts);
}

pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER_SOFT))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
}

pub fn deck_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_DECK)
        .stroke(Stroke::new(1.0_f32, PRIMARY_GLOW))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(14))
}

pub fn well_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_WELL)
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(0x1D, 0x3A, 0x5F)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
}

pub fn parse_hex_color(hex: &str, fallback: Color32) -> Color32 {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return Color32::from_rgb(r, g, b);
        }
    }
    fallback
}

pub fn badge(ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(text)
                    .size(10.5)
                    .strong()
                    .color(fg),
            );
        });
}
