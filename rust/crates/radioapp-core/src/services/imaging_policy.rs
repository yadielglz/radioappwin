use chrono::{DateTime, Duration as ChronoDuration, NaiveDateTime, Timelike, Utc};
use std::time::Duration;

use crate::models::{
    AppSettings, CuePoolDiagnostics, LibraryItem, StationIdActionKind, StationIdDecision,
    StationIdEnforcementMode, SweeperPlaybackMode,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedSweeperSlot {
    pub insert_before_index: usize,
    pub sweeper_pool_index: usize,
    pub is_overlay: bool,
}

pub struct ImagingPolicyService;

impl ImagingPolicyService {
    pub fn parse_category_list(csv: &str, defaults: &[&str]) -> Vec<String> {
        if csv.trim().is_empty() {
            return defaults.iter().map(|s| (*s).to_string()).collect();
        }
        let parts: Vec<String> = csv
            .split([',', ';', '|'])
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .collect();
        if parts.is_empty() {
            defaults.iter().map(|s| (*s).to_string()).collect()
        } else {
            parts
        }
    }

    pub fn matches_folder_or_category(
        item: &LibraryItem,
        folder_path: &str,
        categories: &[String],
    ) -> bool {
        if !folder_path.trim().is_empty() {
            let norm_folder = normalize_folder(folder_path);
            let norm_item = normalize_path_separators(&item.file_path);
            if !norm_folder.is_empty()
                && norm_item
                    .to_ascii_lowercase()
                    .starts_with(&norm_folder.to_ascii_lowercase())
            {
                return true;
            }
        }
        let cat = item.category.trim();
        if !cat.is_empty() && categories.iter().any(|c| c.eq_ignore_ascii_case(cat)) {
            return true;
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_cue_pool(
        library: &[LibraryItem],
        folder_path: &str,
        category_csv: &str,
        min_seconds: f64,
        max_seconds: f64,
        is_station_id: bool,
        exclude_folder_path: Option<&str>,
        exclude_category_csv: Option<&str>,
    ) -> CuePoolDiagnostics {
        let min_sec = min_seconds.clamp(0.2, 120.0);
        let max_sec = max_seconds.max(min_sec).clamp(min_sec, 180.0);
        let categories = if is_station_id {
            Self::parse_category_list(category_csv, &["StationId", "Station ID", "ID"])
        } else {
            Self::parse_category_list(category_csv, &["Sweeper", "Sweep", "Jingle"])
        };

        let excl_folder = exclude_folder_path.unwrap_or("").trim();
        let has_exclude_folder = !excl_folder.is_empty()
            && !normalize_folder(excl_folder).eq_ignore_ascii_case(&normalize_folder(folder_path));
        let exclude_cats = exclude_category_csv
            .filter(|s| !s.trim().is_empty())
            .map(|s| Self::parse_category_list(s, &[]))
            .unwrap_or_default();

        let mut eligible = Vec::new();
        let mut total_matches = 0usize;
        let mut too_short = 0usize;
        let mut too_long = 0usize;
        let mut missing = 0usize;

        for item in library {
            if !Self::matches_folder_or_category(item, folder_path, &categories) {
                continue;
            }
            if !is_station_id
                && (item.is_station_id_cue()
                    || (has_exclude_folder
                        && Self::matches_folder_or_category(item, excl_folder, &[]))
                    || (!exclude_cats.is_empty()
                        && Self::matches_folder_or_category(item, "", &exclude_cats)))
            {
                continue;
            }
            if is_station_id
                && (item.is_sweeper_cue()
                    || (has_exclude_folder
                        && Self::matches_folder_or_category(item, excl_folder, &[])))
            {
                continue;
            }

            total_matches += 1;
            if !item.file_exists_cached {
                missing += 1;
                continue;
            }

            let dur = item.duration_seconds();
            if dur > 0.0 && dur < min_sec {
                too_short += 1;
                continue;
            }
            if dur > max_sec {
                too_long += 1;
                continue;
            }
            eligible.push(item.clone());
        }

        let label = if is_station_id { "Station ID" } else { "Sweeper" };
        let summary_text = if total_matches == 0 {
            if folder_path.trim().is_empty() {
                format!(
                    "0 {label}s in library (pick a folder or tag tracks as '{}').",
                    categories.first().map(|s| s.as_str()).unwrap_or(label)
                )
            } else {
                format!("0 {label}s indexed in library (will scan folder on demand).")
            }
        } else if eligible.is_empty() {
            format!(
                "0 / {total_matches} {label}s pass {min_sec:.1}s–{max_sec:.1}s threshold ({too_short} too short, {too_long} too long, {missing} missing)."
            )
        } else {
            let filtered = if too_short + too_long + missing > 0 {
                let miss_str = if missing > 0 {
                    format!(", {missing} missing")
                } else {
                    String::new()
                };
                format!(" • filtered: {too_short} short, {too_long} long{miss_str}")
            } else {
                " • all files healthy".to_string()
            };
            format!(
                "{} {label}(s) ready ({min_sec:.1}s–{max_sec:.1}s){filtered}",
                eligible.len()
            )
        };

        CuePoolDiagnostics {
            eligible,
            total_folder_or_category_matches: total_matches,
            too_short_count: too_short,
            too_long_count: too_long,
            missing_file_count: missing,
            min_seconds: min_sec,
            max_seconds: max_sec,
            summary_text,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn should_trigger_sweeper(
        songs_since_last_sweeper: i32,
        target_song_interval: i32,
        utc_now: DateTime<Utc>,
        last_sweeper_played_utc: Option<DateTime<Utc>>,
        settings: &AppSettings,
        current_item: Option<&LibraryItem>,
        next_queued_item: Option<&LibraryItem>,
        station_id_due_soon: bool,
    ) -> bool {
        if !settings.sweepers_enabled {
            return false;
        }
        let max_songs = settings.sweeper_max_songs.max(1);
        let effective_target = target_song_interval.clamp(1, max_songs);
        if songs_since_last_sweeper < effective_target {
            return false;
        }
        if settings.sweeper_min_cooldown_minutes > 0.0 {
            if let Some(last) = last_sweeper_played_utc {
                let elapsed_min = (utc_now - last).num_milliseconds() as f64 / 60_000.0;
                if elapsed_min < settings.sweeper_min_cooldown_minutes {
                    return false;
                }
            }
        }
        if settings.sweeper_avoid_adjacent_imaging {
            if Self::is_imaging_or_commercial(current_item, settings) {
                return false;
            }
            if Self::is_imaging_or_commercial(next_queued_item, settings) {
                return false;
            }
            if station_id_due_soon {
                return false;
            }
        }
        true
    }

    /// Walks the entire upcoming playout queue and plans every projected sweeper slot across
    /// the hour set, strictly enforcing `sweeper_min_songs..=sweeper_max_songs`,
    /// `sweeper_min_cooldown_minutes`, `sweeper_avoid_adjacent_imaging`, and non-repeating
    /// rotation across the eligible sweeper pool.
    #[allow(clippy::too_many_arguments)]
    pub fn plan_projected_sweeper_slots(
        base_queue: &[LibraryItem],
        is_projected_station_id: &[bool],
        eligible_sweepers: &[LibraryItem],
        now_local: NaiveDateTime,
        current_remaining: Duration,
        current_item: Option<&LibraryItem>,
        songs_since_last_sweeper: i32,
        initial_target_interval: i32,
        last_sweeper_played_local: Option<NaiveDateTime>,
        pool_start_cursor: usize,
        settings: &AppSettings,
    ) -> Vec<ProjectedSweeperSlot> {
        if !settings.sweepers_enabled || eligible_sweepers.is_empty() || base_queue.is_empty() {
            return Vec::new();
        }

        let max_songs = settings.sweeper_max_songs.max(1);
        let min_songs = settings.sweeper_min_songs.clamp(1, max_songs);
        let mut target_interval = initial_target_interval.clamp(min_songs, max_songs);

        let mut cursor = now_local + ChronoDuration::milliseconds(current_remaining.as_millis() as i64);
        let mut songs_since = songs_since_last_sweeper.max(0);
        let mut last_swp = last_sweeper_played_local;
        let mut prev_is_imaging = Self::is_imaging_or_commercial(current_item, settings);
        let mut pool_cursor = pool_start_cursor % eligible_sweepers.len();
        let mut slot_counter = 0usize;
        let mut slots = Vec::new();

        for (idx, item) in base_queue.iter().enumerate() {
            let item_is_id = is_projected_station_id.get(idx).copied().unwrap_or(false)
                || Self::resolve_effective_category(item, Some(settings))
                    .eq_ignore_ascii_case("StationId");
            let item_is_imaging = item_is_id || Self::is_imaging_or_commercial(Some(item), settings);

            let songs_ok = songs_since >= target_interval;
            let cooldown_ok = if settings.sweeper_min_cooldown_minutes <= 0.0 {
                true
            } else if let Some(last) = last_swp {
                (cursor - last).num_milliseconds() as f64 / 60_000.0
                    >= settings.sweeper_min_cooldown_minutes
            } else {
                true
            };
            let adjacent_ok =
                !settings.sweeper_avoid_adjacent_imaging || (!prev_is_imaging && !item_is_imaging);

            if songs_ok && cooldown_ok && adjacent_ok {
                let swp_idx = pool_cursor % eligible_sweepers.len();
                pool_cursor = (pool_cursor + 1) % eligible_sweepers.len();
                let swp = &eligible_sweepers[swp_idx];
                let is_ovl = Self::should_play_sweeper_as_overlay(swp, Some(item), settings);

                slots.push(ProjectedSweeperSlot {
                    insert_before_index: idx,
                    sweeper_pool_index: swp_idx,
                    is_overlay: is_ovl,
                });

                if !is_ovl && swp.duration_ms > 0 {
                    cursor += ChronoDuration::milliseconds(swp.duration_ms as i64);
                }
                last_swp = Some(cursor);
                songs_since = 0;
                prev_is_imaging = true;
                slot_counter += 1;
                target_interval = if max_songs > min_songs {
                    min_songs + ((slot_counter as i32) % (max_songs - min_songs + 1))
                } else {
                    min_songs
                };
            }

            let dur_ms = if item.duration_ms > 0 {
                item.duration_ms as i64
            } else {
                180_000
            };
            cursor += ChronoDuration::milliseconds(dur_ms);

            if item_is_imaging {
                prev_is_imaging = true;
                let cat = Self::resolve_effective_category(item, Some(settings));
                if cat.eq_ignore_ascii_case("Sweeper") {
                    songs_since = 0;
                    last_swp = Some(cursor);
                } else if item_is_id {
                    songs_since = 0;
                }
            } else if crate::services::RotationService::is_music_candidate(item, Some(settings)) {
                songs_since += 1;
                prev_is_imaging = false;
            }
        }

        slots
    }

    pub fn should_play_sweeper_as_overlay(
        sweeper: &LibraryItem,
        incoming_track: Option<&LibraryItem>,
        settings: &AppSettings,
    ) -> bool {
        let Some(incoming) = incoming_track else {
            return false;
        };
        if Self::is_imaging_or_commercial(Some(incoming), settings) {
            return false;
        }
        match settings.sweeper_playback_mode {
            SweeperPlaybackMode::OverlayOverIntro => true,
            SweeperPlaybackMode::SmartAuto => {
                let sweeper_dur = sweeper.duration_seconds();
                let intro_cue = incoming.intro_cue_ms.unwrap_or(0) as f64 / 1000.0;
                intro_cue >= 3.0 && sweeper_dur > 0.0 && intro_cue >= sweeper_dur + 0.5
            }
            SweeperPlaybackMode::QueueBetweenTracks => false,
        }
    }

    /// Resolves which hourly Station ID bucket (`YYYY-MM-DD HH:00:00`) a play satisfies.
    pub fn resolve_station_id_hour_bucket(
        play_time_local: NaiveDateTime,
        settings: &AppSettings,
    ) -> NaiveDateTime {
        let target_min = settings.radio_id_minute.clamp(0, 59) as u32;
        let before_min = settings.radio_id_tolerance_before_minutes.clamp(0, 30) as i64;
        let after_min = settings.radio_id_tolerance_after_minutes.clamp(0, 30) as i64;

        let base_hour = play_time_local
            .date()
            .and_hms_opt(play_time_local.hour(), 0, 0)
            .unwrap();
        let candidates = [
            base_hour - ChronoDuration::hours(1) + ChronoDuration::minutes(target_min as i64),
            base_hour + ChronoDuration::minutes(target_min as i64),
            base_hour + ChronoDuration::hours(1) + ChronoDuration::minutes(target_min as i64),
        ];

        let mut matched_target: Option<NaiveDateTime> = None;
        let mut best_dist_sec = f64::MAX;
        for cand in candidates {
            let win_start = cand - ChronoDuration::minutes(before_min);
            let win_end = cand + ChronoDuration::minutes(after_min);
            if play_time_local >= win_start && play_time_local <= win_end {
                let dist = (play_time_local - cand).num_milliseconds().abs() as f64 / 1000.0;
                if dist < best_dist_sec {
                    best_dist_sec = dist;
                    matched_target = Some(cand);
                }
            }
        }

        let resolved = matched_target.unwrap_or_else(|| {
            *candidates
                .iter()
                .min_by(|a, b| {
                    let da = (play_time_local - **a).num_milliseconds().abs();
                    let db = (play_time_local - **b).num_milliseconds().abs();
                    da.cmp(&db)
                })
                .unwrap()
        });

        resolved.date().and_hms_opt(resolved.hour(), 0, 0).unwrap()
    }

    pub fn is_projected_time_within_station_id_window(
        projected_air_time_local: NaiveDateTime,
        decision: &StationIdDecision,
        settings: &AppSettings,
    ) -> bool {
        let before_min = settings.radio_id_tolerance_before_minutes.clamp(0, 30) as f64;
        let after_min = settings.radio_id_tolerance_after_minutes.clamp(0, 30) as f64;
        let max_allowance_sec = before_min.max(after_min) * 60.0 + 300.0;
        (projected_air_time_local >= decision.window_start_local
            && projected_air_time_local <= decision.window_end_local)
            || ((projected_air_time_local - decision.target_time_local)
                .num_milliseconds()
                .abs() as f64
                / 1000.0)
                <= max_allowance_sec
    }

    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_station_id<F>(
        local_now: NaiveDateTime,
        last_served_hour_bucket: Option<NaiveDateTime>,
        settings: &AppSettings,
        current_track_remaining: Duration,
        queue: &[LibraryItem],
        is_radio_id_predicate: F,
        is_currently_playing_station_id: bool,
        rotation_boundary_queue_index: Option<usize>,
    ) -> StationIdDecision
    where
        F: Fn(&LibraryItem) -> bool,
    {
        let target_min = settings.radio_id_minute.clamp(0, 59) as u32;
        let before_min = settings.radio_id_tolerance_before_minutes.clamp(0, 30) as i64;
        let after_min = settings.radio_id_tolerance_after_minutes.clamp(0, 30) as i64;

        let mut target = local_now
            .date()
            .and_hms_opt(local_now.hour(), target_min, 0)
            .unwrap();
        let mut win_start = target - ChronoDuration::minutes(before_min);
        let mut win_end = target + ChronoDuration::minutes(after_min);

        let mut current_bucket = target.date().and_hms_opt(target.hour(), 0, 0).unwrap();
        let mut already_served_current = last_served_hour_bucket
            .map(|b| b >= current_bucket)
            .unwrap_or(false);

        if already_served_current || local_now > win_end {
            target += ChronoDuration::hours(1);
            win_start = target - ChronoDuration::minutes(before_min);
            win_end = target + ChronoDuration::minutes(after_min);
            current_bucket = target.date().and_hms_opt(target.hour(), 0, 0).unwrap();
            already_served_current = last_served_hour_bucket
                .map(|b| b >= current_bucket)
                .unwrap_or(false);
        }

        let window_text = format!("{}–{}", win_start.format("%H:%M"), win_end.format("%H:%M"));
        if !settings.radio_ids_enabled {
            return StationIdDecision {
                action: StationIdActionKind::None,
                insert_index: -1,
                target_time_local: target,
                window_start_local: win_start,
                window_end_local: win_end,
                already_served_this_hour: already_served_current,
                status_summary: "Station IDs disabled".to_string(),
            };
        }

        if is_currently_playing_station_id {
            let next_display = if already_served_current {
                target + ChronoDuration::hours(1)
            } else {
                target
            };
            return StationIdDecision {
                action: StationIdActionKind::None,
                insert_index: -1,
                target_time_local: next_display,
                window_start_local: next_display - ChronoDuration::minutes(before_min),
                window_end_local: next_display + ChronoDuration::minutes(after_min),
                already_served_this_hour: true,
                status_summary: format!("Station ID on air • Next target {}", next_display.format("%H:%M")),
            };
        }

        let already_queued = queue.iter().any(&is_radio_id_predicate);
        if already_served_current {
            let next_target = target + ChronoDuration::hours(1);
            let next_start = next_target - ChronoDuration::minutes(before_min);
            let next_end = next_target + ChronoDuration::minutes(after_min);
            return StationIdDecision {
                action: StationIdActionKind::None,
                insert_index: -1,
                target_time_local: next_target,
                window_start_local: next_start,
                window_end_local: next_end,
                already_served_this_hour: true,
                status_summary: format!(
                    "Served • Next target {} ({}–{})",
                    next_target.format("%H:%M"),
                    next_start.format("%H:%M"),
                    next_end.format("%H:%M")
                ),
            };
        }

        // Mode 1: OverlayAtTarget
        if settings.radio_id_enforcement_mode == StationIdEnforcementMode::OverlayAtTarget {
            if local_now >= target && local_now <= win_end {
                return StationIdDecision {
                    action: StationIdActionKind::FireOverlayNow,
                    insert_index: -1,
                    target_time_local: target,
                    window_start_local: win_start,
                    window_end_local: win_end,
                    already_served_this_hour: false,
                    status_summary: format!("Firing Overlay Station ID at {}", target.format("%H:%M")),
                };
            }
            let eta_min = (((target - local_now).num_seconds() as f64) / 60.0).ceil().max(0.0) as i64;
            return StationIdDecision {
                action: StationIdActionKind::None,
                insert_index: -1,
                target_time_local: target,
                window_start_local: win_start,
                window_end_local: win_end,
                already_served_this_hour: false,
                status_summary: format!("Overlay ID at {} (in {eta_min}m)", target.format("%H:%M")),
            };
        }

        // Mode 2: HardInterruptAtDeadline
        if settings.radio_id_enforcement_mode == StationIdEnforcementMode::HardInterruptAtDeadline
            && local_now >= (win_end - ChronoDuration::seconds(2))
            && local_now <= win_end
        {
            return StationIdDecision {
                action: StationIdActionKind::FireHardInterruptNow,
                insert_index: 0,
                target_time_local: target,
                window_start_local: win_start,
                window_end_local: win_end,
                already_served_this_hour: false,
                status_summary: format!(
                    "Deadline reached ({}) — enforcing Station ID now!",
                    win_end.format("%H:%M")
                ),
            };
        }

        if already_queued {
            return StationIdDecision {
                action: StationIdActionKind::None,
                insert_index: -1,
                target_time_local: target,
                window_start_local: win_start,
                window_end_local: win_end,
                already_served_this_hour: false,
                status_summary: format!("ID queued for {} window ({window_text})", target.format("%H:%M")),
            };
        }

        let rem_ms = current_track_remaining.as_millis() as i64;
        let current_end = local_now + ChronoDuration::milliseconds(rem_ms.max(0));

        // Rotation-Change Handoff Priority
        if target_min == 0 {
            if let Some(rot_idx) = rotation_boundary_queue_index {
                if rot_idx <= queue.len() {
                    let mut boundary_time = current_end;
                    for item in queue.iter().take(rot_idx) {
                        let dur_ms = if item.duration_ms > 0 {
                            item.duration_ms as i64
                        } else {
                            180_000
                        };
                        boundary_time += ChronoDuration::milliseconds(dur_ms);
                    }
                    let boundary_dist_sec =
                        (boundary_time - target).num_milliseconds().abs() as f64 / 1000.0;
                    let max_boundary_dist_sec = (before_min.max(after_min).max(3) as f64) * 60.0 + 300.0;
                    if boundary_dist_sec <= max_boundary_dist_sec {
                        return StationIdDecision {
                            action: StationIdActionKind::InsertIntoQueue,
                            insert_index: rot_idx as i32,
                            target_time_local: target,
                            window_start_local: win_start,
                            window_end_local: win_end,
                            already_served_this_hour: false,
                            status_summary: format!(
                                "Rotation handoff ID at slot #{} for {} ({window_text})",
                                rot_idx + 1,
                                target.format("%H:%M")
                            ),
                        };
                    }
                }
            }
        }

        let score_boundary = |boundary: NaiveDateTime| -> f64 {
            let mut dist = (boundary - target).num_milliseconds().abs() as f64 / 1000.0;
            if target_min == 0 && boundary < target - ChronoDuration::seconds(60) {
                dist += 420.0;
            }
            dist
        };

        let mut best_idx: i32 = -1;
        let mut best_score = f64::MAX;
        let mut straddle_idx: i32 = -1;
        let mut straddle_dist_sec = f64::MAX;
        let max_straddle_dist_sec = (before_min.max(after_min) as f64) * 60.0 + 300.0;

        if current_end >= win_start && current_end <= win_end {
            best_idx = 0;
            best_score = score_boundary(current_end);
        }

        let mut cursor = current_end;
        for (i, item) in queue.iter().enumerate() {
            let track_start = cursor;
            let dur_ms = if item.duration_ms > 0 {
                item.duration_ms as i64
            } else {
                180_000
            };
            let track_end = track_start + ChronoDuration::milliseconds(dur_ms);
            cursor = track_end;

            if track_end >= win_start && track_end <= win_end {
                let score = score_boundary(track_end);
                if score < best_score {
                    best_score = score;
                    best_idx = (i + 1) as i32;
                }
            } else if track_start < win_start && track_end > win_end {
                let dist_before = (track_start - target).num_milliseconds().abs() as f64 / 1000.0;
                let dist_after = (track_end - target).num_milliseconds().abs() as f64 / 1000.0;
                let (cand_idx, cand_dist) =
                    if target_min == 0
                        && track_start < target - ChronoDuration::seconds(60)
                        && dist_after <= max_straddle_dist_sec
                    {
                        ((i + 1) as i32, dist_after)
                    } else if dist_before <= dist_after {
                        (i as i32, dist_before)
                    } else {
                        ((i + 1) as i32, dist_after)
                    };

                if cand_dist <= max_straddle_dist_sec && cand_dist < straddle_dist_sec {
                    straddle_dist_sec = cand_dist;
                    straddle_idx = cand_idx;
                }
            }
        }

        let chosen_idx = if best_idx >= 0 { best_idx } else { straddle_idx };
        if chosen_idx >= 0 {
            return StationIdDecision {
                action: StationIdActionKind::InsertIntoQueue,
                insert_index: chosen_idx,
                target_time_local: target,
                window_start_local: win_start,
                window_end_local: win_end,
                already_served_this_hour: false,
                status_summary: format!(
                    "Projected ID at slot #{} for {} ({window_text})",
                    chosen_idx + 1,
                    target.format("%H:%M")
                ),
            };
        }

        if local_now >= win_start && local_now <= win_end {
            return StationIdDecision {
                action: StationIdActionKind::InsertIntoQueue,
                insert_index: 0,
                target_time_local: target,
                window_start_local: win_start,
                window_end_local: win_end,
                already_served_this_hour: false,
                status_summary: format!("Inside {window_text} window — queuing ID next"),
            };
        }

        let until_min = (((win_start - local_now).num_seconds() as f64) / 60.0)
            .ceil()
            .max(0.0) as i64;
        StationIdDecision {
            action: StationIdActionKind::None,
            insert_index: -1,
            target_time_local: target,
            window_start_local: win_start,
            window_end_local: win_end,
            already_served_this_hour: false,
            status_summary: format!(
                "Next ID {} (window {window_text}, in {until_min}m)",
                target.format("%H:%M")
            ),
        }
    }

    pub fn is_imaging_or_commercial(item: Option<&LibraryItem>, settings: &AppSettings) -> bool {
        let Some(item) = item else {
            return false;
        };
        if item.is_sweeper_cue() || item.is_station_id_cue() || item.is_commercial_cue() {
            return true;
        }
        let swp_cats =
            Self::parse_category_list(&settings.sweeper_category_names, &["Sweeper", "Sweep", "Jingle"]);
        let id_cats = Self::parse_category_list(
            &settings.radio_id_category_names,
            &["StationId", "Station ID", "ID"],
        );
        Self::matches_folder_or_category(item, &settings.sweeper_folder, &swp_cats)
            || Self::matches_folder_or_category(item, &settings.radio_id_folder, &id_cats)
    }

    pub fn resolve_effective_category(item: &LibraryItem, settings: Option<&AppSettings>) -> String {
        if let Some(s) = settings {
            let id_cats = Self::parse_category_list(
                &s.radio_id_category_names,
                &["StationId", "Station ID", "ID"],
            );
            if item.is_station_id_cue()
                || Self::matches_folder_or_category(item, &s.radio_id_folder, &id_cats)
            {
                return "StationId".to_string();
            }
            let swp_cats =
                Self::parse_category_list(&s.sweeper_category_names, &["Sweeper", "Sweep", "Jingle"]);
            if item.is_sweeper_cue()
                || Self::matches_folder_or_category(item, &s.sweeper_folder, &swp_cats)
            {
                return "Sweeper".to_string();
            }
        }
        item.category.clone()
    }
}

fn normalize_path_separators(path: &str) -> String {
    path.trim().replace('\\', "/")
}

fn normalize_folder(folder: &str) -> String {
    let trimmed = normalize_path_separators(folder);
    let trimmed = trimmed.trim_end_matches('/');
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}/")
    }
}
