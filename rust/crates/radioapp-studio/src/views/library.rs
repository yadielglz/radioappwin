use egui::{Color32, Margin, RichText, Ui, vec2};
use radioapp_core::models::{Playset, PlaysetKind};
use radioapp_core::services::PlaysetService;
use std::path::PathBuf;

use crate::state::StudioState;
use crate::theme::*;
use crate::widgets::{icon_button, icon_nav_button, icon_text_button, IconKind};

pub fn render_library_view(ui: &mut Ui, state: &mut StudioState) {
    egui::SidePanel::left("playsets_sidebar")
        .resizable(true)
        .default_width(290.0)
        .min_width(240.0)
        .frame(egui::Frame::new().fill(BG_APP).inner_margin(Margin::same(10)))
        .show_inside(ui, |ui| {
            render_playsets_panel(ui, state);
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG_APP).inner_margin(Margin::same(10)))
        .show_inside(ui, |ui| {
            render_library_table_panel(ui, state);
        });
}

fn render_playsets_panel(ui: &mut Ui, state: &mut StudioState) {
    card_frame().show(ui, |ui| {
        ui.label(RichText::new("PLAYSETS & SMART SETS").size(13.0).strong().color(PRIMARY_GLOW));
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut state.new_playset_name)
                .on_hover_text("New playset name");
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut state.new_playset_smart, "Smart Rule");
            if icon_text_button(
                ui,
                IconKind::Plus,
                "Create",
                PRIMARY,
                PRIMARY_GLOW,
                Color32::WHITE,
                Color32::WHITE,
            )
            .clicked()
                && !state.new_playset_name.trim().is_empty()
            {
                let mut ps = Playset {
                    name: state.new_playset_name.trim().to_string(),
                    kind: if state.new_playset_smart {
                        PlaysetKind::SmartRule
                    } else {
                        PlaysetKind::Manual
                    },
                    ..Default::default()
                };
                if state.playset_service.save_playset(&mut ps).is_ok() {
                    state.new_playset_name.clear();
                    state.selected_playset_id = Some(ps.id);
                    state.reload_playsets();
                }
            }
        });

        ui.separator();

        let mut enqueue_ps: Option<Playset> = None;
        let mut delete_ps_id: Option<i32> = None;

        egui::ScrollArea::vertical()
            .max_height(260.0)
            .show(ui, |ui| {
                let all_sel = state.selected_playset_id.is_none();
                if icon_nav_button(
                    ui,
                    IconKind::Library,
                    &format!("All Library ({} tracks)", state.library.len()),
                    all_sel,
                )
                .clicked()
                {
                    state.selected_playset_id = None;
                }
                for ps in &state.playsets {
                    let selected = state.selected_playset_id == Some(ps.id);
                    ui.horizontal(|ui| {
                        let label = format!("[{}] {} ({})", ps.kind_label(), ps.name, ps.summary_text());
                        if ui.selectable_label(selected, label).clicked() {
                            state.selected_playset_id = Some(ps.id);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(
                                ui,
                                IconKind::Close,
                                vec2(22.0, 20.0),
                                "Delete playset",
                                BG_CARD,
                                DANGER_RED_SOFT,
                                TEXT_MUTED,
                            )
                            .clicked()
                            {
                                delete_ps_id = Some(ps.id);
                            }
                            if ui.small_button("+Q").on_hover_text("Enqueue entire playset").clicked() {
                                enqueue_ps = Some(ps.clone());
                            }
                        });
                    });
                }
            });

        if let Some(ps) = enqueue_ps {
            let tracks = state
                .playset_service
                .resolve_playset_tracks(&ps, &state.library, false);
            for t in tracks {
                state.enqueue_item(t, false, &format!("Set: {}", ps.name));
            }
            state.status_banner = format!("Enqueued playset '{}'.", ps.name);
        }
        if let Some(id) = delete_ps_id {
            let _ = state.playset_service.delete_playset(id);
            if state.selected_playset_id == Some(id) {
                state.selected_playset_id = None;
            }
            state.reload_playsets();
        }

        // Smart Rule Editor when a Smart Playset is selected
        if let Some(sel_id) = state.selected_playset_id {
            if let Some(ps_idx) = state.playsets.iter().position(|p| p.id == sel_id) {
                if state.playsets[ps_idx].kind == PlaysetKind::SmartRule {
                    ui.separator();
                    ui.label(RichText::new("SMART PLAYSET RULE").size(11.0).strong().color(ACCENT_CYAN));
                    let mut rule = state.playsets[ps_idx].parse_rule();
                    let mut changed = false;
                    changed |= ui.horizontal(|ui| {
                        ui.label("Category:");
                        ui.text_edit_singleline(&mut rule.category_filter).changed()
                    }).inner;
                    changed |= ui.horizontal(|ui| {
                        ui.label("Req Tags:");
                        ui.text_edit_singleline(&mut rule.required_tags).changed()
                    }).inner;
                    changed |= ui.horizontal(|ui| {
                        ui.label("Any Tags:");
                        ui.text_edit_singleline(&mut rule.any_tags).changed()
                    }).inner;
                    changed |= ui.horizontal(|ui| {
                        ui.label("Folder:");
                        ui.text_edit_singleline(&mut rule.folder_contains).changed()
                    }).inner;
                    if changed {
                        let mut ps = state.playsets[ps_idx].clone();
                        ps.set_rule(&rule);
                        let _ = state.playset_service.save_playset(&mut ps);
                        state.reload_playsets();
                    }
                } else {
                    ui.separator();
                    if icon_text_button(
                        ui,
                        IconKind::Export,
                        "Export Playset (.m3u8)",
                        BG_CARD,
                        BORDER_MEDIUM,
                        TEXT_PRIMARY,
                        ACCENT_CYAN,
                    )
                    .clicked()
                    {
                        let ps = state.playsets[ps_idx].clone();
                        if let Some(target) = rfd::FileDialog::new()
                            .set_file_name(format!("{}.m3u8", ps.name))
                            .save_file()
                        {
                            let tracks = state
                                .playset_service
                                .resolve_playset_tracks(&ps, &state.library, false);
                            let _ = PlaysetService::export_m3u8(&target, &ps.name, &tracks);
                            state.status_banner = format!("Exported '{}'.", target.display());
                        }
                    }
                }
            }
        }
    });
}

fn render_library_table_panel(ui: &mut Ui, state: &mut StudioState) {
    card_frame().show(ui, |ui| {
        // Top Toolbar: Import Files, Import Folder, Import Playlist, Analyze All, Search & Category filter
        ui.horizontal_wrapped(|ui| {
            if icon_text_button(
                ui,
                IconKind::Plus,
                "Import Files",
                BG_CARD,
                BORDER_MEDIUM,
                TEXT_PRIMARY,
                PRIMARY_GLOW,
            )
            .clicked()
            {
                if let Some(files) = rfd::FileDialog::new()
                    .add_filter("Audio Files", &["mp3", "wav", "flac", "m4a", "aac", "ogg"])
                    .pick_files()
                {
                    let cat = if state.library_category_filter == "All" {
                        "Music".to_string()
                    } else {
                        state.library_category_filter.clone()
                    };
                    state.import_files(files, &cat, "");
                }
            }
            if icon_text_button(
                ui,
                IconKind::Folder,
                "Import Folder",
                BG_CARD,
                BORDER_MEDIUM,
                TEXT_PRIMARY,
                WARNING_AMBER,
            )
            .clicked()
            {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    let cat = if state.library_category_filter == "All" {
                        "Music".to_string()
                    } else {
                        state.library_category_filter.clone()
                    };
                    state.import_folder(&folder, &cat, "");
                }
            }
            if icon_text_button(
                ui,
                IconKind::Playlist,
                "Import Playlist",
                BG_CARD,
                BORDER_MEDIUM,
                TEXT_PRIMARY,
                ACCENT_CYAN,
            )
            .clicked()
            {
                if let Some(pl) = rfd::FileDialog::new()
                    .add_filter("Playlists", &["m3u8", "m3u", "pls", "json"])
                    .pick_file()
                {
                    let paths: Vec<PathBuf> = PlaysetService::parse_playlist_file(&pl)
                        .into_iter()
                        .map(PathBuf::from)
                        .collect();
                    state.import_files(paths, "Music", "");
                }
            }
            if icon_text_button(
                ui,
                IconKind::Bolt,
                "Analyze Unanalyzed",
                BG_CARD,
                BORDER_MEDIUM,
                TEXT_PRIMARY,
                LIVE_GREEN_GLOW,
            )
            .clicked()
            {
                let targets: Vec<(i32, String)> = state
                    .library
                    .iter()
                    .filter(|i| !i.is_analyzed())
                    .map(|i| (i.id, i.file_path.clone()))
                    .collect();
                state.analyze_tracks_async(targets);
            }
            if icon_text_button(
                ui,
                IconKind::Stop,
                "Stop PFL",
                BG_CARD,
                BORDER_MEDIUM,
                TEXT_PRIMARY,
                DANGER_RED,
            )
            .clicked()
            {
                state.engine.stop_pfl();
            }

            ui.separator();
            ui.label("Search:");
            ui.add(egui::TextEdit::singleline(&mut state.library_search).desired_width(180.0));

            egui::ComboBox::from_id_salt("lib_cat_filter")
                .selected_text(&state.library_category_filter)
                .show_ui(ui, |ui| {
                    for cat in ["All", "Music", "Sweeper", "StationId", "Commercial", "VoiceTrack"] {
                        ui.selectable_value(
                            &mut state.library_category_filter,
                            cat.to_string(),
                            cat,
                        );
                    }
                });
        });

        ui.separator();

        // Filter visible tracks
        let base_tracks = if let Some(pid) = state.selected_playset_id {
            state
                .playsets
                .iter()
                .find(|p| p.id == pid)
                .map(|ps| {
                    state
                        .playset_service
                        .resolve_playset_tracks(ps, &state.library, false)
                })
                .unwrap_or_default()
        } else {
            state.library.clone()
        };

        let search = state.library_search.trim().to_ascii_lowercase();
        let cat_filter = state.library_category_filter.clone();
        let filtered: Vec<_> = base_tracks
            .into_iter()
            .filter(|i| {
                if cat_filter != "All" && !i.category.eq_ignore_ascii_case(&cat_filter) {
                    return false;
                }
                if !search.is_empty() {
                    let hay = format!("{} {} {} {}", i.title, i.artist, i.album, i.tags)
                        .to_ascii_lowercase();
                    if !hay.contains(&search) {
                        return false;
                    }
                }
                true
            })
            .collect();

        ui.label(
            RichText::new(format!("Showing {} track(s)", filtered.len()))
                .size(11.0)
                .color(TEXT_MUTED),
        );

        let mut to_enqueue = None;
        let mut to_play = None;
        let mut to_pfl = None;
        let mut to_delete_id = None;
        let mut to_add_to_ps: Option<(i32, i32)> = None;

        egui::ScrollArea::vertical()
            .max_height((ui.available_height() - 135.0).max(160.0))
            .show(ui, |ui| {
                egui::Grid::new("library_grid")
                    .striped(true)
                    .spacing([10.0, 4.0])
                    .show(ui, |ui| {
                        for hdr in ["Title", "Artist", "Category", "Tags", "Dur", "BPM", "LUFS", "Actions"] {
                            ui.label(RichText::new(hdr).strong().color(PRIMARY_GLOW));
                        }
                        ui.end_row();

                        for item in &filtered {
                            let is_sel = state.selected_library_id == Some(item.id);
                            if ui.selectable_label(is_sel, &item.title).clicked() {
                                state.selected_library_id = Some(item.id);
                            }
                            ui.label(&item.artist);
                            ui.label(&item.category);
                            ui.label(RichText::new(&item.tags).color(TEXT_MUTED));
                            ui.label(RichText::new(item.duration_text()).monospace());
                            ui.label(RichText::new(item.bpm_text()).monospace());
                            ui.label(RichText::new(item.loudness_text()).monospace());
                            ui.horizontal(|ui| {
                                if icon_button(
                                    ui,
                                    IconKind::Play,
                                    vec2(24.0, 20.0),
                                    "Load & Play Now",
                                    BG_CARD,
                                    LIVE_GREEN_SOFT,
                                    LIVE_GREEN_GLOW,
                                )
                                .clicked()
                                {
                                    to_play = Some(item.clone());
                                }
                                if ui.small_button("+Q").on_hover_text("Add to Playout Queue").clicked() {
                                    to_enqueue = Some(item.clone());
                                }
                                if icon_button(
                                    ui,
                                    IconKind::Headphones,
                                    vec2(24.0, 20.0),
                                    "PFL Audition",
                                    BG_CARD,
                                    BG_CARD_HOVER,
                                    ACCENT_CYAN,
                                )
                                .clicked()
                                {
                                    to_pfl = Some(item.file_path.clone());
                                }
                                if let Some(pid) = state.selected_playset_id {
                                    if state
                                        .playsets
                                        .iter()
                                        .any(|p| p.id == pid && p.kind == PlaysetKind::Manual)
                                        && ui.small_button("+Set").clicked()
                                    {
                                        to_add_to_ps = Some((pid, item.id));
                                    }
                                }
                                if icon_button(
                                    ui,
                                    IconKind::Trash,
                                    vec2(24.0, 20.0),
                                    "Remove from library",
                                    BG_CARD,
                                    DANGER_RED_SOFT,
                                    TEXT_MUTED,
                                )
                                .clicked()
                                {
                                    to_delete_id = Some(item.id);
                                }
                            });
                            ui.end_row();
                        }
                    });
            });

        if let Some(item) = to_play {
            state.load_and_play_item(item);
        }
        if let Some(item) = to_enqueue {
            state.enqueue_item(item, false, "Library");
        }
        if let Some(path) = to_pfl {
            if let Err(e) = state.engine.audition_pfl(&path) {
                state.status_banner = e;
            }
        }
        if let Some((pid, item_id)) = to_add_to_ps {
            let _ = state.playset_service.add_tracks_to_playset(pid, &[item_id]);
            state.reload_playsets();
        }
        if let Some(id) = to_delete_id {
            let _ = state.db.delete_library_item(id);
            state.library.retain(|i| i.id != id);
            state.refresh_imaging_diagnostics();
        }

        // Selected Track Inline Metadata & Cue Editor
        if let Some(sel_id) = state.selected_library_id {
            if let Some(idx) = state.library.iter().position(|i| i.id == sel_id) {
                ui.separator();
                ui.label(
                    RichText::new("SELECTED TRACK METADATA & CUE EDITOR")
                        .size(11.0)
                        .strong()
                        .color(ACCENT_CYAN),
                );
                let mut save_clicked = false;
                let mut analyze_clicked = false;
                {
                    let item = &mut state.library[idx];
                    ui.horizontal(|ui| {
                        ui.label("Title:");
                        ui.text_edit_singleline(&mut item.title);
                        ui.label("Artist:");
                        ui.text_edit_singleline(&mut item.artist);
                        ui.label("Category:");
                        ui.add(egui::TextEdit::singleline(&mut item.category).desired_width(90.0));
                        ui.label("Tags:");
                        ui.text_edit_singleline(&mut item.tags);
                    });
                    ui.horizontal(|ui| {
                        let mut intro_s = item.intro_cue_ms.unwrap_or(0) as f64 / 1000.0;
                        if ui.add(egui::DragValue::new(&mut intro_s).speed(0.1).prefix("Intro: ").suffix("s")).changed() {
                            item.intro_cue_ms = if intro_s > 0.05 { Some((intro_s * 1000.0) as i32) } else { None };
                        }
                        let mut outro_s = item.outro_cue_ms.unwrap_or(0) as f64 / 1000.0;
                        if ui.add(egui::DragValue::new(&mut outro_s).speed(0.1).prefix("Outro: ").suffix("s")).changed() {
                            item.outro_cue_ms = if outro_s > 0.05 { Some((outro_s * 1000.0) as i32) } else { None };
                        }
                        if icon_text_button(
                            ui,
                            IconKind::Save,
                            "Save Track",
                            PRIMARY,
                            PRIMARY_GLOW,
                            Color32::WHITE,
                            Color32::WHITE,
                        )
                        .clicked()
                        {
                            save_clicked = true;
                        }
                        if icon_text_button(
                            ui,
                            IconKind::Bolt,
                            "Re-Analyze",
                            BG_CARD,
                            BORDER_MEDIUM,
                            TEXT_PRIMARY,
                            LIVE_GREEN_GLOW,
                        )
                        .clicked()
                        {
                            analyze_clicked = true;
                        }
                    });
                }
                if save_clicked {
                    let mut clone = state.library[idx].clone();
                    let _ = state.db.upsert_library_item(&mut clone);
                    state.refresh_imaging_diagnostics();
                    state.status_banner = format!("Saved '{}'.", clone.title);
                }
                if analyze_clicked {
                    let item = &state.library[idx];
                    state.analyze_tracks_async(vec![(item.id, item.file_path.clone())]);
                }
            }
        }
    });
}
