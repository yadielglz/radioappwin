use egui::{Color32, Margin, RichText, Ui};
use radioapp_core::models::{
    AppVersionInfo, CrossfadeCurve, StationIdEnforcementMode, StreamServerType,
    SweeperPlaybackMode, TransitionMode,
};
use radioapp_core::services::{recent_logs, set_auto_start_enabled};

use crate::state::{SettingsSubTab, StudioState};
use crate::theme::*;
use crate::widgets::{icon_nav_button, icon_text_button, station_id_window_bar, IconKind};

pub fn render_settings_view(ui: &mut Ui, state: &mut StudioState) {
    egui::SidePanel::left("settings_subnav")
        .resizable(false)
        .exact_width(232.0)
        .frame(egui::Frame::new().fill(BG_APP).inner_margin(Margin::same(10)))
        .show_inside(ui, |ui| {
            card_frame().show(ui, |ui| {
                ui.label(RichText::new("STUDIO SETTINGS").size(12.5).strong().color(PRIMARY_GLOW));
                ui.add_space(6.0);
                for (tab, icon, label) in [
                    (SettingsSubTab::GeneralCloud, IconKind::Gear, "General & Cloud PC"),
                    (SettingsSubTab::SweepersAndIds, IconKind::Megaphone, "Sweepers & Station IDs"),
                    (SettingsSubTab::AudioAndTransitions, IconKind::Sliders, "Audio DSP & Transitions"),
                    (SettingsSubTab::Streaming, IconKind::Broadcast, "Live Streaming"),
                    (SettingsSubTab::Updates, IconKind::Download, "Updates & GitHub"),
                    (SettingsSubTab::Diagnostics, IconKind::Database, "Database & Logs"),
                ] {
                    if icon_nav_button(ui, icon, label, state.settings_sub_tab == tab).clicked() {
                        state.settings_sub_tab = tab;
                    }
                    ui.add_space(2.0);
                }
                ui.add_space(12.0);
                if icon_text_button(
                    ui,
                    IconKind::Save,
                    "Save & Apply All",
                    PRIMARY,
                    PRIMARY_GLOW,
                    Color32::WHITE,
                    Color32::WHITE,
                )
                .clicked()
                {
                    state.save_settings();
                }
            });
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG_APP).inner_margin(Margin::same(10)))
        .show_inside(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| match state.settings_sub_tab {
                SettingsSubTab::GeneralCloud => render_general_cloud(ui, state),
                SettingsSubTab::SweepersAndIds => render_sweepers_and_ids(ui, state),
                SettingsSubTab::AudioAndTransitions => render_audio_transitions(ui, state),
                SettingsSubTab::Streaming => render_streaming(ui, state),
                SettingsSubTab::Updates => render_updates(ui, state),
                SettingsSubTab::Diagnostics => render_diagnostics(ui, state),
            });
        });
}

fn render_general_cloud(ui: &mut Ui, state: &mut StudioState) {
    card_frame().show(ui, |ui| {
        ui.label(RichText::new("GENERAL & CLOUD PC UNATTENDED CONTINUITY").size(13.5).strong().color(PRIMARY_GLOW));
        ui.separator();

        ui.checkbox(&mut state.settings.auto_start_playback_on_startup, "Auto-Start Playout on Launch");
        ui.checkbox(&mut state.settings.auto_connect_stream_on_startup, "Auto-Connect Live Stream on Launch");
        ui.checkbox(&mut state.settings.restore_queue_on_startup, "Restore Playout Queue on Startup");
        ui.checkbox(&mut state.settings.auto_analyze_library_in_background, "Auto-Analyze Imported Tracks (LUFS / BPM / Waveform)");
        if ui.checkbox(&mut state.auto_start_os_enabled, "Start RadioApp Studio Automatically on Login (Windows / Linux)").changed() {
            if let Err(e) = set_auto_start_enabled(state.auto_start_os_enabled) {
                state.status_banner = format!("Auto-start toggle failed: {e}");
            }
        }

        ui.add_space(8.0);
        ui.label(RichText::new("24/7 Cloud PC & Watchdog").strong().color(ACCENT_CYAN));
        ui.checkbox(&mut state.settings.cloud_unattended_mode_enabled, "Cloud PC Unattended Mode");
        ui.checkbox(&mut state.settings.auto_fallback_to_headless_clock, "Auto-Fallback to Precision Headless Broadcast Clock (RDP-Safe)");
        ui.checkbox(&mut state.settings.keep_system_awake_while_running, "Prevent System Sleep / Away Mode");
        ui.checkbox(&mut state.settings.elevate_process_priority, "Elevate Process Priority (AboveNormal)");

        ui.add_space(8.0);
        ui.checkbox(&mut state.settings.silence_watchdog_enabled, "Dead-Air Silence Watchdog");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut state.settings.silence_watchdog_timeout_seconds).range(3..=60).prefix("Timeout: ").suffix("s"));
            ui.add(egui::DragValue::new(&mut state.settings.silence_watchdog_threshold_db).range(-72.0..=-24.0).prefix("Floor: ").suffix(" dB"));
        });

        ui.add_space(8.0);
        ui.label(RichText::new("Auto-DJ & Hour Back-Timing").strong().color(ACCENT_CYAN));
        ui.checkbox(&mut state.settings.auto_dj_fill_current_hour, "Back-Time Current Hour Playset to XX:59:59 (Zero Old-Rotation Spillover)");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut state.settings.auto_dj_artist_separation_minutes).range(0..=360).prefix("Artist Sep: ").suffix("m"));
            ui.add(egui::DragValue::new(&mut state.settings.auto_dj_track_separation_hours).range(0..=48).prefix("Track Sep: ").suffix("h"));
            ui.add(egui::DragValue::new(&mut state.settings.auto_dj_queue_depth).range(2..=30).prefix("Min Queue: "));
        });

        ui.add_space(8.0);
        ui.checkbox(&mut state.settings.now_playing_file_export_enabled, "Export Now Playing Text File");
        ui.horizontal(|ui| {
            ui.label("Format:");
            ui.text_edit_singleline(&mut state.settings.now_playing_format);
        });
    });
}

fn render_sweepers_and_ids(ui: &mut Ui, state: &mut StudioState) {
    // Sweeper Threshold Editor
    card_frame().show(ui, |ui| {
        ui.label(RichText::new("SWEEPER THRESHOLDS & FM BROADCAST ENFORCEMENT").size(13.5).strong().color(PURPLE_CART));
        ui.separator();

        ui.checkbox(&mut state.settings.sweepers_enabled, "Enable Automated Sweepers");
        ui.horizontal(|ui| {
            ui.label("Sweeper Folder:");
            ui.text_edit_singleline(&mut state.settings.sweeper_folder);
            if icon_text_button(
                ui,
                IconKind::Folder,
                "Browse...",
                BG_CARD,
                BORDER_MEDIUM,
                TEXT_PRIMARY,
                WARNING_AMBER,
            )
            .clicked()
            {
                if let Some(f) = rfd::FileDialog::new().pick_folder() {
                    state.settings.sweeper_folder = f.display().to_string();
                    state.refresh_imaging_diagnostics();
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Categories (CSV):");
            ui.text_edit_singleline(&mut state.settings.sweeper_category_names);
        });
        ui.horizontal(|ui| {
            if ui
                .add(egui::DragValue::new(&mut state.settings.sweeper_min_songs).range(1..=30).prefix("Min Songs: "))
                .changed()
            {
                if state.settings.sweeper_max_songs < state.settings.sweeper_min_songs {
                    state.settings.sweeper_max_songs = state.settings.sweeper_min_songs;
                }
            }
            if ui
                .add(egui::DragValue::new(&mut state.settings.sweeper_max_songs).range(1..=30).prefix("Max Songs: "))
                .changed()
            {
                if state.settings.sweeper_min_songs > state.settings.sweeper_max_songs {
                    state.settings.sweeper_min_songs = state.settings.sweeper_max_songs;
                }
            }
            ui.add(egui::DragValue::new(&mut state.settings.sweeper_min_cooldown_minutes).speed(0.5).range(0.0..=60.0).prefix("Cooldown: ").suffix("m"));
        });
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut state.settings.sweeper_min_duration_seconds).speed(0.5).range(0.2..=60.0).prefix("Min Dur: ").suffix("s"));
            ui.add(egui::DragValue::new(&mut state.settings.sweeper_max_duration_seconds).speed(0.5).range(1.0..=180.0).prefix("Max Dur: ").suffix("s"));
            ui.add(egui::DragValue::new(&mut state.settings.sweeper_overlay_duck_db).speed(0.5).range(-24.0..=0.0).prefix("Overlay Duck: ").suffix(" dB"));
        });
        ui.horizontal(|ui| {
            ui.label("Playback Mode:");
            egui::ComboBox::from_id_salt("swp_mode")
                .selected_text(state.settings.sweeper_playback_mode.display_name())
                .show_ui(ui, |ui| {
                    for m in SweeperPlaybackMode::ALL {
                        ui.selectable_value(&mut state.settings.sweeper_playback_mode, m, m.display_name());
                    }
                });
            if icon_text_button(
                ui,
                IconKind::Refresh,
                "Apply & Re-Project Queue",
                PURPLE_SOFT,
                PURPLE_CART,
                Color32::WHITE,
                Color32::WHITE,
            )
            .clicked()
            {
                state.save_settings();
            }
        });
        ui.checkbox(&mut state.settings.sweeper_avoid_adjacent_imaging, "Avoid Adjacent Imaging (Never stack back-to-back with IDs/Ads)");

        let projected_swp_count = state.queue.iter().filter(|q| q.is_projected_sweeper).count();
        ui.label(
            RichText::new(format!(
                "{}  •  Active policy: every {}-{} song(s), {:.1}m cooldown ({} projected in queue)",
                state.sweeper_pool_diag.summary_text,
                state.settings.sweeper_min_songs,
                state.settings.sweeper_max_songs,
                state.settings.sweeper_min_cooldown_minutes,
                projected_swp_count,
            ))
            .size(11.5)
            .color(if state.sweeper_pool_diag.eligible.is_empty() { WARNING_AMBER } else { LIVE_GREEN_GLOW }),
        );
    });

    ui.add_space(10.0);

    // Station ID Threshold Editor + Visual 60-min Window Bar
    card_frame().show(ui, |ui| {
        ui.label(RichText::new("STATION ID — STRICT ONCE-PER-HOURSET ENFORCEMENT").size(13.5).strong().color(PRIMARY_GLOW));
        ui.separator();

        ui.checkbox(&mut state.settings.radio_ids_enabled, "Enable Top-of-Hour Station IDs (Once Per Hour / Hourset)");
        ui.horizontal(|ui| {
            ui.label("Station ID Folder:");
            ui.text_edit_singleline(&mut state.settings.radio_id_folder);
            if ui.button("Browse...").clicked() {
                if let Some(f) = rfd::FileDialog::new().pick_folder() {
                    state.settings.radio_id_folder = f.display().to_string();
                    state.refresh_imaging_diagnostics();
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Categories (CSV):");
            ui.text_edit_singleline(&mut state.settings.radio_id_category_names);
        });
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut state.settings.radio_id_minute).range(0..=59).prefix("Target Min :"));
            ui.add(egui::DragValue::new(&mut state.settings.radio_id_tolerance_before_minutes).range(0..=30).prefix("Early Tol: -").suffix("m"));
            ui.add(egui::DragValue::new(&mut state.settings.radio_id_tolerance_after_minutes).range(0..=30).prefix("Late Tol: +").suffix("m"));
        });

        station_id_window_bar(
            ui,
            state.settings.radio_id_minute,
            state.settings.radio_id_tolerance_before_minutes,
            state.settings.radio_id_tolerance_after_minutes,
        );

        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut state.settings.radio_id_min_duration_seconds).speed(0.5).range(0.5..=60.0).prefix("Min Dur: ").suffix("s"));
            ui.add(egui::DragValue::new(&mut state.settings.radio_id_max_duration_seconds).speed(0.5).range(1.0..=180.0).prefix("Max Dur: ").suffix("s"));
            ui.add(egui::DragValue::new(&mut state.settings.radio_id_overlay_duck_db).speed(0.5).range(-24.0..=0.0).prefix("Overlay Duck: ").suffix(" dB"));
        });
        ui.horizontal(|ui| {
            ui.label("Enforcement Mode:");
            egui::ComboBox::from_id_salt("id_enforce_mode")
                .selected_text(state.settings.radio_id_enforcement_mode.display_name())
                .show_ui(ui, |ui| {
                    for m in StationIdEnforcementMode::ALL {
                        ui.selectable_value(&mut state.settings.radio_id_enforcement_mode, m, m.display_name());
                    }
                });
        });

        ui.label(
            RichText::new(&state.station_id_pool_diag.summary_text)
                .size(11.5)
                .color(if state.station_id_pool_diag.eligible.is_empty() { WARNING_AMBER } else { LIVE_GREEN_GLOW }),
        );
    });
}

fn render_audio_transitions(ui: &mut Ui, state: &mut StudioState) {
    card_frame().show(ui, |ui| {
        ui.label(RichText::new("FM RADIO GAPLESS & TRANSITION ENGINE").size(13.5).strong().color(PRIMARY_GLOW));
        ui.separator();

        ui.checkbox(&mut state.settings.gapless_playback_enabled, "Enable Gapless & Smart Transitions");
        ui.horizontal(|ui| {
            ui.label("Transition Mode:");
            egui::ComboBox::from_id_salt("trans_mode")
                .selected_text(state.settings.transition_mode.display_name())
                .show_ui(ui, |ui| {
                    for m in TransitionMode::ALL {
                        ui.selectable_value(&mut state.settings.transition_mode, m, m.display_name());
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.label("Crossfade Curve:");
            egui::ComboBox::from_id_salt("xfade_curve")
                .selected_text(state.settings.crossfade_curve.display_name())
                .show_ui(ui, |ui| {
                    for c in CrossfadeCurve::ALL {
                        ui.selectable_value(&mut state.settings.crossfade_curve, c, c.display_name());
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut state.settings.classic_crossfade_ms).range(100..=12000).prefix("Classic XFade: ").suffix(" ms"));
            ui.add(egui::DragValue::new(&mut state.settings.manual_skip_crossfade_ms).range(100..=4000).prefix("Manual Skip: ").suffix(" ms"));
            ui.add(egui::DragValue::new(&mut state.settings.commercial_gapless_ms).range(0..=500).prefix("Spot Segue: ").suffix(" ms"));
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut state.settings.auto_mix_bass_swap_enabled, "LR24 Bass-Swap EQ");
            ui.add(egui::DragValue::new(&mut state.settings.auto_mix_bass_swap_hz).range(80.0..=400.0).prefix("Crossover: ").suffix(" Hz"));
            ui.add(egui::DragValue::new(&mut state.settings.auto_mix_max_tempo_stretch_percent).speed(0.5).range(0.0..=12.0).prefix("Max Stretch: ±").suffix("%"));
        });

        ui.add_space(10.0);
        ui.label(RichText::new("BROADCAST LOUDNESS & TRUE-PEAK LIMITER").strong().color(ACCENT_CYAN));
        ui.checkbox(&mut state.settings.audio_normalization_enabled, "EBU R128 Per-Track Loudness Normalization");
        ui.checkbox(&mut state.settings.audio_limiter_enabled, "5ms Lookahead Brickwall True-Peak Limiter");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut state.settings.normalization_target_db).speed(0.5).range(-24.0..=-6.0).prefix("Target: ").suffix(" LUFS"));
            ui.add(egui::DragValue::new(&mut state.settings.true_peak_ceiling_db).speed(0.1).range(-6.0..=-0.1).prefix("Ceiling: ").suffix(" dBTP"));
            ui.add(egui::DragValue::new(&mut state.settings.broadcast_master_gain_db).speed(0.5).range(-24.0..=12.0).prefix("Master Gain: ").suffix(" dB"));
        });

        ui.add_space(10.0);
        ui.label(RichText::new("AUDIO OUTPUT DEVICES (WASAPI / ALSA / HEADLESS)").strong().color(ACCENT_CYAN));
        let cur_out = state
            .output_devices
            .iter()
            .find(|d| d.device_number == state.settings.output_device_number)
            .map(|d| d.display_name())
            .unwrap_or_else(|| "System Default".to_string());
        ui.horizontal(|ui| {
            ui.label("Program Output:");
            egui::ComboBox::from_id_salt("prog_out_dev")
                .selected_text(cur_out)
                .show_ui(ui, |ui| {
                    for dev in &state.output_devices {
                        ui.selectable_value(
                            &mut state.settings.output_device_number,
                            dev.device_number,
                            dev.display_name(),
                        );
                    }
                });
            if icon_text_button(
                ui,
                IconKind::Refresh,
                "Refresh Devices",
                BG_CARD,
                BORDER_MEDIUM,
                TEXT_PRIMARY,
                ACCENT_CYAN,
            )
            .clicked()
            {
                state.output_devices = crate::engine::AudioPlaybackEngine::get_output_devices();
            }
        });
    });
}

fn render_streaming(ui: &mut Ui, state: &mut StudioState) {
    card_frame().show(ui, |ui| {
        ui.label(RichText::new("LIVE ICECAST / SHOUTCAST MP3 STREAMING").size(13.5).strong().color(LIVE_GREEN_GLOW));
        ui.separator();

        ui.horizontal(|ui| {
            ui.label("Server Type:");
            ui.radio_value(&mut state.settings.stream_server_type, StreamServerType::Icecast, "Icecast2");
            ui.radio_value(&mut state.settings.stream_server_type, StreamServerType::Shoutcast, "SHOUTcast v1/v2");
        });
        ui.horizontal(|ui| {
            ui.label("Host:");
            ui.text_edit_singleline(&mut state.settings.stream_host);
            ui.label("Port:");
            ui.add(egui::DragValue::new(&mut state.settings.stream_port).range(1..=65535));
            ui.label("Bitrate:");
            egui::ComboBox::from_id_salt("stream_br")
                .selected_text(format!("{} kbps", state.settings.stream_bitrate))
                .show_ui(ui, |ui| {
                    for br in [64u16, 96, 128, 160, 192, 256, 320] {
                        ui.selectable_value(&mut state.settings.stream_bitrate, br, format!("{br} kbps"));
                    }
                });
        });

        if state.settings.stream_server_type == StreamServerType::Icecast {
            ui.horizontal(|ui| {
                ui.label("Mount:");
                ui.text_edit_singleline(&mut state.settings.stream_mount);
                ui.label("Username:");
                ui.text_edit_singleline(&mut state.settings.stream_username);
            });
        } else {
            ui.horizontal(|ui| {
                ui.label("SHOUTcast Stream ID (0=v1, 1+=v2):");
                ui.add(egui::DragValue::new(&mut state.settings.stream_shoutcast_stream_id).range(0..=99));
            });
        }

        ui.horizontal(|ui| {
            ui.label("Password:");
            ui.add(egui::TextEdit::singleline(&mut state.settings.stream_password).password(true));
        });

        ui.horizontal(|ui| {
            ui.label("Station Name:");
            ui.text_edit_singleline(&mut state.settings.stream_station_name);
            ui.label("Genre:");
            ui.text_edit_singleline(&mut state.settings.stream_station_genre);
        });
        ui.horizontal(|ui| {
            ui.label("Station URL:");
            ui.text_edit_singleline(&mut state.settings.stream_station_url);
        });

        ui.checkbox(&mut state.settings.stream_push_metadata, "Push Live Track Metadata (Artist - Title)");
        ui.checkbox(&mut state.settings.stream_auto_reconnect, "Auto-Reconnect on Stream Drop");

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if icon_text_button(
                ui,
                IconKind::Bolt,
                "Test TCP Connection",
                BG_CARD,
                BORDER_MEDIUM,
                TEXT_PRIMARY,
                ACCENT_CYAN,
            )
            .clicked()
            {
                state.test_stream_connection_async();
            }
            let connected = state.engine.streaming.is_connected();
            if icon_text_button(
                ui,
                if connected { IconKind::Stop } else { IconKind::Broadcast },
                if connected { "Disconnect" } else { "Go ON AIR" },
                if connected { DANGER_RED_SOFT } else { LIVE_GREEN_SOFT },
                if connected { DANGER_RED } else { LIVE_GREEN },
                Color32::WHITE,
                if connected { DANGER_RED } else { LIVE_GREEN_GLOW },
            )
            .clicked()
            {
                state.save_settings();
                state.toggle_stream();
            }
            ui.label(RichText::new(&state.stream_test_status).color(ACCENT_CYAN));
        });
    });
}

fn render_updates(ui: &mut Ui, state: &mut StudioState) {
    card_frame().show(ui, |ui| {
        ui.label(
            RichText::new(format!("UPDATES & GITHUB RELEASES (CURRENT v{})", AppVersionInfo::VERSION))
                .size(13.5)
                .strong()
                .color(PRIMARY_GLOW),
        );
        ui.separator();

        ui.horizontal(|ui| {
            ui.label("GitHub Repo (owner/repo):");
            ui.text_edit_singleline(&mut state.settings.git_update_repository);
        });
        ui.horizontal(|ui| {
            ui.label("Private Repo PAT (optional, DPAPI protected):");
            ui.add(egui::TextEdit::singleline(&mut state.settings.git_update_token).password(true));
        });
        ui.checkbox(&mut state.settings.auto_check_for_updates_on_startup, "Check for Updates Automatically on Startup");

        ui.horizontal(|ui| {
            ui.add_enabled_ui(!state.update_busy, |ui| {
                if icon_text_button(
                    ui,
                    IconKind::Search,
                    "Check GitHub Releases",
                    PRIMARY,
                    PRIMARY_GLOW,
                    Color32::WHITE,
                    Color32::WHITE,
                )
                .clicked()
                {
                    state.save_settings();
                    state.check_for_updates_async();
                }
            });
            if icon_text_button(
                ui,
                IconKind::Refresh,
                "Check Local Git Repo",
                BG_CARD,
                BORDER_MEDIUM,
                TEXT_PRIMARY,
                ACCENT_CYAN,
            )
            .clicked()
            {
                state.check_local_git_async();
            }
        });

        ui.label(RichText::new(&state.update_status_text).color(ACCENT_CYAN));
        if !state.local_git_status.is_empty() {
            ui.label(RichText::new(&state.local_git_status).size(11.0).color(TEXT_MUTED));
        }

        if let Some(upd) = state.update_result.clone() {
            if upd.success {
                ui.add_space(6.0);
                well_frame().show(ui, |ui| {
                    ui.label(RichText::new(format!("{} ({})", upd.release_title, upd.tag_name)).strong());
                    if !upd.release_notes.is_empty() {
                        ui.label(RichText::new(&upd.release_notes).size(11.0).color(TEXT_SECONDARY));
                    }
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(!state.update_busy, |ui| {
                            #[cfg(windows)]
                            {
                                if let Some(msi) = upd.msi_asset {
                                    if icon_text_button(
                                        ui,
                                        IconKind::Download,
                                        "Install Windows MSI",
                                        PRIMARY,
                                        PRIMARY_GLOW,
                                        Color32::WHITE,
                                        Color32::WHITE,
                                    )
                                    .clicked()
                                    {
                                        state.download_and_install_update_async(msi);
                                    }
                                }
                                if let Some(zip) = upd.portable_zip_asset {
                                    if icon_text_button(
                                        ui,
                                        IconKind::Download,
                                        "Update Portable ZIP",
                                        BG_CARD,
                                        BORDER_MEDIUM,
                                        TEXT_PRIMARY,
                                        PRIMARY_GLOW,
                                    )
                                    .clicked()
                                    {
                                        state.download_and_install_update_async(zip);
                                    }
                                }
                            }
                            #[cfg(not(windows))]
                            {
                                if let Some(deb) = upd.deb_asset {
                                    if icon_text_button(
                                        ui,
                                        IconKind::Download,
                                        "Install Debian .deb",
                                        PRIMARY,
                                        PRIMARY_GLOW,
                                        Color32::WHITE,
                                        Color32::WHITE,
                                    )
                                    .clicked()
                                    {
                                        state.download_and_install_update_async(deb);
                                    }
                                }
                            }
                        });
                    });
                });
            }
        }
    });
}

fn render_diagnostics(ui: &mut Ui, state: &mut StudioState) {
    card_frame().show(ui, |ui| {
        ui.label(RichText::new("DATABASE, BACKUPS & STUDIO LOGS").size(13.5).strong().color(PRIMARY_GLOW));
        ui.separator();

        ui.label(format!("SQLite Database: {}", state.db.path().display()));
        ui.label(format!("Settings File: {}", state.settings_service.settings_path().display()));

        ui.horizontal(|ui| {
            if icon_text_button(
                ui,
                IconKind::Check,
                "Verify SQLite Integrity",
                BG_CARD,
                BORDER_MEDIUM,
                TEXT_PRIMARY,
                LIVE_GREEN_GLOW,
            )
            .clicked()
            {
                let (_, msg) = state.db.verify_integrity();
                state.status_banner = msg;
            }
            if icon_text_button(
                ui,
                IconKind::Save,
                "Backup Database Now",
                BG_CARD,
                BORDER_MEDIUM,
                TEXT_PRIMARY,
                PRIMARY_GLOW,
            )
            .clicked()
            {
                match state.db.create_backup(None) {
                    Ok(p) => state.status_banner = format!("Database backup saved to {}", p.display()),
                    Err(e) => state.status_banner = format!("Backup failed: {e}"),
                }
            }
            if icon_text_button(
                ui,
                IconKind::Export,
                "Export Settings Backup",
                BG_CARD,
                BORDER_MEDIUM,
                TEXT_PRIMARY,
                ACCENT_CYAN,
            )
            .clicked()
            {
                if let Some(p) = rfd::FileDialog::new()
                    .set_file_name("radioapp-settings-backup.json")
                    .save_file()
                {
                    match state.settings_service.export_backup(&state.settings, &p) {
                        Ok(()) => state.status_banner = format!("Settings exported to {}", p.display()),
                        Err(e) => state.status_banner = e,
                    }
                }
            }
        });

        ui.add_space(8.0);
        ui.label(RichText::new("RECENT DIAGNOSTICS LOG").size(11.0).strong().color(TEXT_MUTED));
        well_frame().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(280.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in recent_logs() {
                        ui.label(RichText::new(line).monospace().size(10.5).color(TEXT_SECONDARY));
                    }
                });
        });
    });
}
