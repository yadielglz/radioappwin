use chrono::{Local, Timelike, Weekday};
use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use radioapp_core::models::{RotationBlock, RotationDayMask};
use radioapp_core::services::RotationService;

use crate::theme::{parse_hex_color, BORDER_MEDIUM, DANGER_RED, PRIMARY, TEXT_MUTED};

/// Interactive 24-Hour Visual Rotation Timeline.
/// Displays color-coded RotationBlocks for `selected_day`, highlights gaps, draws the live clock needle,
/// and returns `Some(block_id)` when a block is clicked.
pub fn rotation_timeline_widget(
    ui: &mut Ui,
    blocks: &[RotationBlock],
    selected_day: Weekday,
    selected_block_id: Option<&str>,
) -> Option<String> {
    let desired = Vec2::new(ui.available_width().max(320.0), 86.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(0x0A, 0x12, 0x20));
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, BORDER_MEDIUM),
        egui::StrokeKind::Inside,
    );

    let bar_top = rect.min.y + 24.0;
    let bar_bottom = rect.max.y - 10.0;
    let bar_left = rect.min.x + 8.0;
    let bar_right = rect.max.x - 8.0;
    let bar_w = (bar_right - bar_left).max(40.0);

    // Hour grid ticks (00, 03, 06, 09, 12, 15, 18, 21, 24)
    for h in (0..=24).step_by(3) {
        let frac = h as f32 / 24.0;
        let x = bar_left + frac * bar_w;
        painter.line_segment(
            [Pos2::new(x, bar_top - 4.0), Pos2::new(x, bar_bottom)],
            Stroke::new(1.0_f32, Color32::from_rgb(0x1E, 0x2D, 0x42)),
        );
        let align = if h == 0 {
            egui::Align2::LEFT_TOP
        } else if h == 24 {
            egui::Align2::RIGHT_TOP
        } else {
            egui::Align2::CENTER_TOP
        };
        painter.text(
            Pos2::new(x, rect.min.y + 5.0),
            align,
            format!("{h:02}:00"),
            egui::FontId::monospace(10.0),
            TEXT_MUTED,
        );
    }

    // Background gap track
    let track_rect = Rect::from_min_max(Pos2::new(bar_left, bar_top), Pos2::new(bar_right, bar_bottom));
    painter.rect_filled(track_rect, CornerRadius::same(5), Color32::from_rgb(0x14, 0x1D, 0x2C));

    let prev_day = selected_day.pred();
    let mut hit_rects: Vec<(Rect, String)> = Vec::new();

    // Sort ascending by priority so higher-priority blocks draw on top
    let mut sorted: Vec<&RotationBlock> = blocks.iter().filter(|b| b.enabled).collect();
    sorted.sort_by_key(|b| b.priority);

    for block in sorted {
        let (Some(start_s), Some(end_s)) = (
            RotationService::try_parse_rule_time_secs(&block.start_time),
            RotationService::try_parse_rule_time_secs(&block.end_time),
        ) else {
            continue;
        };

        let mut spans: Vec<(f32, f32)> = Vec::new();
        let has_today = block.days_mask.contains(RotationDayMask::from_weekday(selected_day));
        let has_prev = block.days_mask.contains(RotationDayMask::from_weekday(prev_day));

        if end_s > start_s {
            if has_today {
                spans.push((start_s as f32 / 86400.0, end_s as f32 / 86400.0));
            }
        } else if end_s == start_s {
            if has_today {
                spans.push((0.0, 1.0));
            }
        } else {
            if has_today {
                spans.push((start_s as f32 / 86400.0, 1.0));
            }
            if has_prev {
                spans.push((0.0, end_s as f32 / 86400.0));
            }
        }

        let col = parse_hex_color(&block.color_hex, PRIMARY);
        let is_selected = selected_block_id == Some(block.id.as_str());

        for (f0, f1) in spans {
            let x0 = bar_left + f0 * bar_w;
            let x1 = bar_left + f1 * bar_w;
            if x1 - x0 < 2.0 {
                continue;
            }
            let r = Rect::from_min_max(Pos2::new(x0, bar_top + 2.0), Pos2::new(x1, bar_bottom - 2.0));
            painter.rect_filled(r, CornerRadius::same(4), col.gamma_multiply(0.82));
            let stroke = if is_selected {
                Stroke::new(2.0_f32, Color32::WHITE)
            } else {
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 70))
            };
            painter.rect_stroke(r, CornerRadius::same(4), stroke, egui::StrokeKind::Inside);

            if r.width() > 42.0 {
                painter.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    &block.name,
                    egui::FontId::proportional(11.0),
                    Color32::WHITE,
                );
            }
            hit_rects.push((r, block.id.clone()));
        }
    }

    // Live wall-clock needle
    let now = Local::now();
    let now_frac = (now.hour() * 3600 + now.minute() * 60 + now.second()) as f32 / 86400.0;
    let nx = bar_left + now_frac * bar_w;
    painter.line_segment(
        [Pos2::new(nx, bar_top - 4.0), Pos2::new(nx, bar_bottom + 4.0)],
        Stroke::new(2.0_f32, DANGER_RED),
    );

    if response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            for (r, id) in hit_rects.into_iter().rev() {
                if r.contains(pos) {
                    return Some(id);
                }
            }
        }
    }

    None
}
