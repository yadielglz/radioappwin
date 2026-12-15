use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2,
    pos2, vec2,
};

use crate::theme::{BG_CARD, BG_CARD_HOVER, BORDER_MEDIUM, PRIMARY, PRIMARY_GLOW, TEXT_PRIMARY, TEXT_SECONDARY};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Play,
    Pause,
    Stop,
    Cue,
    NextMix,
    Up,
    Down,
    Close,
    Trash,
    SpeakerOn,
    SpeakerMuted,
    Mic,
    Headphones,
    Plus,
    Folder,
    Playlist,
    Bolt,
    Save,
    Refresh,
    Broadcast,
    Sliders,
    Megaphone,
    Gear,
    Download,
    Database,
    Dice,
    Check,
    Search,
    Export,
    Library,
    Calendar,
}

/// Renders a crisp DPI-independent vector icon inside `rect`.
pub fn draw_icon(painter: &Painter, rect: Rect, icon: IconKind, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    let stroke = Stroke::new((r * 0.24).clamp(1.3, 2.0), color);
    let thin = Stroke::new((r * 0.19).clamp(1.1, 1.6), color);

    match icon {
        IconKind::Play => {
            let pts = vec![
                pos2(c.x - r * 0.35, c.y - r * 0.55),
                pos2(c.x + r * 0.55, c.y),
                pos2(c.x - r * 0.35, c.y + r * 0.55),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        IconKind::Pause => {
            let w = r * 0.30;
            let h = r * 0.55;
            let gap = r * 0.16;
            painter.rect_filled(
                Rect::from_min_max(pos2(c.x - gap - w, c.y - h), pos2(c.x - gap, c.y + h)),
                CornerRadius::same(1),
                color,
            );
            painter.rect_filled(
                Rect::from_min_max(pos2(c.x + gap, c.y - h), pos2(c.x + gap + w, c.y + h)),
                CornerRadius::same(1),
                color,
            );
        }
        IconKind::Stop => {
            let s = r * 0.48;
            painter.rect_filled(
                Rect::from_center_size(c, vec2(s * 2.0, s * 2.0)),
                CornerRadius::same(2),
                color,
            );
        }
        IconKind::Cue => {
            // Vertical bar on left + left-pointing triangle
            let h = r * 0.52;
            painter.rect_filled(
                Rect::from_min_max(pos2(c.x - r * 0.55, c.y - h), pos2(c.x - r * 0.32, c.y + h)),
                CornerRadius::same(1),
                color,
            );
            let pts = vec![
                pos2(c.x + r * 0.52, c.y - h),
                pos2(c.x - r * 0.22, c.y),
                pos2(c.x + r * 0.52, c.y + h),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        IconKind::NextMix => {
            // Right-pointing triangle + vertical bar on right
            let h = r * 0.52;
            let pts = vec![
                pos2(c.x - r * 0.52, c.y - h),
                pos2(c.x + r * 0.22, c.y),
                pos2(c.x - r * 0.52, c.y + h),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
            painter.rect_filled(
                Rect::from_min_max(pos2(c.x + r * 0.32, c.y - h), pos2(c.x + r * 0.55, c.y + h)),
                CornerRadius::same(1),
                color,
            );
        }
        IconKind::Up => {
            let pts = vec![
                pos2(c.x - r * 0.48, c.y + r * 0.22),
                pos2(c.x, c.y - r * 0.30),
                pos2(c.x + r * 0.48, c.y + r * 0.22),
            ];
            painter.add(egui::Shape::line(pts, stroke));
        }
        IconKind::Down => {
            let pts = vec![
                pos2(c.x - r * 0.48, c.y - r * 0.22),
                pos2(c.x, c.y + r * 0.30),
                pos2(c.x + r * 0.48, c.y - r * 0.22),
            ];
            painter.add(egui::Shape::line(pts, stroke));
        }
        IconKind::Close => {
            let s = r * 0.42;
            painter.line_segment([pos2(c.x - s, c.y - s), pos2(c.x + s, c.y + s)], stroke);
            painter.line_segment([pos2(c.x + s, c.y - s), pos2(c.x - s, c.y + s)], stroke);
        }
        IconKind::Trash => {
            // Lid
            painter.line_segment(
                [pos2(c.x - r * 0.55, c.y - r * 0.35), pos2(c.x + r * 0.55, c.y - r * 0.35)],
                thin,
            );
            painter.line_segment(
                [pos2(c.x - r * 0.20, c.y - r * 0.55), pos2(c.x + r * 0.20, c.y - r * 0.55)],
                thin,
            );
            // Body
            painter.rect_stroke(
                Rect::from_min_max(
                    pos2(c.x - r * 0.40, c.y - r * 0.35),
                    pos2(c.x + r * 0.40, c.y + r * 0.55),
                ),
                CornerRadius::same(1),
                thin,
                egui::StrokeKind::Inside,
            );
            painter.line_segment(
                [pos2(c.x - r * 0.14, c.y - r * 0.12), pos2(c.x - r * 0.14, c.y + r * 0.35)],
                thin,
            );
            painter.line_segment(
                [pos2(c.x + r * 0.14, c.y - r * 0.12), pos2(c.x + r * 0.14, c.y + r * 0.35)],
                thin,
            );
        }
        IconKind::SpeakerOn | IconKind::SpeakerMuted => {
            // Speaker cone
            let pts = vec![
                pos2(c.x - r * 0.62, c.y - r * 0.24),
                pos2(c.x - r * 0.25, c.y - r * 0.24),
                pos2(c.x + r * 0.12, c.y - r * 0.56),
                pos2(c.x + r * 0.12, c.y + r * 0.56),
                pos2(c.x - r * 0.25, c.y + r * 0.24),
                pos2(c.x - r * 0.62, c.y + r * 0.24),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
            if icon == IconKind::SpeakerOn {
                // Sound wave arcs
                draw_arc(painter, pos2(c.x + r * 0.14, c.y), r * 0.32, -0.75, 0.75, thin);
                draw_arc(painter, pos2(c.x + r * 0.14, c.y), r * 0.58, -0.82, 0.82, thin);
            } else {
                // Red/white X next to cone
                let xc = c.x + r * 0.46;
                let s = r * 0.26;
                painter.line_segment([pos2(xc - s, c.y - s), pos2(xc + s, c.y + s)], stroke);
                painter.line_segment([pos2(xc + s, c.y - s), pos2(xc - s, c.y + s)], stroke);
            }
        }
        IconKind::Mic => {
            // Capsule
            painter.rect_filled(
                Rect::from_center_size(pos2(c.x, c.y - r * 0.22), vec2(r * 0.44, r * 0.72)),
                CornerRadius::same(4),
                color,
            );
            // U-cradle
            draw_arc(
                painter,
                pos2(c.x, c.y - r * 0.05),
                r * 0.42,
                0.15,
                std::f32::consts::PI - 0.15,
                thin,
            );
            // Stem + base
            painter.line_segment([pos2(c.x, c.y + r * 0.36), pos2(c.x, c.y + r * 0.62)], thin);
            painter.line_segment(
                [pos2(c.x - r * 0.34, c.y + r * 0.62), pos2(c.x + r * 0.34, c.y + r * 0.62)],
                thin,
            );
        }
        IconKind::Headphones => {
            draw_arc(
                painter,
                pos2(c.x, c.y + r * 0.05),
                r * 0.54,
                std::f32::consts::PI,
                std::f32::consts::TAU,
                stroke,
            );
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(c.x - r * 0.65, c.y),
                    pos2(c.x - r * 0.34, c.y + r * 0.52),
                ),
                CornerRadius::same(2),
                color,
            );
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(c.x + r * 0.34, c.y),
                    pos2(c.x + r * 0.65, c.y + r * 0.52),
                ),
                CornerRadius::same(2),
                color,
            );
        }
        IconKind::Plus => {
            let s = r * 0.48;
            painter.line_segment([pos2(c.x - s, c.y), pos2(c.x + s, c.y)], stroke);
            painter.line_segment([pos2(c.x, c.y - s), pos2(c.x, c.y + s)], stroke);
        }
        IconKind::Folder => {
            painter.rect_stroke(
                Rect::from_min_max(
                    pos2(c.x - r * 0.62, c.y - r * 0.28),
                    pos2(c.x + r * 0.62, c.y + r * 0.52),
                ),
                CornerRadius::same(2),
                thin,
                egui::StrokeKind::Inside,
            );
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(c.x - r * 0.62, c.y - r * 0.50),
                    pos2(c.x - r * 0.06, c.y - r * 0.24),
                ),
                CornerRadius::same(1),
                color,
            );
        }
        IconKind::Playlist => {
            for dy in [-0.36_f32, 0.0, 0.36] {
                painter.line_segment(
                    [pos2(c.x - r * 0.55, c.y + r * dy), pos2(c.x + r * 0.55, c.y + r * dy)],
                    thin,
                );
            }
        }
        IconKind::Bolt => {
            let pts = vec![
                pos2(c.x + r * 0.12, c.y - r * 0.64),
                pos2(c.x - r * 0.40, c.y + r * 0.04),
                pos2(c.x + r * 0.02, c.y + r * 0.04),
                pos2(c.x - r * 0.14, c.y + r * 0.64),
                pos2(c.x + r * 0.42, c.y - r * 0.06),
                pos2(c.x, c.y - r * 0.06),
            ];
            painter.add(egui::Shape::line(pts, stroke));
        }
        IconKind::Save => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(r * 1.15, r * 1.15)),
                CornerRadius::same(2),
                thin,
                egui::StrokeKind::Inside,
            );
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(c.x - r * 0.30, c.y - r * 0.55),
                    pos2(c.x + r * 0.24, c.y - r * 0.12),
                ),
                CornerRadius::same(1),
                color,
            );
            painter.rect_stroke(
                Rect::from_min_max(
                    pos2(c.x - r * 0.32, c.y + r * 0.08),
                    pos2(c.x + r * 0.32, c.y + r * 0.54),
                ),
                CornerRadius::same(1),
                thin,
                egui::StrokeKind::Inside,
            );
        }
        IconKind::Refresh => {
            draw_arc(painter, c, r * 0.50, 0.4, std::f32::consts::TAU - 0.55, stroke);
            let tip = pos2(c.x + r * 0.46, c.y - r * 0.18);
            painter.line_segment([tip, pos2(tip.x - r * 0.28, tip.y - r * 0.12)], thin);
            painter.line_segment([tip, pos2(tip.x + r * 0.04, tip.y - r * 0.32)], thin);
        }
        IconKind::Broadcast => {
            painter.circle_filled(c, r * 0.18, color);
            draw_arc(painter, c, r * 0.42, -0.75, 0.75, thin);
            draw_arc(painter, c, r * 0.42, std::f32::consts::PI - 0.75, std::f32::consts::PI + 0.75, thin);
            draw_arc(painter, c, r * 0.68, -0.85, 0.85, thin);
            draw_arc(painter, c, r * 0.68, std::f32::consts::PI - 0.85, std::f32::consts::PI + 0.85, thin);
        }
        IconKind::Sliders => {
            for (dy, knob_x) in [(-0.38_f32, -0.18_f32), (0.0, 0.24), (0.38, -0.05)] {
                let y = c.y + r * dy;
                painter.line_segment([pos2(c.x - r * 0.58, y), pos2(c.x + r * 0.58, y)], thin);
                painter.circle_filled(pos2(c.x + r * knob_x, y), r * 0.16, color);
            }
        }
        IconKind::Megaphone => {
            let pts = vec![
                pos2(c.x - r * 0.55, c.y - r * 0.18),
                pos2(c.x + r * 0.48, c.y - r * 0.52),
                pos2(c.x + r * 0.48, c.y + r * 0.36),
                pos2(c.x - r * 0.55, c.y + r * 0.16),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
            painter.line_segment(
                [pos2(c.x - r * 0.32, c.y + r * 0.16), pos2(c.x - r * 0.18, c.y + r * 0.56)],
                stroke,
            );
        }
        IconKind::Gear => {
            painter.circle_stroke(c, r * 0.34, stroke);
            for i in 0..6 {
                let ang = (i as f32) * std::f32::consts::TAU / 6.0;
                let p1 = pos2(c.x + ang.cos() * r * 0.42, c.y + ang.sin() * r * 0.42);
                let p2 = pos2(c.x + ang.cos() * r * 0.66, c.y + ang.sin() * r * 0.66);
                painter.line_segment([p1, p2], stroke);
            }
        }
        IconKind::Download => {
            painter.line_segment([pos2(c.x, c.y - r * 0.55), pos2(c.x, c.y + r * 0.25)], stroke);
            let arrow = vec![
                pos2(c.x - r * 0.34, c.y - r * 0.04),
                pos2(c.x, c.y + r * 0.32),
                pos2(c.x + r * 0.34, c.y - r * 0.04),
            ];
            painter.add(egui::Shape::line(arrow, stroke));
            painter.line_segment(
                [pos2(c.x - r * 0.52, c.y + r * 0.54), pos2(c.x + r * 0.52, c.y + r * 0.54)],
                stroke,
            );
        }
        IconKind::Database => {
            let rx = r * 0.52;
            painter.rect_stroke(
                Rect::from_min_max(pos2(c.x - rx, c.y - r * 0.48), pos2(c.x + rx, c.y + r * 0.48)),
                CornerRadius::same(3),
                thin,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([pos2(c.x - rx, c.y - r * 0.14), pos2(c.x + rx, c.y - r * 0.14)], thin);
            painter.line_segment([pos2(c.x - rx, c.y + r * 0.18), pos2(c.x + rx, c.y + r * 0.18)], thin);
        }
        IconKind::Dice => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(r * 1.12, r * 1.12)),
                CornerRadius::same(2),
                thin,
                egui::StrokeKind::Inside,
            );
            for (dx, dy) in [(-0.24_f32, -0.24_f32), (0.0, 0.0), (0.24, 0.24)] {
                painter.circle_filled(pos2(c.x + r * dx, c.y + r * dy), r * 0.11, color);
            }
        }
        IconKind::Check => {
            let pts = vec![
                pos2(c.x - r * 0.50, c.y + r * 0.04),
                pos2(c.x - r * 0.14, c.y + r * 0.40),
                pos2(c.x + r * 0.52, c.y - r * 0.36),
            ];
            painter.add(egui::Shape::line(pts, stroke));
        }
        IconKind::Search => {
            let oc = pos2(c.x - r * 0.14, c.y - r * 0.14);
            painter.circle_stroke(oc, r * 0.38, stroke);
            painter.line_segment(
                [pos2(oc.x + r * 0.26, oc.y + r * 0.26), pos2(c.x + r * 0.56, c.y + r * 0.56)],
                stroke,
            );
        }
        IconKind::Export => {
            painter.rect_stroke(
                Rect::from_min_max(
                    pos2(c.x - r * 0.55, c.y - r * 0.10),
                    pos2(c.x + r * 0.55, c.y + r * 0.55),
                ),
                CornerRadius::same(2),
                thin,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([pos2(c.x, c.y + r * 0.22), pos2(c.x, c.y - r * 0.54)], stroke);
            let arrow = vec![
                pos2(c.x - r * 0.30, c.y - r * 0.24),
                pos2(c.x, c.y - r * 0.56),
                pos2(c.x + r * 0.30, c.y - r * 0.24),
            ];
            painter.add(egui::Shape::line(arrow, stroke));
        }
        IconKind::Library => {
            for dx in [-0.36_f32, 0.0, 0.36] {
                painter.rect_filled(
                    Rect::from_center_size(pos2(c.x + r * dx, c.y), vec2(r * 0.22, r * 1.05)),
                    CornerRadius::same(1),
                    color,
                );
            }
        }
        IconKind::Calendar => {
            painter.rect_stroke(
                Rect::from_min_max(
                    pos2(c.x - r * 0.56, c.y - r * 0.42),
                    pos2(c.x + r * 0.56, c.y + r * 0.54),
                ),
                CornerRadius::same(2),
                thin,
                egui::StrokeKind::Inside,
            );
            painter.line_segment(
                [pos2(c.x - r * 0.56, c.y - r * 0.14), pos2(c.x + r * 0.56, c.y - r * 0.14)],
                thin,
            );
            painter.line_segment(
                [pos2(c.x - r * 0.26, c.y - r * 0.60), pos2(c.x - r * 0.26, c.y - r * 0.32)],
                thin,
            );
            painter.line_segment(
                [pos2(c.x + r * 0.26, c.y - r * 0.60), pos2(c.x + r * 0.26, c.y - r * 0.32)],
                thin,
            );
        }
    }
}

fn draw_arc(painter: &Painter, center: Pos2, radius: f32, start_rad: f32, end_rad: f32, stroke: Stroke) {
    let steps = 10usize;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = start_rad + (end_rad - start_rad) * t;
        pts.push(pos2(center.x + a.cos() * radius, center.y + a.sin() * radius));
    }
    painter.add(egui::Shape::line(pts, stroke));
}

/// Compact square/pill vector icon button (ideal for queue rows & table actions).
pub fn icon_button(
    ui: &mut Ui,
    icon: IconKind,
    size: Vec2,
    tooltip: &str,
    fill: Color32,
    hover_fill: Color32,
    icon_color: Color32,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if resp.is_pointer_button_down_on() {
            PRIMARY
        } else if resp.hovered() {
            hover_fill
        } else {
            fill
        };
        let border = if resp.hovered() {
            PRIMARY_GLOW
        } else {
            BORDER_MEDIUM
        };
        let fg = if resp.hovered() {
            Color32::WHITE
        } else {
            icon_color
        };
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(5),
            bg,
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        );
        let icon_rect = rect.shrink2(vec2(5.0, 4.0));
        draw_icon(p, icon_rect, icon, fg);
    }
    resp.on_hover_text(tooltip)
}

/// Vector icon + crisp label studio button.
pub fn icon_text_button(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    fill: Color32,
    stroke_col: Color32,
    text_color: Color32,
    icon_color: Color32,
) -> Response {
    let font = FontId::proportional(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, text_color);
    let icon_sz = 13.0_f32;
    let pad_x = 10.0_f32;
    let gap = 6.0_f32;
    let w = pad_x * 2.0 + icon_sz + gap + galley.size().x;
    let h = (galley.size().y + 10.0).max(26.0);

    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if resp.is_pointer_button_down_on() {
            PRIMARY
        } else if resp.hovered() {
            if fill == BG_CARD {
                BG_CARD_HOVER
            } else {
                fill.gamma_multiply(1.15)
            }
        } else {
            fill
        };
        let border = if resp.hovered() {
            PRIMARY_GLOW
        } else {
            stroke_col
        };
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(6),
            bg,
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        );
        let icon_rect = Rect::from_center_size(
            pos2(rect.left() + pad_x + icon_sz * 0.5, rect.center().y),
            vec2(icon_sz, icon_sz),
        );
        draw_icon(p, icon_rect, icon, if resp.hovered() { Color32::WHITE } else { icon_color });
        p.galley(
            pos2(
                rect.left() + pad_x + icon_sz + gap,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            text_color,
        );
    }
    resp
}

/// Full-width sidebar navigation button with crisp vector icon.
pub fn icon_nav_button(ui: &mut Ui, icon: IconKind, label: &str, selected: bool) -> Response {
    let w = ui.available_width();
    let h = 30.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if selected {
            PRIMARY
        } else if resp.hovered() {
            BG_CARD_HOVER
        } else {
            Color32::TRANSPARENT
        };
        let border = if selected {
            PRIMARY_GLOW
        } else if resp.hovered() {
            BORDER_MEDIUM
        } else {
            Color32::TRANSPARENT
        };
        let fg = if selected || resp.hovered() {
            Color32::WHITE
        } else {
            TEXT_SECONDARY
        };
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(6),
            bg,
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        );
        let icon_rect = Rect::from_center_size(
            pos2(rect.left() + 16.0, rect.center().y),
            vec2(13.0, 13.0),
        );
        draw_icon(p, icon_rect, icon, if selected { Color32::WHITE } else { PRIMARY_GLOW });
        p.text(
            pos2(rect.left() + 30.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.5),
            if selected { TEXT_PRIMARY } else { fg },
        );
    }
    resp
}
