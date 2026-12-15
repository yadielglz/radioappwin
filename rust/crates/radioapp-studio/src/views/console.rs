use egui::{Color32, CornerRadius, Margin, RichText, Stroke, Ui, vec2};
use radioapp_core::models::{format_duration_secs, DeckPlaybackState};

use crate::state::StudioState;
use crate::theme::*;
use crate::widgets::{icon_button, icon_text_button, stereo_vu_meter, waveform_cue_widget, IconKind};

pub fn render_console_view(ui: &mut Ui, state: &mut StudioState) {
    let total_w = ui.available_width();
    let right_w = (total_w * 0.34).clamp(340.0, 480.0);

    egui::SidePanel::right("playout_queue_panel")
        .resizable(true)
        .default_width(right_w)
        .min_width(320.0)
        .frame(egui::Frame::new().fill(BG_APP).inner_margin(Margin::same(10)))
        .show_inside(ui, |ui| {
            render_playout_queue(ui, state);
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG_APP).inner_margin(Margin::same(10)))
        .show_inside(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                render_program_deck(ui, state);
                ui.add_space(10.0);
                render_metering_and_monitor(ui, state);
                ui.add_space(10.0);
                render_cartwall(ui, state);
            });
        });
}

fn render_program_deck(ui: &mut Ui, state: &mut StudioState) {
    let pb_state = state.engine.playback_state();
    let (pos, dur) = state.engine.position_and_duration();
    let pos_sec = pos.as_secs_f64();
    let dur_sec = dur
        .as_secs_f64()
        .max(state.current_track.as_ref().map(|t| t.duration_seconds()).unwrap_or(0.0));
    let rem_sec = (dur_sec - pos_sec).max(0.0);

    deck_frame().show(ui, |ui| {
        // Top status pill row
        ui.horizontal(|ui| {
            badge(ui, "ON AIR PROGRAM DECK", PRIMARY, Color32::WHITE);
            let cat = state
                .current_track
                .as_ref()
                .map(|t| t.category.as_str())
                .unwrap_or("Idle");
            badge(ui, cat, Color32::from_rgb(0x10, 0x25, 0x3D), ACCENT_CYAN);
            badge(
                ui,
                &state.next_transition_summary,
                PURPLE_SOFT,
                Color32::from_rgb(0xE9, 0xD5, 0xFF),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let state_text = match pb_state {
                    DeckPlaybackState::Playing => "ON AIR • PLAYING",
                    DeckPlaybackState::Paused => "PAUSED",
                    DeckPlaybackState::Stopped => "STOPPED",
                };
                let state_col = match pb_state {
                    DeckPlaybackState::Playing => LIVE_GREEN_GLOW,
                    DeckPlaybackState::Paused => WARNING_AMBER,
                    DeckPlaybackState::Stopped => TEXT_MUTED,
                };
                badge(ui, state_text, Color32::from_rgb(0x0C, 0x23, 0x3C), state_col);

                if let Some(intro_ms) = state.current_track.as_ref().and_then(|t| t.intro_cue_ms) {
                    let intro_rem = (intro_ms as f64 / 1000.0) - pos_sec;
                    if intro_rem > 0.1 && pb_state == DeckPlaybackState::Playing {
                        badge(
                            ui,
                            &format!("INTRO {intro_rem:0.1}s"),
                            Color32::from_rgb(0x16, 0x4E, 0x63),
                            Color32::WHITE,
                        );
                    }
                }
            });
        });

        ui.add_space(8.0);

        // Metadata + Broadcast Remaining Timecode
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_max_width((ui.available_width() - 220.0).max(200.0));
                let title = state
                    .current_track
                    .as_ref()
                    .map(|t| t.title.as_str())
                    .unwrap_or("No Track Loaded — Select from Library or Enable Auto-DJ");
                let artist = state
                    .current_track
                    .as_ref()
                    .map(|t| t.artist.as_str())
                    .filter(|a| !a.trim().is_empty())
                    .unwrap_or("RadioApp Studio");

                ui.label(RichText::new(title).size(22.0).strong().color(Color32::WHITE));
                ui.label(RichText::new(artist).size(15.0).strong().color(PRIMARY_GLOW));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if let Some(t) = &state.current_track {
                        badge(
                            ui,
                            &format!("BPM: {}", t.bpm_text()),
                            Color32::from_rgb(0x0F, 0x22, 0x37),
                            LIVE_GREEN_GLOW,
                        );
                        badge(
                            ui,
                            &t.loudness_text(),
                            Color32::from_rgb(0x0F, 0x22, 0x37),
                            ACCENT_CYAN,
                        );
                        if !t.album.trim().is_empty() {
                            badge(
                                ui,
                                &t.album,
                                Color32::from_rgb(0x0F, 0x22, 0x37),
                                TEXT_SECONDARY,
                            );
                        }
                    }
                });
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                well_frame().show(ui, |ui| {
                    ui.set_min_width(195.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("REMAINING").size(10.0).strong().color(TEXT_MUTED));
                        let rem_color = if pb_state == DeckPlaybackState::Playing && rem_sec <= 5.0 {
                            DANGER_RED
                        } else if pb_state == DeckPlaybackState::Playing && rem_sec <= 15.0 {
                            WARNING_AMBER
                        } else {
                            PRIMARY_GLOW
                        };
                        ui.label(
                            RichText::new(format!("-{}", format_duration_secs(rem_sec)))
                                .monospace()
                                .size(30.0)
                                .strong()
                                .color(rem_color),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{} / {}",
                                format_duration_secs(pos_sec),
                                format_duration_secs(dur_sec)
                            ))
                            .monospace()
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                        );
                    });
                });
            });
        });

        ui.add_space(8.0);

        // Interactive Waveform & Cue Timeline
        let peaks = state
            .current_track
            .as_ref()
            .and_then(|t| t.decoded_waveform_peaks());
        let progress = if dur_sec > 0.05 {
            (pos_sec / dur_sec).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let intro_s = state
            .current_track
            .as_ref()
            .and_then(|t| t.intro_cue_ms)
            .map(|ms| ms as f64 / 1000.0);
        let mix_out_s = state
            .current_track
            .as_ref()
            .map(|t| t.effective_mix_out_ms() as f64 / 1000.0);
        let end_s = state
            .current_track
            .as_ref()
            .map(|t| t.effective_end_cue_ms() as f64 / 1000.0);

        if let Some(seek_frac) = waveform_cue_widget(
            ui,
            peaks.as_deref(),
            progress,
            dur_sec,
            intro_s,
            mix_out_s,
            end_s,
        ) {
            state.engine.seek_seconds(seek_frac as f64 * dur_sec);
        }

        ui.add_space(8.0);

        // Transport Controls Bar
        well_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                let is_playing = pb_state == DeckPlaybackState::Playing;
                if icon_text_button(
                    ui,
                    if is_playing { IconKind::Pause } else { IconKind::Play },
                    if is_playing { "Pause" } else { "Play" },
                    if is_playing { WARNING_AMBER_SOFT } else { PRIMARY },
                    if is_playing { WARNING_AMBER } else { PRIMARY_GLOW },
                    Color32::WHITE,
                    Color32::WHITE,
                )
                .clicked()
                {
                    state.toggle_play_pause();
                }

                if icon_text_button(
                    ui,
                    IconKind::Stop,
                    "Stop",
                    BG_CARD,
                    BORDER_MEDIUM,
                    TEXT_PRIMARY,
                    DANGER_RED,
                )
                .clicked()
                {
                    state.engine.stop();
                }
                if icon_text_button(
                    ui,
                    IconKind::Cue,
                    "CUE",
                    BG_CARD,
                    BORDER_MEDIUM,
                    TEXT_PRIMARY,
                    PRIMARY_GLOW,
                )
                .clicked()
                {
                    let cue_s = state
                        .current_track
                        .as_ref()
                        .map(|t| t.effective_start_cue_ms() as f64 / 1000.0)
                        .unwrap_or(0.0);
                    state.engine.seek_seconds(cue_s);
                }
                if icon_text_button(
                    ui,
                    IconKind::NextMix,
                    "Smooth Mix Next",
                    BG_CARD,
                    BORDER_MEDIUM,
                    TEXT_PRIMARY,
                    ACCENT_CYAN,
                )
                .clicked()
                {
                    state.smooth_mix_next();
                }
                if icon_text_button(
                    ui,
                    IconKind::Dice,
                    "Auto-Pick",
                    BG_CARD,
                    BORDER_MEDIUM,
                    TEXT_PRIMARY,
                    LIVE_GREEN_GLOW,
                )
                .clicked()
                {
                    state.enqueue_random_track();
                }
                if icon_text_button(
                    ui,
                    IconKind::Folder,
                    "Load File",
                    BG_CARD,
                    BORDER_MEDIUM,
                    TEXT_PRIMARY,
                    WARNING_AMBER,
                )
                .clicked()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Audio Files", &["mp3", "wav", "flac", "m4a", "aac", "ogg"])
                        .pick_file()
                    {
                        let meta = radioapp_core::audio::probe_audio_metadata(&path);
                        let item = radioapp_core::models::LibraryItem {
                            file_path: path.display().to_string(),
                            title: meta.title,
                            artist: meta.artist,
                            album: meta.album,
                            duration_ms: meta.duration.as_millis() as u64,
                            ..Default::default()
                        };
                        state.load_and_play_item(item);
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for (label, val) in [("1.06x", 1.06), ("1.00x", 1.0), ("0.95x", 0.95)] {
                        if ui.small_button(label).clicked() {
                            state.manual_tempo = val;
                            state.engine.set_manual_tempo(val);
                        }
                    }
                    ui.label(
                        RichText::new(format!("{:.2}x", state.manual_tempo))
                            .monospace()
                            .strong()
                            .color(PRIMARY_GLOW),
                    );
                });
            });
        });
    });
}

fn render_metering_and_monitor(ui: &mut Ui, state: &mut StudioState) {
    let telem = state.engine.latest_telemetry();
    card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() * 0.56).max(200.0));
                ui.horizontal(|ui| {
                    ui.label(RichText::new("MASTER BROADCAST DSP").size(11.0).strong().color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{:.1} LUFS  •  GR -{:.1} dB",
                                telem.momentary_lufs, telem.limiter_gain_reduction_db
                            ))
                            .monospace()
                            .size(11.0)
                            .color(ACCENT_CYAN),
                        );
                    });
                });
                stereo_vu_meter(ui, telem);
            });

            ui.separator();

            ui.vertical(|ui| {
                ui.label(
                    RichText::new("STUDIO MONITOR (DECOUPLED FROM STREAM)")
                        .size(10.5)
                        .strong()
                        .color(TEXT_MUTED),
                );
                ui.horizontal(|ui| {
                    let mut vol = state.settings.local_monitor_volume;
                    if ui
                        .add(egui::Slider::new(&mut vol, 0.0..=1.0).show_value(false))
                        .changed()
                    {
                        state.settings.local_monitor_volume = vol;
                        state
                            .engine
                            .set_monitor_state(vol, state.settings.local_monitor_muted);
                    }
                    ui.label(
                        RichText::new(format!("{:.0}%", state.settings.local_monitor_volume * 100.0))
                            .monospace()
                            .size(11.5),
                    );

                    let muted = state.settings.local_monitor_muted;
                    if icon_text_button(
                        ui,
                        if muted { IconKind::SpeakerMuted } else { IconKind::SpeakerOn },
                        if muted { "Muted" } else { "Live" },
                        if muted { DANGER_RED_SOFT } else { BG_CARD },
                        if muted { DANGER_RED } else { BORDER_MEDIUM },
                        Color32::WHITE,
                        if muted { DANGER_RED } else { LIVE_GREEN_GLOW },
                    )
                    .clicked()
                    {
                        state.settings.local_monitor_muted = !muted;
                        state.engine.set_monitor_state(
                            state.settings.local_monitor_volume,
                            state.settings.local_monitor_muted,
                        );
                    }
                });

                ui.horizontal(|ui| {
                    let mic_on = state.engine.is_mic_talk_over_active();
                    if icon_text_button(
                        ui,
                        IconKind::Mic,
                        if mic_on { "TALK-OVER ACTIVE" } else { "Talk-Over Duck" },
                        if mic_on { WARNING_AMBER_SOFT } else { BG_CARD },
                        if mic_on { WARNING_AMBER } else { BORDER_MEDIUM },
                        Color32::WHITE,
                        if mic_on { WARNING_AMBER } else { PRIMARY_GLOW },
                    )
                    .clicked()
                    {
                        state.engine.toggle_mic_talk_over(state.settings.mic_duck_db);
                    }
                    if icon_text_button(
                        ui,
                        IconKind::Stop,
                        "Stop Overlays",
                        BG_CARD,
                        BORDER_MEDIUM,
                        TEXT_PRIMARY,
                        DANGER_RED,
                    )
                    .clicked()
                    {
                        state.engine.stop_all_overlays();
                    }
                });
            });
        });
    });
}

fn render_cartwall(ui: &mut Ui, state: &mut StudioState) {
    card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("8-PAD INSTANT CARTWALL (F1–F8)")
                    .size(11.5)
                    .strong()
                    .color(TEXT_MUTED),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new("Right-click any pad to assign audio")
                        .size(10.5)
                        .color(TEXT_MUTED),
                );
            });
        });
        ui.add_space(6.0);

        let cols = 4;
        let pad_w = ((ui.available_width() - 24.0) / cols as f32).max(110.0);
        egui::Grid::new("cartwall_grid")
            .spacing([8.0, 8.0])
            .show(ui, |ui| {
                for slot in 0..8 {
                    let pad = state.settings.cart_pads[slot].clone();
                    let col = parse_hex_color(&pad.color_hex, PURPLE_CART);
                    let has_file = !pad.file_path.trim().is_empty();
                    let text = format!(
                        "[F{}] {}\n{}",
                        slot + 1,
                        pad.label,
                        if has_file { "READY" } else { "(Unassigned)" }
                    );
                    let btn = egui::Button::new(
                        RichText::new(text)
                            .size(11.5)
                            .strong()
                            .color(if has_file { Color32::WHITE } else { TEXT_MUTED }),
                    )
                    .min_size(egui::vec2(pad_w, 48.0))
                    .fill(if has_file {
                        col.gamma_multiply(0.35)
                    } else {
                        BG_CARD
                    })
                    .stroke(Stroke::new(1.2_f32, col));

                    let resp = ui.add(btn);
                    if resp.clicked() {
                        state.trigger_cart_pad(slot);
                    }
                    if resp.secondary_clicked() {
                        state.editing_cart_pad_index = Some(slot);
                    }
                    if slot % cols == cols - 1 {
                        ui.end_row();
                    }
                }
            });
    });

    // Inline Cart Pad Editor Modal
    if let Some(slot) = state.editing_cart_pad_index {
        let mut open = true;
        egui::Window::new(format!("Edit Cart Pad F{}", slot + 1))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                let pad = &mut state.settings.cart_pads[slot];
                ui.horizontal(|ui| {
                    ui.label("Label:");
                    ui.text_edit_singleline(&mut pad.label);
                });
                ui.horizontal(|ui| {
                    ui.label("Audio File:");
                    ui.text_edit_singleline(&mut pad.file_path);
                    if ui.button("Browse...").clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter("Audio", &["mp3", "wav", "flac", "m4a", "ogg"])
                            .pick_file()
                        {
                            pad.file_path = p.display().to_string();
                        }
                    }
                });
                ui.checkbox(&mut pad.duck_music, "Auto-Duck Program Audio");
                ui.add(egui::Slider::new(&mut pad.duck_db, -24.0..=0.0).text("Duck (dB)"));
                ui.add(egui::Slider::new(&mut pad.volume, 0.1..=1.5).text("Pad Gain"));
                ui.horizontal(|ui| {
                    if ui.button("Save Pad").clicked() {
                        state.save_settings();
                        state.editing_cart_pad_index = None;
                    }
                    if ui.button("Clear File").clicked() {
                        state.settings.cart_pads[slot].file_path.clear();
                        state.save_settings();
                    }
                });
            });
        if !open {
            state.editing_cart_pad_index = None;
        }
    }
}

fn render_playout_queue(ui: &mut Ui, state: &mut StudioState) {
    card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("PLAYOUT QUEUE ({})", state.queue.len()))
                    .size(13.0)
                    .strong()
                    .color(PRIMARY_GLOW),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_text_button(
                    ui,
                    IconKind::Trash,
                    "Clear",
                    BG_CARD,
                    BORDER_MEDIUM,
                    TEXT_SECONDARY,
                    DANGER_RED,
                )
                .clicked()
                {
                    state.queue.clear();
                    state.engine.clear_next();
                    state.persist_queue_now();
                }
                if icon_text_button(
                    ui,
                    IconKind::Refresh,
                    "Refill Hr",
                    BG_CARD,
                    BORDER_MEDIUM,
                    TEXT_PRIMARY,
                    PRIMARY_GLOW,
                )
                .clicked()
                {
                    state.sweeper_projection_dirty = true;
                    state.ensure_auto_dj_queue();
                }
            });
        });

        ui.label(
            RichText::new(&state.active_rotation_summary)
                .size(11.0)
                .color(LIVE_GREEN_GLOW),
        );
        ui.label(
            RichText::new(&state.station_id_status_summary)
                .size(10.5)
                .color(TEXT_MUTED),
        );
        if state.settings.sweepers_enabled {
            let swp_in_q = state
                .queue
                .iter()
                .filter(|q| q.cue_badge == "SWP" || q.cue_badge == "OVL")
                .count();
            ui.label(
                RichText::new(format!(
                    "Sweepers: every {}-{} song(s) • {:.1}m cooldown • {} in queue",
                    state.settings.sweeper_min_songs,
                    state.settings.sweeper_max_songs,
                    state.settings.sweeper_min_cooldown_minutes,
                    swp_in_q
                ))
                .size(10.5)
                .color(Color32::from_rgb(0xC4, 0xB5, 0xFD)),
            );
        }
        ui.separator();

        let mut remove_idx: Option<usize> = None;
        let mut play_now_idx: Option<usize> = None;
        let mut move_up_idx: Option<usize> = None;
        let mut move_down_idx: Option<usize> = None;
        let queue_len = state.queue.len();

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (idx, entry) in state.queue.iter().enumerate() {
                    let is_id = entry.cue_badge == "ID";
                    let is_swp = entry.cue_badge == "SWP" || entry.cue_badge == "OVL";
                    let bg = if is_id {
                        Color32::from_rgb(0x11, 0x29, 0x3E)
                    } else if is_swp {
                        Color32::from_rgb(0x22, 0x17, 0x3B)
                    } else if idx == 0 {
                        Color32::from_rgb(0x18, 0x29, 0x42)
                    } else if state.selected_queue_index == Some(idx) {
                        BG_CARD_HOVER
                    } else {
                        BG_CARD
                    };
                    let stroke_col = if is_id {
                        ACCENT_CYAN
                    } else if is_swp {
                        PURPLE_CART
                    } else if idx == 0 {
                        PRIMARY
                    } else {
                        BORDER_SOFT
                    };
                    let accent_strip = if is_id {
                        ACCENT_CYAN
                    } else if is_swp {
                        PURPLE_CART
                    } else if idx == 0 {
                        PRIMARY_GLOW
                    } else {
                        BORDER_MEDIUM
                    };

                    let frame_resp = egui::Frame::new()
                        .fill(bg)
                        .stroke(Stroke::new(1.0_f32, stroke_col))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin {
                            left: 11,
                            right: 8,
                            top: 6,
                            bottom: 6,
                        })
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let total_w = ui.available_width();
                            let btn_sz = vec2(23.0, 21.0);
                            // Reserve fixed right width for up to 4 compact vector icon buttons
                            let btn_count = 2usize
                                + usize::from(idx > 0)
                                + usize::from(idx + 1 < queue_len);
                            let right_reserved = (btn_count as f32) * (btn_sz.x + 4.0) + 6.0;
                            let time_w = 56.0_f32;
                            let badge_w = if entry.cue_badge.is_empty() { 0.0 } else { 42.0 };
                            let text_w = (total_w - time_w - badge_w - right_reserved - 14.0).max(70.0);

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;

                                let air_str = entry
                                    .projected_air_time
                                    .map(|t| t.format("%H:%M:%S").to_string())
                                    .unwrap_or_else(|| format!("#{}", idx + 1));
                                ui.add_sized(
                                    vec2(time_w, 28.0),
                                    egui::Label::new(
                                        RichText::new(air_str)
                                            .monospace()
                                            .size(10.5)
                                            .color(if idx == 0 { PRIMARY_GLOW } else { TEXT_MUTED }),
                                    ),
                                );

                                if !entry.cue_badge.is_empty() {
                                    let (b_bg, b_fg) = match entry.cue_badge.as_str() {
                                        "ID" => (PRIMARY, Color32::WHITE),
                                        "SWP" | "OVL" => (PURPLE_CART, Color32::WHITE),
                                        "AD" => (WARNING_AMBER, Color32::BLACK),
                                        _ => (BORDER_MEDIUM, Color32::WHITE),
                                    };
                                    badge(ui, &entry.cue_badge, b_bg, b_fg);
                                }

                                // Non-overlapping truncated title + subtitle column
                                let sub = if entry.item.artist.trim().is_empty() {
                                    format!("{} • {}", entry.source_label, entry.item.duration_text())
                                } else {
                                    format!(
                                        "{} • {} • {}",
                                        entry.item.artist,
                                        entry.item.duration_text(),
                                        entry.source_label
                                    )
                                };
                                let tooltip = format!("{}\n{}", entry.item.title, sub);
                                ui.allocate_ui_with_layout(
                                    vec2(text_w, 32.0),
                                    egui::Layout::top_down(egui::Align::LEFT),
                                    |ui| {
                                        ui.set_max_width(text_w);
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&entry.item.title)
                                                    .size(12.0)
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&tooltip);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&sub).size(10.5).color(TEXT_MUTED),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&tooltip);
                                    },
                                );

                                // Crisp right-aligned vector icon buttons
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if icon_button(
                                            ui,
                                            IconKind::Close,
                                            btn_sz,
                                            "Remove from queue",
                                            BG_WELL,
                                            DANGER_RED_SOFT,
                                            TEXT_MUTED,
                                        )
                                        .clicked()
                                        {
                                            remove_idx = Some(idx);
                                        }
                                        if idx + 1 < queue_len
                                            && icon_button(
                                                ui,
                                                IconKind::Down,
                                                btn_sz,
                                                "Move down",
                                                BG_WELL,
                                                BG_CARD_HOVER,
                                                TEXT_SECONDARY,
                                            )
                                            .clicked()
                                        {
                                            move_down_idx = Some(idx);
                                        }
                                        if idx > 0
                                            && icon_button(
                                                ui,
                                                IconKind::Up,
                                                btn_sz,
                                                "Move up",
                                                BG_WELL,
                                                BG_CARD_HOVER,
                                                TEXT_SECONDARY,
                                            )
                                            .clicked()
                                        {
                                            move_up_idx = Some(idx);
                                        }
                                        if icon_button(
                                            ui,
                                            IconKind::Play,
                                            btn_sz,
                                            "Play immediately",
                                            BG_WELL,
                                            LIVE_GREEN_SOFT,
                                            LIVE_GREEN_GLOW,
                                        )
                                        .clicked()
                                        {
                                            play_now_idx = Some(idx);
                                        }
                                    },
                                );
                            });
                        });

                    // Left color accent bar inside each card
                    let r = frame_resp.response.rect;
                    let strip = egui::Rect::from_min_max(
                        egui::pos2(r.left() + 1.0, r.top() + 3.0),
                        egui::pos2(r.left() + 4.5, r.bottom() - 3.0),
                    );
                    ui.painter()
                        .rect_filled(strip, CornerRadius::same(2), accent_strip);

                    ui.add_space(4.0);
                }
            });

        if let Some(i) = remove_idx {
            state.queue.remove(i);
            state.recalculate_projected_times();
            state.preload_next_from_queue();
            state.persist_queue_now();
        } else if let Some(i) = move_up_idx {
            state.queue.swap(i, i - 1);
            state.recalculate_projected_times();
            state.preload_next_from_queue();
            state.persist_queue_now();
        } else if let Some(i) = move_down_idx {
            state.queue.swap(i, i + 1);
            state.recalculate_projected_times();
            state.preload_next_from_queue();
            state.persist_queue_now();
        } else if let Some(i) = play_now_idx {
            let entry = state.queue.remove(i);
            state.load_and_play_item(entry.item);
            state.recalculate_projected_times();
            state.persist_queue_now();
        }
    });
}
