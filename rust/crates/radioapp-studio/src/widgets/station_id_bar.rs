use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use crate::theme::{BORDER_MEDIUM, LIVE_GREEN, PRIMARY_GLOW, TEXT_MUTED, WARNING_AMBER};

/// Visual 60-minute clock bar showing the exact Station ID target minute and before/after tolerance window.
pub fn station_id_window_bar(
    ui: &mut Ui,
    target_minute: i32,
    before_minutes: i32,
    after_minutes: i32,
) {
    let desired = Vec2::new(ui.available_width().max(260.0), 46.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(0x0A, 0x12, 0x20));
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, BORDER_MEDIUM),
        egui::StrokeKind::Inside,
    );

    let left = rect.min.x + 8.0;
    let right = rect.max.x - 8.0;
    let w = (right - left).max(40.0);
    let bar_y0 = rect.min.y + 20.0;
    let bar_y1 = rect.max.y - 7.0;

    for m in (0..=60).step_by(10) {
        let x = left + (m as f32 / 60.0) * w;
        let align = if m == 0 {
            egui::Align2::LEFT_TOP
        } else if m == 60 {
            egui::Align2::RIGHT_TOP
        } else {
            egui::Align2::CENTER_TOP
        };
        painter.text(
            Pos2::new(x, rect.min.y + 4.0),
            align,
            format!(":{:02}", m % 60),
            egui::FontId::monospace(9.5),
            TEXT_MUTED,
        );
    }

    painter.rect_filled(
        Rect::from_min_max(Pos2::new(left, bar_y0), Pos2::new(right, bar_y1)),
        CornerRadius::same(4),
        Color32::from_rgb(0x16, 0x20, 0x33),
    );

    let target = target_minute.clamp(0, 59);
    let start = target - before_minutes.clamp(0, 30);
    let end = target + after_minutes.clamp(0, 30);

    let draw_span = |a: i32, b: i32| {
        let x0 = left + (a.clamp(0, 60) as f32 / 60.0) * w;
        let x1 = left + (b.clamp(0, 60) as f32 / 60.0) * w;
        if x1 > x0 {
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x0, bar_y0 + 1.0), Pos2::new(x1, bar_y1 - 1.0)),
                CornerRadius::same(3),
                LIVE_GREEN.gamma_multiply(0.75),
            );
        }
    };

    if start < 0 {
        draw_span(60 + start, 60);
        draw_span(0, end.min(60));
    } else if end > 60 {
        draw_span(start, 60);
        draw_span(0, end - 60);
    } else {
        draw_span(start, end);
    }

    let tx = left + (target as f32 / 60.0) * w;
    painter.line_segment(
        [Pos2::new(tx, bar_y0 - 2.0), Pos2::new(tx, bar_y1 + 2.0)],
        Stroke::new(2.5_f32, WARNING_AMBER),
    );
    painter.circle_filled(Pos2::new(tx, (bar_y0 + bar_y1) * 0.5), 3.5, PRIMARY_GLOW);
}
