use chrono::Local;
use egui::{Color32, Margin, RichText, Stroke, Ui, vec2};
use radioapp_core::models::AppVersionInfo;
use radioapp_core::services::RotationService;

use crate::state::{SettingsSubTab, StudioState, WorkspaceTab};
use crate::theme::*;
use crate::widgets::{draw_icon, icon_text_button, IconKind};

pub fn render_top_bar(ui: &mut Ui, state: &mut StudioState) {
    egui::Frame::new()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER_SOFT))
        .inner_margin(Margin::symmetric(14, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                // Left Brand + Version + Cloud Clock badge + Live Wall Clock & TOH Countdown
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        let (logo_rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
                        draw_icon(ui.painter(), logo_rect, IconKind::Broadcast, PRIMARY_GLOW);
                        ui.label(
                            RichText::new("RADIOAPP STUDIO")
                                .size(15.5)
                                .strong()
                                .color(PRIMARY_GLOW),
                        );
                        badge(
                            ui,
                            &format!("v{}", AppVersionInfo::VERSION),
                            Color32::from_rgb(0x1E, 0x29, 0x3B),
                            TEXT_MUTED,
                        );
                        badge(ui, "RUST", Color32::from_rgb(0x3B, 0x1D, 0x12), WARNING_AMBER);
                        if state.engine.is_headless() {
                            badge(
                                ui,
                                "CLOUD CLOCK",
                                PURPLE_SOFT,
                                Color32::from_rgb(0xE9, 0xD5, 0xFF),
                            );
                        }
                    });

                    let now = Local::now().naive_local();
                    let next_toh = RotationService::get_next_top_of_hour_target(
                        now,
                        state.settings.top_of_hour_target_minute,
                    );
                    let secs_left = (next_toh - now).num_seconds().max(0);
                    let m = secs_left / 60;
                    let s = secs_left % 60;

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(now.format("%H:%M:%S").to_string())
                                .monospace()
                                .size(11.5)
                                .strong()
                                .color(TEXT_SECONDARY),
                        );
                        ui.label(RichText::new(" • TOH ").size(11.0).color(TEXT_MUTED));
                        ui.label(
                            RichText::new(format!("-{m:02}:{s:02}"))
                                .monospace()
                                .size(11.5)
                                .strong()
                                .color(WARNING_AMBER),
                        );
                    });
                });

                ui.add_space(16.0);

                // Center Workspace Navigation Tabs with crisp vector icons
                for (tab, icon, label) in [
                    (WorkspaceTab::Console, IconKind::Broadcast, "Console"),
                    (WorkspaceTab::Library, IconKind::Library, "Library & Playsets"),
                    (WorkspaceTab::Schedule, IconKind::Calendar, "Rotation & Schedule"),
                    (WorkspaceTab::Settings, IconKind::Gear, "Settings"),
                ] {
                    let selected = state.active_tab == tab;
                    if icon_text_button(
                        ui,
                        icon,
                        label,
                        if selected { PRIMARY } else { BG_CARD },
                        if selected { PRIMARY_GLOW } else { BORDER_MEDIUM },
                        if selected { Color32::WHITE } else { TEXT_SECONDARY },
                        if selected { Color32::WHITE } else { PRIMARY_GLOW },
                    )
                    .clicked()
                    {
                        state.active_tab = tab;
                    }
                }

                // Right Controls: Update pill, Auto-DJ, Gapless, ON AIR Stream button
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let is_live = state.engine.streaming.is_connected();
                    if icon_text_button(
                        ui,
                        IconKind::Broadcast,
                        &state.stream_status_text,
                        if is_live { LIVE_GREEN_SOFT } else { BG_CARD },
                        if is_live { LIVE_GREEN } else { BORDER_MEDIUM },
                        Color32::WHITE,
                        if is_live { LIVE_GREEN_GLOW } else { DANGER_RED },
                    )
                    .on_hover_text("Click to Connect or Disconnect Live Broadcast Stream")
                    .clicked()
                    {
                        state.toggle_stream();
                    }

                    ui.add_space(6.0);

                    let mut gapless = state.settings.gapless_playback_enabled;
                    if ui.checkbox(&mut gapless, "Gapless").changed() {
                        state.settings.gapless_playback_enabled = gapless;
                        state.save_settings();
                    }

                    let mut auto_dj = state.settings.auto_dj_enabled;
                    if ui.checkbox(&mut auto_dj, "Auto-DJ").changed() {
                        state.settings.auto_dj_enabled = auto_dj;
                        state.save_settings();
                    }

                    if state
                        .update_result
                        .as_ref()
                        .map(|u| u.update_available)
                        .unwrap_or(false)
                    {
                        if icon_text_button(
                            ui,
                            IconKind::Download,
                            "Update Ready",
                            PRIMARY,
                            PRIMARY_GLOW,
                            Color32::WHITE,
                            Color32::WHITE,
                        )
                        .clicked()
                        {
                            state.active_tab = WorkspaceTab::Settings;
                            state.settings_sub_tab = SettingsSubTab::Updates;
                        }
                    }
                });
            });
        });
}

