use chrono::{Local, Weekday};
use egui::{Color32, Margin, RichText, Ui, vec2};
use radioapp_core::models::{
    RotationBlock, RotationDayMask, RotationSourceKind, ScheduleEventType, ScheduleItem,
    ScheduleRepeatMode,
};
use radioapp_core::services::RotationService;

use crate::state::StudioState;
use crate::theme::*;
use crate::widgets::{icon_button, icon_text_button, rotation_timeline_widget, IconKind};

pub fn render_schedule_view(ui: &mut Ui, state: &mut StudioState) {
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG_APP).inner_margin(Margin::same(10)))
        .show_inside(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                render_rotation_manager(ui, state);
                ui.add_space(12.0);
                render_scheduled_events(ui, state);
            });
        });
}

fn render_rotation_manager(ui: &mut Ui, state: &mut StudioState) {
    card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("VISUAL 24-HOUR ROTATION MANAGER")
                    .size(14.0)
                    .strong()
                    .color(PRIMARY_GLOW),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_text_button(
                    ui,
                    IconKind::Save,
                    "Save Rotation",
                    PRIMARY,
                    PRIMARY_GLOW,
                    Color32::WHITE,
                    Color32::WHITE,
                )
                .clicked()
                {
                    state.save_settings();
                }
                if icon_text_button(
                    ui,
                    IconKind::Plus,
                    "Add Block",
                    BG_CARD,
                    BORDER_MEDIUM,
                    TEXT_PRIMARY,
                    PRIMARY_GLOW,
                )
                .clicked()
                {
                    let blk = RotationBlock::default();
                    let id = blk.id.clone();
                    state.settings.rotation_blocks.push(blk);
                    state.selected_rotation_block_id = Some(id);
                }
                for (key, label) in [
                    ("all_music_24h", "24/7 All Music"),
                    ("weekday_weekend", "Weekday/Weekend"),
                    ("broadcast_dayparts", "5-Daypart Template"),
                ] {
                    if ui.small_button(label).clicked() {
                        state.settings.rotation_blocks = RotationService::create_preset_blocks(key);
                        state.selected_rotation_block_id =
                            state.settings.rotation_blocks.first().map(|b| b.id.clone());
                        state.save_settings();
                    }
                }
            });
        });

        ui.add_space(6.0);

        // Day-of-week selector + 24h coverage report
        ui.horizontal(|ui| {
            for (wd, name) in [
                (Weekday::Mon, "Mon"),
                (Weekday::Tue, "Tue"),
                (Weekday::Wed, "Wed"),
                (Weekday::Thu, "Thu"),
                (Weekday::Fri, "Fri"),
                (Weekday::Sat, "Sat"),
                (Weekday::Sun, "Sun"),
            ] {
                if ui
                    .selectable_label(state.selected_rotation_day == wd, name)
                    .clicked()
                {
                    state.selected_rotation_day = wd;
                }
            }
            ui.separator();
            let report = RotationService::analyze_coverage(
                &state.settings.rotation_blocks,
                state.selected_rotation_day,
            );
            let col = if report.coverage_percent >= 99.9 {
                LIVE_GREEN_GLOW
            } else {
                WARNING_AMBER
            };
            ui.label(RichText::new(report.summary_text).size(11.5).color(col));
        });

        ui.add_space(6.0);

        if let Some(clicked_id) = rotation_timeline_widget(
            ui,
            &state.settings.rotation_blocks,
            state.selected_rotation_day,
            state.selected_rotation_block_id.as_deref(),
        ) {
            state.selected_rotation_block_id = Some(clicked_id);
        }

        ui.add_space(8.0);

        let ps_counts = state.playset_track_counts();
        let mut delete_idx: Option<usize> = None;

        ui.columns(2, |cols| {
            // Left: Block list
            cols[0].label(RichText::new("DAYPART BLOCKS").size(11.0).strong().color(TEXT_MUTED));
            for (idx, blk) in state.settings.rotation_blocks.iter().enumerate() {
                let selected = state.selected_rotation_block_id.as_deref() == Some(blk.id.as_str());
                let matches = RotationService::count_matching_tracks(
                    blk,
                    &state.library,
                    Some(&ps_counts),
                );
                let ps_name = blk
                    .playset_id
                    .and_then(|pid| state.playsets.iter().find(|p| p.id == pid))
                    .map(|p| p.name.as_str());
                let row_text = format!(
                    "{} [{}] • {} • {} ({} tracks)",
                    blk.name,
                    blk.time_range_display(),
                    blk.days_summary(),
                    blk.source_summary(ps_name),
                    matches
                );
                cols[0].horizontal(|ui| {
                    let dot_col = parse_hex_color(&blk.color_hex, PRIMARY);
                    let (dot_r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot_r.center(), 4.5, dot_col);
                    if ui.selectable_label(selected, row_text).clicked() {
                        state.selected_rotation_block_id = Some(blk.id.clone());
                    }
                    if icon_button(
                        ui,
                        IconKind::Close,
                        vec2(22.0, 20.0),
                        "Delete rotation block",
                        BG_CARD,
                        DANGER_RED_SOFT,
                        TEXT_MUTED,
                    )
                    .clicked()
                    {
                        delete_idx = Some(idx);
                    }
                });
            }

            // Right: Selected block editor
            cols[1].label(RichText::new("BLOCK INSPECTOR").size(11.0).strong().color(ACCENT_CYAN));
            if let Some(sel_id) = state.selected_rotation_block_id.clone() {
                if let Some(blk) = state
                    .settings
                    .rotation_blocks
                    .iter_mut()
                    .find(|b| b.id == sel_id)
                {
                    cols[1].horizontal(|ui| {
                        ui.checkbox(&mut blk.enabled, "Enabled");
                        ui.label("Name:");
                        ui.text_edit_singleline(&mut blk.name);
                    });
                    cols[1].horizontal(|ui| {
                        ui.label("Start (HH:MM):");
                        ui.add(egui::TextEdit::singleline(&mut blk.start_time).desired_width(64.0));
                        ui.label("End:");
                        ui.add(egui::TextEdit::singleline(&mut blk.end_time).desired_width(64.0));
                        ui.label("Priority:");
                        ui.add(egui::DragValue::new(&mut blk.priority).range(1..=100));
                    });

                    cols[1].horizontal(|ui| {
                        ui.label("Days:");
                        for (label, flag) in [
                            ("Mo", RotationDayMask::MONDAY),
                            ("Tu", RotationDayMask::TUESDAY),
                            ("We", RotationDayMask::WEDNESDAY),
                            ("Th", RotationDayMask::THURSDAY),
                            ("Fr", RotationDayMask::FRIDAY),
                            ("Sa", RotationDayMask::SATURDAY),
                            ("Su", RotationDayMask::SUNDAY),
                        ] {
                            let mut on = blk.days_mask.contains(flag);
                            if ui.selectable_label(on, label).clicked() {
                                on = !on;
                                blk.days_mask.set(flag, on);
                            }
                        }
                    });

                    cols[1].horizontal(|ui| {
                        ui.label("Source:");
                        egui::ComboBox::from_id_salt("rot_src_kind")
                            .selected_text(blk.source_kind.display_name())
                            .show_ui(ui, |ui| {
                                for k in RotationSourceKind::ALL {
                                    ui.selectable_value(&mut blk.source_kind, k, k.display_name());
                                }
                            });
                    });

                    match blk.source_kind {
                        RotationSourceKind::Tag | RotationSourceKind::Category => {
                            cols[1].horizontal(|ui| {
                                ui.label("Value:");
                                ui.text_edit_singleline(&mut blk.source_value);
                            });
                        }
                        RotationSourceKind::Playset => {
                            let current_label = blk
                                .playset_id
                                .and_then(|pid| state.playsets.iter().find(|p| p.id == pid))
                                .map(|p| p.name.clone())
                                .unwrap_or_else(|| "(Select Playset)".to_string());
                            cols[1].horizontal(|ui| {
                                ui.label("Playset:");
                                egui::ComboBox::from_id_salt("rot_ps_pick")
                                    .selected_text(current_label)
                                    .show_ui(ui, |ui| {
                                        for ps in &state.playsets {
                                            ui.selectable_value(
                                                &mut blk.playset_id,
                                                Some(ps.id),
                                                &ps.name,
                                            );
                                        }
                                    });
                            });
                        }
                        RotationSourceKind::AllMusic => {}
                    }

                    cols[1].horizontal(|ui| {
                        ui.label("Color:");
                        for hex in ["#0284C7", "#10B981", "#F59E0B", "#8B5CF6", "#EC4899", "#06B6D4"] {
                            let c = parse_hex_color(hex, PRIMARY);
                            let btn = egui::Button::new("  ").fill(c);
                            if ui.add(btn).clicked() {
                                blk.color_hex = hex.to_string();
                            }
                        }
                    });
                }
            } else {
                cols[1].label(RichText::new("Click a block on the timeline or list to edit.").color(TEXT_MUTED));
            }
        });

        if let Some(i) = delete_idx {
            state.settings.rotation_blocks.remove(i);
            state.save_settings();
        }
    });
}

fn render_scheduled_events(ui: &mut Ui, state: &mut StudioState) {
    card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("SCHEDULED EVENTS & TIMED BREAKS")
                    .size(13.5)
                    .strong()
                    .color(PRIMARY_GLOW),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_text_button(
                    ui,
                    IconKind::Plus,
                    "Add Scheduled Event",
                    BG_CARD,
                    BORDER_MEDIUM,
                    TEXT_PRIMARY,
                    PRIMARY_GLOW,
                )
                .clicked()
                {
                    let mut ev = ScheduleItem {
                        title: "New Broadcast Event".into(),
                        scheduled_at: Local::now().naive_local(),
                        event_type: ScheduleEventType::Commercial,
                        repeat_mode: ScheduleRepeatMode::Daily,
                        enabled: true,
                        ..Default::default()
                    };
                    if state.db.upsert_schedule(&mut ev).is_ok() {
                        state.selected_schedule_id = Some(ev.id);
                        state.schedules.push(ev);
                    }
                }
            });
        });

        ui.separator();

        let mut delete_id = None;
        for ev in &state.schedules {
            let sel = state.selected_schedule_id == Some(ev.id);
            ui.horizontal(|ui| {
                let (dot_r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
                if ev.enabled {
                    ui.painter().circle_filled(dot_r.center(), 4.5, LIVE_GREEN_GLOW);
                } else {
                    ui.painter().circle_stroke(dot_r.center(), 4.0, egui::Stroke::new(1.2_f32, TEXT_MUTED));
                }
                let txt = format!(
                    "{}  |  {:?}  |  {} ({:?})  |  {}",
                    ev.title,
                    ev.event_type,
                    ev.scheduled_at.format("%Y-%m-%d %H:%M"),
                    ev.repeat_mode,
                    ev.source_summary()
                );
                if ui.selectable_label(sel, txt).clicked() {
                    state.selected_schedule_id = Some(ev.id);
                }
                if icon_button(
                    ui,
                    IconKind::Close,
                    vec2(22.0, 20.0),
                    "Delete scheduled event",
                    BG_CARD,
                    DANGER_RED_SOFT,
                    TEXT_MUTED,
                )
                .clicked()
                {
                    delete_id = Some(ev.id);
                }
            });
        }

        if let Some(id) = delete_id {
            let _ = state.db.delete_schedule(id);
            state.schedules.retain(|s| s.id != id);
        }

        if let Some(sel_id) = state.selected_schedule_id {
            if let Some(idx) = state.schedules.iter().position(|s| s.id == sel_id) {
                ui.separator();
                let mut save = false;
                {
                    let ev = &mut state.schedules[idx];
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut ev.enabled, "Enabled");
                        ui.label("Title:");
                        ui.text_edit_singleline(&mut ev.title);
                        egui::ComboBox::from_id_salt("sched_ev_type")
                            .selected_text(format!("{:?}", ev.event_type))
                            .show_ui(ui, |ui| {
                                for t in [
                                    ScheduleEventType::Sweep,
                                    ScheduleEventType::StationId,
                                    ScheduleEventType::Commercial,
                                    ScheduleEventType::Playlist,
                                    ScheduleEventType::VoiceTrack,
                                    ScheduleEventType::Playset,
                                ] {
                                    ui.selectable_value(&mut ev.event_type, t, format!("{t:?}"));
                                }
                            });
                        egui::ComboBox::from_id_salt("sched_rep_mode")
                            .selected_text(format!("{:?}", ev.repeat_mode))
                            .show_ui(ui, |ui| {
                                for m in [
                                    ScheduleRepeatMode::None,
                                    ScheduleRepeatMode::Daily,
                                    ScheduleRepeatMode::Weekly,
                                    ScheduleRepeatMode::Interval,
                                ] {
                                    ui.selectable_value(&mut ev.repeat_mode, m, format!("{m:?}"));
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Audio File:");
                        ui.text_edit_singleline(&mut ev.file_path);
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
                            if let Some(p) = rfd::FileDialog::new().pick_file() {
                                ev.file_path = p.display().to_string();
                            }
                        }
                        if icon_text_button(
                            ui,
                            IconKind::Save,
                            "Save Event",
                            PRIMARY,
                            PRIMARY_GLOW,
                            Color32::WHITE,
                            Color32::WHITE,
                        )
                        .clicked()
                        {
                            save = true;
                        }
                    });
                }
                if save {
                    let mut clone = state.schedules[idx].clone();
                    let _ = state.db.upsert_schedule(&mut clone);
                    state.status_banner = format!("Saved scheduled event '{}'.", clone.title);
                }
            }
        }
    });
}
