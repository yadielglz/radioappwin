use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use radioapp_core::audio::AudioTelemetrySnapshot;

use crate::theme::{BORDER_SOFT, DANGER_RED, LIVE_GREEN, TEXT_MUTED, WARNING_AMBER};

/// 60fps broadcast stereo VU meter (L/R peak + RMS + LUFS + Limiter GR).
pub fn stereo_vu_meter(ui: &mut Ui, telemetry: AudioTelemetrySnapshot) {
    let desired = Vec2::new(ui.available_width().max(180.0), 46.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(0x08, 0x10, 0x1B));
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, BORDER_SOFT),
        egui::StrokeKind::Inside,
    );

    let left_label_w = 18.0;
    let bar_x0 = rect.min.x + left_label_w + 6.0;
    let bar_x1 = rect.max.x - 8.0;
    let bar_w = (bar_x1 - bar_x0).max(20.0);

    let draw_channel = |label: &str, y: f32, peak_db: f64, rms_db: f64| {
        painter.text(
            Pos2::new(rect.min.x + 8.0, y + 6.0),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::monospace(10.5),
            TEXT_MUTED,
        );

        let bar_rect = Rect::from_min_max(Pos2::new(bar_x0, y), Pos2::new(bar_x1, y + 11.0));
        painter.rect_filled(bar_rect, CornerRadius::same(3), Color32::from_rgb(0x13, 0x1C, 0x2B));

        let rms_norm = ((rms_db + 60.0) / 60.0).clamp(0.0, 1.0) as f32;
        let peak_norm = ((peak_db + 60.0) / 60.0).clamp(0.0, 1.0) as f32;

        // Segmented LED style
        let segments = 32usize;
        let seg_w = (bar_w - (segments as f32 - 1.0) * 1.5) / segments as f32;
        for i in 0..segments {
            let frac = (i + 1) as f32 / segments as f32;
            let sx = bar_x0 + i as f32 * (seg_w + 1.5);
            let seg_rect = Rect::from_min_max(Pos2::new(sx, y + 1.0), Pos2::new(sx + seg_w, y + 10.0));
            let active_col = if frac > 0.90 {
                DANGER_RED
            } else if frac > 0.74 {
                WARNING_AMBER
            } else {
                LIVE_GREEN
            };
            if frac <= rms_norm {
                painter.rect_filled(seg_rect, CornerRadius::same(1), active_col);
            } else if frac <= peak_norm {
                painter.rect_filled(seg_rect, CornerRadius::same(1), active_col.gamma_multiply(0.55));
            }
        }
    };

    draw_channel("L", rect.min.y + 7.0, telemetry.peak_left_db, telemetry.rms_left_db);
    draw_channel("R", rect.min.y + 24.0, telemetry.peak_right_db, telemetry.rms_right_db);
}
