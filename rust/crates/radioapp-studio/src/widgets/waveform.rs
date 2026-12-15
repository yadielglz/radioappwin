use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use crate::theme::{ACCENT_CYAN, BORDER_MEDIUM, PRIMARY, PRIMARY_GLOW, WARNING_AMBER};

/// Interactive 200-bar broadcast waveform timeline with Intro/MixOut/End markers and click/drag scrubbing.
/// Returns `Some(seek_fraction)` in `0.0..=1.0` when the user clicks or drags on the waveform.
#[allow(clippy::too_many_arguments)]
pub fn waveform_cue_widget(
    ui: &mut Ui,
    peaks: Option<&[u8]>,
    progress_frac: f32,
    duration_secs: f64,
    intro_secs: Option<f64>,
    mix_out_secs: Option<f64>,
    end_secs: Option<f64>,
) -> Option<f32> {
    let desired = Vec2::new(ui.available_width().max(240.0), 78.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click_and_drag());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(0x07, 0x10, 0x1C));
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, BORDER_MEDIUM),
        egui::StrokeKind::Inside,
    );

    let inner = rect.shrink2(Vec2::new(6.0, 6.0));
    let mid_y = inner.center().y;
    let half_h = inner.height() * 0.46;

    // Amber AutoMix / Segue zone highlight (mix_out -> end)
    if duration_secs > 0.5 {
        if let Some(mix_s) = mix_out_secs {
            let end_s = end_secs.unwrap_or(duration_secs).min(duration_secs);
            if end_s > mix_s {
                let x0 = inner.min.x + (mix_s / duration_secs).clamp(0.0, 1.0) as f32 * inner.width();
                let x1 = inner.min.x + (end_s / duration_secs).clamp(0.0, 1.0) as f32 * inner.width();
                let zone = Rect::from_min_max(Pos2::new(x0, inner.min.y), Pos2::new(x1, inner.max.y));
                painter.rect_filled(zone, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0xF5, 0x9E, 0x0B, 34));
            }
        }
    }

    // Center baseline
    painter.line_segment(
        [Pos2::new(inner.min.x, mid_y), Pos2::new(inner.max.x, mid_y)],
        Stroke::new(1.0_f32, Color32::from_rgb(0x16, 0x26, 0x3A)),
    );

    let progress_clamped = progress_frac.clamp(0.0, 1.0);
    let playhead_x = inner.min.x + progress_clamped * inner.width();

    // Waveform bars
    if let Some(bins) = peaks.filter(|b| !b.is_empty()) {
        let count = bins.len();
        let step = inner.width() / count as f32;
        let bar_w = (step - 1.0).max(1.2);
        for (i, &val) in bins.iter().enumerate() {
            let norm = (val as f32 / 255.0).max(0.04);
            let h = norm * half_h;
            let x = inner.min.x + i as f32 * step;
            let col = if x <= playhead_x {
                PRIMARY_GLOW
            } else {
                Color32::from_rgb(0x30, 0x52, 0x76)
            };
            let bar_rect = Rect::from_min_max(
                Pos2::new(x, mid_y - h),
                Pos2::new((x + bar_w).min(inner.max.x), mid_y + h),
            );
            painter.rect_filled(bar_rect, CornerRadius::same(1), col);
        }
    } else {
        // Clean placeholder progress bar when track isn't analyzed yet
        let played = Rect::from_min_max(
            Pos2::new(inner.min.x, mid_y - 6.0),
            Pos2::new(playhead_x, mid_y + 6.0),
        );
        let remain = Rect::from_min_max(
            Pos2::new(playhead_x, mid_y - 6.0),
            Pos2::new(inner.max.x, mid_y + 6.0),
        );
        painter.rect_filled(remain, CornerRadius::same(3), Color32::from_rgb(0x16, 0x2A, 0x42));
        painter.rect_filled(played, CornerRadius::same(3), PRIMARY);
    }

    // Cue markers
    if duration_secs > 0.5 {
        if let Some(intro) = intro_secs.filter(|&s| s > 0.2) {
            let x = inner.min.x + (intro / duration_secs).clamp(0.0, 1.0) as f32 * inner.width();
            painter.line_segment(
                [Pos2::new(x, inner.min.y), Pos2::new(x, inner.max.y)],
                Stroke::new(1.5_f32, ACCENT_CYAN),
            );
        }
        if let Some(mix_s) = mix_out_secs.filter(|&s| s > 0.5) {
            let x = inner.min.x + (mix_s / duration_secs).clamp(0.0, 1.0) as f32 * inner.width();
            painter.line_segment(
                [Pos2::new(x, inner.min.y), Pos2::new(x, inner.max.y)],
                Stroke::new(1.5_f32, WARNING_AMBER),
            );
        }
    }

    // Playhead line
    painter.line_segment(
        [Pos2::new(playhead_x, rect.min.y + 2.0), Pos2::new(playhead_x, rect.max.y - 2.0)],
        Stroke::new(2.0_f32, Color32::WHITE),
    );

    if (response.clicked() || response.dragged()) && duration_secs > 0.1 {
        if let Some(pos) = response.interact_pointer_pos() {
            let frac = ((pos.x - inner.min.x) / inner.width()).clamp(0.0, 1.0);
            return Some(frac);
        }
    }

    None
}
