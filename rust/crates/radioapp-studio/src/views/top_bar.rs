use chrono::Local;
use egui::{Color32, CornerRadius, Margin, RichText, Stroke, Ui};
use radioapp_core::models::AppVersionInfo;
use radioapp_core::services::RotationService;

use crate::state::{SettingsSubTab, StudioState, WorkspaceTab};
use crate::theme::*;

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

                // Center Workspace Navigation Tabs
                for (tab, label) in [
                    (WorkspaceTab::Console, "1. Console"),
                    (WorkspaceTab::Library, "2. Library & Playsets"),
                    (WorkspaceTab::Schedule, "3. Rotation & Schedule"),
                    (WorkspaceTab::Settings, "4. Settings"),
                ] {
                    let selected = state.active_tab == tab;
                    let btn = egui::Button::new(
                        RichText::new(label)
                            .size(12.5)
                            .strong()
                            .color(if selected { Color32::WHITE } else { TEXT_SECONDARY }),
                    )
                    .fill(if selected { PRIMARY } else { BG_CARD })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if selected { PRIMARY_GLOW } else { BORDER_MEDIUM },
                    ))
                    .corner_radius(CornerRadius::same(6));
                    if ui.add(btn).clicked() {
                        state.active_tab = tab;
                    }
                }

                // Right Controls: Update pill, Auto-DJ, AutoMix, ON AIR Stream button
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let is_live = state.engine.streaming.is_connected();
                    let stream_btn = egui::Button::new(
                        RichText::new(format!(
                            "{}  {}",
                            if is_live { "●" } else { "○" },
                            state.stream_status_text
                        ))
                        .size(12.0)
                        .strong()
                        .color(Color32::WHITE),
                    )
                    .fill(if is_live { LIVE_GREEN_SOFT } else { BG_CARD })
                    .stroke(Stroke::new(
                        1.2_f32,
                        if is_live { LIVE_GREEN } else { BORDER_MEDIUM },
                    ))
                    .corner_radius(CornerRadius::same(6));
                    if ui
                        .add(stream_btn)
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
                        let upd_btn = egui::Button::new(
                            RichText::new("Update Ready").size(11.5).strong().color(Color32::WHITE),
                        )
                        .fill(PRIMARY)
                        .stroke(Stroke::new(1.0_f32, PRIMARY_GLOW));
                        if ui.add(upd_btn).clicked() {
                            state.active_tab = WorkspaceTab::Settings;
                            state.settings_sub_tab = SettingsSubTab::Updates;
                        }
                    }
                });
            });
        });
}
