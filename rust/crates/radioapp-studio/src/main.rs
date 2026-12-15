#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod state;
mod theme;
mod views;
mod widgets;

use egui::{Key, Modifiers, RichText, ViewportCommand};
use radioapp_core::models::AppVersionInfo;
use std::time::Duration;

use crate::state::{StudioState, WorkspaceTab};
use crate::theme::{apply_studio_theme, BG_PANEL, TEXT_MUTED};
use crate::views::{
    render_console_view, render_library_view, render_schedule_view, render_settings_view,
    render_top_bar,
};

struct RadioAppStudio {
    state: StudioState,
    theme_applied: bool,
}

impl RadioAppStudio {
    fn new() -> Self {
        Self {
            state: StudioState::initialize(),
            theme_applied: false,
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        ctx.input(|i| {
            if i.key_pressed(Key::Space) {
                self.state.toggle_play_pause();
            }
            if i.modifiers.ctrl && i.key_pressed(Key::ArrowRight) {
                self.state.smooth_mix_next();
            }
            if i.modifiers.ctrl && i.key_pressed(Key::M) {
                self.state.settings.local_monitor_muted = !self.state.settings.local_monitor_muted;
                self.state.engine.set_monitor_state(
                    self.state.settings.local_monitor_volume,
                    self.state.settings.local_monitor_muted,
                );
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Num1) {
                self.state.active_tab = WorkspaceTab::Console;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Num2) {
                self.state.active_tab = WorkspaceTab::Library;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Num3) {
                self.state.active_tab = WorkspaceTab::Schedule;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Num4) {
                self.state.active_tab = WorkspaceTab::Settings;
            }
            if i.modifiers == Modifiers::NONE {
                let f_keys = [
                    Key::F1,
                    Key::F2,
                    Key::F3,
                    Key::F4,
                    Key::F5,
                    Key::F6,
                    Key::F7,
                    Key::F8,
                ];
                for (slot, key) in f_keys.iter().enumerate() {
                    if i.key_pressed(*key) {
                        self.state.trigger_cart_pad(slot);
                    }
                }
            }
        });
    }
}

impl eframe::App for RadioAppStudio {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.theme_applied {
            apply_studio_theme(ctx);
            self.theme_applied = true;
        }

        self.state.update_per_frame();
        self.handle_shortcuts(ctx);

        if self.state.request_exit_for_update {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        // Smooth 30fps+ studio metering & timecode refresh
        ctx.request_repaint_after(Duration::from_millis(33));

        egui::TopBottomPanel::top("studio_top_bar")
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                render_top_bar(ui, &mut self.state);
            });

        egui::TopBottomPanel::bottom("studio_status_bar")
            .frame(
                egui::Frame::new()
                    .fill(BG_PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 4)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&self.state.status_banner).size(11.0).color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}  •  {}",
                                self.state.engine.clock_status_text(),
                                AppVersionInfo::MANUFACTURER
                            ))
                            .size(10.5)
                            .color(TEXT_MUTED),
                        );
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| match self.state.active_tab {
                WorkspaceTab::Console => render_console_view(ui, &mut self.state),
                WorkspaceTab::Library => render_library_view(ui, &mut self.state),
                WorkspaceTab::Schedule => render_schedule_view(ui, &mut self.state),
                WorkspaceTab::Settings => render_settings_view(ui, &mut self.state),
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.state.persist_queue_now();
        self.state.engine.streaming.disconnect();
        self.state.engine.stop();
    }
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("RadioApp Studio encountered an unexpected error:\n{info}");
        radioapp_core::services::log::log_error("CRASH", &msg);
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("RadioApp Studio — Startup / Runtime Error")
            .set_description(&format!(
                "{msg}\n\nLog folder: {}",
                radioapp_core::services::log::logs_folder().display()
            ))
            .show();
    }));

    radioapp_core::services::log::log_info(
        "STARTUP",
        &format!("Launching {}", AppVersionInfo::DISPLAY_TITLE),
    );

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(AppVersionInfo::DISPLAY_TITLE)
            .with_inner_size([1420.0, 860.0])
            .with_min_inner_size([1060.0, 700.0]),
        ..Default::default()
    };

    if let Err(err) = eframe::run_native(
        AppVersionInfo::PRODUCT_NAME,
        options,
        Box::new(|_cc| Ok(Box::new(RadioAppStudio::new()))),
    ) {
        let msg = format!("Failed to initialize RadioApp Studio window/graphics:\n{err}");
        radioapp_core::services::log::log_error("STARTUP", &msg);
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("RadioApp Studio — Launch Failed")
            .set_description(&format!(
                "{msg}\n\nLog folder: {}",
                radioapp_core::services::log::logs_folder().display()
            ))
            .show();
    }
}

