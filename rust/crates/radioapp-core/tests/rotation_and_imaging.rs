use chrono::{NaiveDate, TimeZone, Utc, Weekday};
use radioapp_core::audio::*;
use radioapp_core::models::*;
use radioapp_core::services::*;
use std::time::Duration;

fn make_item(
    id: i32,
    title: &str,
    artist: &str,
    category: &str,
    tags: &str,
    duration_sec: f64,
    path: &str,
    intro_cue_sec: f64,
) -> LibraryItem {
    LibraryItem {
        id,
        title: title.into(),
        artist: artist.into(),
        category: category.into(),
        tags: tags.into(),
        duration_ms: (duration_sec * 1000.0).round() as u64,
        file_path: path.into(),
        file_exists_cached: true,
        intro_cue_ms: if intro_cue_sec > 0.0 {
            Some((intro_cue_sec * 1000.0).round() as i32)
        } else {
            None
        },
        ..Default::default()
    }
}

fn dt(y: i32, m: u32, d: u32, h: u32, min: u32, s: u32) -> chrono::NaiveDateTime {
    NaiveDate::from_ymd_opt(y, m, d)
        .unwrap()
        .and_hms_opt(h, min, s)
        .unwrap()
}

#[test]
fn imaging_policy_evaluate_cue_pool_enforces_min_and_max_duration_thresholds() {
    let mut library = vec![
        make_item(1, "Too Short Drop", "", "Sweeper", "", 0.6, "/sweepers/short.mp3", 0.0),
        make_item(2, "Good Sweeper 1", "", "Sweeper", "", 3.5, "/sweepers/good1.mp3", 0.0),
        make_item(3, "Good Jingle 2", "", "Jingle", "", 8.0, "/audio/jingle2.mp3", 0.0),
        make_item(4, "Too Long Promo", "", "Sweeper", "", 22.0, "/sweepers/long.mp3", 0.0),
        make_item(5, "Missing Sweeper", "", "Sweeper", "", 4.0, "/sweepers/missing.mp3", 0.0),
        make_item(6, "Normal Song", "Artist A", "Music", "pop", 210.0, "/music/song.mp3", 0.0),
    ];
    library[4].file_exists_cached = false;

    let diag = ImagingPolicyService::evaluate_cue_pool(
        &library,
        "/sweepers",
        "Sweeper,Sweep,Jingle",
        1.0,
        12.0,
        false,
        None,
        None,
    );

    assert_eq!(5, diag.total_folder_or_category_matches);
    assert_eq!(2, diag.eligible.len());
    assert_eq!(1, diag.too_short_count);
    assert_eq!(1, diag.too_long_count);
    assert_eq!(1, diag.missing_file_count);
    assert!(diag.summary_text.contains("2 Sweeper(s) ready"));
}

#[test]
fn imaging_policy_should_trigger_sweeper_enforces_count_cooldown_and_adjacent_guard() {
    let mut settings = AppSettings::default();
    settings.sweepers_enabled = true;
    settings.sweeper_min_songs = 3;
    settings.sweeper_max_songs = 5;
    settings.sweeper_min_cooldown_minutes = 5.0;
    settings.sweeper_avoid_adjacent_imaging = true;

    let song1 = make_item(1, "Song 1", "A", "Music", "", 180.0, "/m/1.mp3", 0.0);
    let song2 = make_item(2, "Song 2", "B", "Music", "", 180.0, "/m/2.mp3", 0.0);
    let station_id = make_item(3, "Legal ID", "", "StationId", "", 6.0, "/id/legal.mp3", 0.0);
    let now = Utc.with_ymd_and_hms(2026, 11, 24, 10, 0, 0).unwrap();

    assert!(!ImagingPolicyService::should_trigger_sweeper(2, 3, now, None, &settings, Some(&song1), Some(&song2), false));
    assert!(!ImagingPolicyService::should_trigger_sweeper(4, 3, now, Some(now - chrono::Duration::minutes(2)), &settings, Some(&song1), Some(&song2), false));
    assert!(!ImagingPolicyService::should_trigger_sweeper(4, 3, now, Some(now - chrono::Duration::minutes(10)), &settings, Some(&song1), Some(&station_id), false));
    assert!(!ImagingPolicyService::should_trigger_sweeper(4, 3, now, Some(now - chrono::Duration::minutes(10)), &settings, Some(&song1), Some(&song2), true));
    assert!(ImagingPolicyService::should_trigger_sweeper(3, 3, now, Some(now - chrono::Duration::minutes(8)), &settings, Some(&song1), Some(&song2), false));
}

#[test]
fn imaging_policy_should_play_sweeper_as_overlay_honors_smart_auto_intro_fit() {
    let mut settings = AppSettings::default();
    settings.sweeper_playback_mode = SweeperPlaybackMode::SmartAuto;
    let sweeper = make_item(1, "4s Sweeper", "", "Sweeper", "", 4.0, "/swp/4s.mp3", 0.0);
    let long_intro = make_item(2, "Long Intro", "A", "Music", "", 210.0, "/m/long.mp3", 8.5);
    let cold_start = make_item(3, "Cold Start", "B", "Music", "", 190.0, "/m/cold.mp3", 1.0);

    assert!(ImagingPolicyService::should_play_sweeper_as_overlay(&sweeper, Some(&long_intro), &settings));
    assert!(!ImagingPolicyService::should_play_sweeper_as_overlay(&sweeper, Some(&cold_start), &settings));

    settings.sweeper_playback_mode = SweeperPlaybackMode::QueueBetweenTracks;
    assert!(!ImagingPolicyService::should_play_sweeper_as_overlay(&sweeper, Some(&long_intro), &settings));

    settings.sweeper_playback_mode = SweeperPlaybackMode::OverlayOverIntro;
    assert!(ImagingPolicyService::should_play_sweeper_as_overlay(&sweeper, Some(&cold_start), &settings));
}

#[test]
fn imaging_policy_evaluate_station_id_enforces_modes_and_straddle() {
    let queue = vec![
        make_item(1, "Track 1", "A", "Music", "", 180.0, "/m/1.mp3", 0.0),
        make_item(2, "Track 2", "B", "Music", "", 240.0, "/m/2.mp3", 0.0),
    ];
    let is_id = |i: &LibraryItem| i.is_station_id_cue();

    let mut q_settings = AppSettings::default();
    q_settings.radio_ids_enabled = true;
    q_settings.radio_id_minute = 0;
    q_settings.radio_id_tolerance_before_minutes = 5;
    q_settings.radio_id_tolerance_after_minutes = 5;
    q_settings.radio_id_enforcement_mode = StationIdEnforcementMode::QueueInWindow;

    let d1 = ImagingPolicyService::evaluate_station_id(
        dt(2026, 11, 24, 9, 53, 0),
        None,
        &q_settings,
        Duration::from_secs(180),
        &queue,
        is_id,
        false,
        None,
    );
    assert_eq!(StationIdActionKind::InsertIntoQueue, d1.action);
    assert_eq!(1, d1.insert_index);

    let mut h_settings = q_settings.clone();
    h_settings.radio_id_enforcement_mode = StationIdEnforcementMode::HardInterruptAtDeadline;
    let d2 = ImagingPolicyService::evaluate_station_id(
        dt(2026, 11, 24, 10, 4, 59),
        None,
        &h_settings,
        Duration::from_secs(240),
        &queue,
        is_id,
        false,
        None,
    );
    assert_eq!(StationIdActionKind::FireHardInterruptNow, d2.action);

    let mut o_settings = q_settings.clone();
    o_settings.radio_id_enforcement_mode = StationIdEnforcementMode::OverlayAtTarget;
    let d3 = ImagingPolicyService::evaluate_station_id(
        dt(2026, 11, 24, 10, 0, 5),
        None,
        &o_settings,
        Duration::from_secs(120),
        &queue,
        is_id,
        false,
        None,
    );
    assert_eq!(StationIdActionKind::FireOverlayNow, d3.action);

    let d4 = ImagingPolicyService::evaluate_station_id(
        dt(2026, 11, 24, 10, 1, 0),
        Some(dt(2026, 11, 24, 10, 0, 0)),
        &o_settings,
        Duration::from_secs(120),
        &queue,
        is_id,
        false,
        None,
    );
    assert_eq!(StationIdActionKind::None, d4.action);

    let mut tight = q_settings.clone();
    tight.radio_id_tolerance_before_minutes = 3;
    tight.radio_id_tolerance_after_minutes = 3;
    let straddle_q = vec![
        make_item(10, "La Distancia", "A", "Music", "", 214.0, "/m/10.mp3", 0.0),
        make_item(11, "Sonido Bestial", "B", "Music", "", 598.0, "/m/11.mp3", 0.0),
    ];
    let d5 = ImagingPolicyService::evaluate_station_id(
        dt(2026, 11, 24, 11, 49, 0),
        None,
        &tight,
        Duration::from_secs(80),
        &straddle_q,
        is_id,
        false,
        None,
    );
    assert_eq!(StationIdActionKind::InsertIntoQueue, d5.action);
    assert_eq!(2, d5.insert_index);
}

#[test]
fn rotation_service_resolves_day_of_week_overnight_wrap_and_priority() {
    let mut settings = AppSettings::default();
    settings.rotation_blocks = vec![
        RotationBlock {
            name: "Everyday Base".into(),
            start_time: "00:00".into(),
            end_time: "00:00".into(),
            days_mask: RotationDayMask::ALL,
            source_kind: RotationSourceKind::Tag,
            source_value: "main".into(),
            priority: 10,
            enabled: true,
            ..Default::default()
        },
        RotationBlock {
            name: "Friday Night Dance".into(),
            start_time: "22:00".into(),
            end_time: "02:00".into(),
            days_mask: RotationDayMask::FRIDAY,
            source_kind: RotationSourceKind::Tag,
            source_value: "dance".into(),
            priority: 30,
            enabled: true,
            artist_separation_override_minutes: Some(15),
            ..Default::default()
        },
    ];

    let fri = RotationService::resolve_active_rotation(&settings, dt(2026, 11, 27, 23, 15, 0), None);
    assert_eq!("dance", fri.source_value);
    assert_eq!(Some(15), fri.artist_separation_override_minutes);

    let sat_early = RotationService::resolve_active_rotation(&settings, dt(2026, 11, 28, 1, 15, 0), None);
    assert_eq!("dance", sat_early.source_value);

    let sat_later = RotationService::resolve_active_rotation(&settings, dt(2026, 11, 28, 3, 0, 0), None);
    assert_eq!("main", sat_later.source_value);
}

#[test]
fn rotation_service_analyze_coverage_detects_gaps_and_full_templates() {
    let full = RotationService::create_preset_blocks("broadcast_dayparts");
    let full_rep = RotationService::analyze_coverage(&full, Weekday::Mon);
    assert!(full_rep.coverage_percent >= 99.9);
    assert!(full_rep.gap_ranges.is_empty());

    let partial = vec![RotationBlock {
        name: "Morning".into(),
        start_time: "06:00".into(),
        end_time: "12:00".into(),
        days_mask: RotationDayMask::ALL,
        source_kind: RotationSourceKind::AllMusic,
        ..Default::default()
    }];
    let partial_rep = RotationService::analyze_coverage(&partial, Weekday::Mon);
    assert!((24.0..=26.0).contains(&partial_rep.coverage_percent));
    assert_eq!(2, partial_rep.gap_ranges.len());
    assert!(partial_rep.gap_ranges.contains(&"00:00–06:00".to_string()));
    assert!(partial_rep.gap_ranges.contains(&"12:00–24:00".to_string()));
}

#[test]
fn transition_planner_sweeper_rules_and_folder_category_classification() {
    let mut app_s = AppSettings::default();
    app_s.transition_mode = TransitionMode::AutoMix;
    let settings = TransitionSettings::from_app_settings(&app_s);

    let rhythmic_song = TrackCueSnapshot {
        file_path: "marc_anthony.mp3".into(),
        category: "Music".into(),
        duration: Duration::from_secs(240),
        start_cue_ms: None,
        intro_cue_ms: None,
        outro_cue_ms: None,
        end_cue_ms: None,
        auto_cue_in_ms: Some(0),
        auto_mix_out_ms: Some(232_500),
        auto_cue_out_ms: Some(239_000),
        bpm: Some(96.0),
        bpm_confidence: Some(0.90),
        first_beat_ms: Some(200),
        outro_beat_ms: Some(232_000),
        loudness_lufs: Some(-12.5),
        true_peak_db: Some(-0.5),
        intro_profile: TrackEdgeProfile::Ramp,
        outro_profile: TrackEdgeProfile::Rhythmic,
        encoder_delay_samples: 0,
        encoder_padding_samples: 0,
    };
    let sweeper = TrackCueSnapshot {
        file_path: "variedad_z93.mp3".into(),
        category: "Sweeper".into(),
        duration: Duration::from_millis(7100),
        auto_mix_out_ms: Some(5800),
        auto_cue_out_ms: Some(7100),
        intro_profile: TrackEdgeProfile::Cold,
        outro_profile: TrackEdgeProfile::Fade,
        ..rhythmic_song.clone()
    };

    let p = TransitionPlanner::compute_plan(&rhythmic_song, &sweeper, &settings, false, None, None);
    assert_eq!("SweeperEntry", p.applied_strategy);
    assert!((238.70..=238.90).contains(&p.outgoing_mix_start.as_secs_f64()));

    let mut folder_settings = AppSettings::default();
    folder_settings.sweeper_folder = "/media/Sweepers".into();
    folder_settings.radio_id_folder = "/media/StationIDs".into();

    let folder_swp = make_item(50, "Variedad", "", "Music", "", 7.1, "/media/Sweepers/Variedad.mp3", 0.0);
    let folder_id = make_item(51, "Legal ID", "", "Music", "", 6.0, "/media/StationIDs/Legal.mp3", 0.0);
    assert_eq!("Sweeper", ImagingPolicyService::resolve_effective_category(&folder_swp, Some(&folder_settings)));
    assert_eq!("StationId", ImagingPolicyService::resolve_effective_category(&folder_id, Some(&folder_settings)));
}

#[test]
fn pre_top_of_hour_station_id_serves_next_hour_once_and_never_loops_at_2pm() {
    let mut settings = AppSettings::default();
    settings.radio_ids_enabled = true;
    settings.radio_id_minute = 0;
    settings.radio_id_tolerance_before_minutes = 5;
    settings.radio_id_tolerance_after_minutes = 5;
    settings.radio_id_enforcement_mode = StationIdEnforcementMode::HardInterruptAtDeadline;

    let served_bucket =
        ImagingPolicyService::resolve_station_id_hour_bucket(dt(2026, 11, 24, 13, 57, 30), &settings);
    assert_eq!(dt(2026, 11, 24, 14, 0, 0), served_bucket);

    let queue = vec![
        make_item(1, "Song 1", "Artist A", "Music", "", 210.0, "/m/1.mp3", 0.0),
        make_item(2, "Song 2", "Artist B", "Music", "", 220.0, "/m/2.mp3", 0.0),
    ];

    for t in [
        dt(2026, 11, 24, 13, 57, 31),
        dt(2026, 11, 24, 13, 58, 10),
        dt(2026, 11, 24, 13, 59, 55),
        dt(2026, 11, 24, 14, 0, 0),
        dt(2026, 11, 24, 14, 4, 59),
    ] {
        let d = ImagingPolicyService::evaluate_station_id(
            t,
            Some(served_bucket),
            &settings,
            Duration::from_secs(5),
            &queue,
            |i| i.is_station_id_cue(),
            false,
            None,
        );
        assert_eq!(StationIdActionKind::None, d.action);
    }

    let while_on_air = ImagingPolicyService::evaluate_station_id(
        dt(2026, 11, 24, 14, 4, 59),
        None,
        &settings,
        Duration::from_secs(4),
        &queue,
        |i| i.is_station_id_cue(),
        true,
        None,
    );
    assert_eq!(StationIdActionKind::None, while_on_air.action);
}

#[test]
fn rotation_back_timing_fills_to_5959_and_refuses_old_rotation_spillover_past_1200() {
    let library = vec![
        make_item(1, "Long Salsa", "Artist 1", "Music", "morning", 340.0, "/m/1.mp3", 0.0),
        make_item(2, "Perfect Fit", "Artist 2", "Music", "morning", 215.0, "/m/2.mp3", 0.0),
        make_item(3, "Medium Song", "Artist 3", "Music", "morning", 270.0, "/m/3.mp3", 0.0),
    ];
    let settings = AppSettings::default();
    let morning = ActiveRotationInfo {
        tag: "morning".into(),
        description: "Morning".into(),
        source_kind: RotationSourceKind::Tag,
        source_value: "morning".into(),
        playset_id: None,
        color_hex: "#F59E0B".into(),
        active_block: None,
        artist_separation_override_minutes: None,
        sweeper_min_songs_override: None,
        sweeper_max_songs_override: None,
    };
    let mut rotation = RotationService::new(Some(7));

    let fit = rotation
        .pick_track_for_rotation(
            &library,
            &settings,
            &morning,
            None,
            None,
            None,
            Some(Duration::from_secs(220)),
            true,
        )
        .unwrap();
    assert_eq!(2, fit.id);

    let no_spill = rotation.pick_track_for_rotation(
        &library,
        &settings,
        &morning,
        None,
        None,
        None,
        Some(Duration::from_secs(90)),
        true,
    );
    assert!(no_spill.is_none());
}

#[test]
fn top_of_hour_id_avoids_early_1158_places_at_rotation_boundary_and_counts_post_5959_next_hour() {
    let mut settings = AppSettings::default();
    settings.radio_ids_enabled = true;
    settings.radio_id_minute = 0;
    settings.radio_id_tolerance_before_minutes = 4;
    settings.radio_id_tolerance_after_minutes = 5;
    settings.radio_id_enforcement_mode = StationIdEnforcementMode::QueueInWindow;

    let queue = vec![
        make_item(1, "Final 11:00 Song", "Artist A", "Music", "", 200.0, "/m/1.mp3", 0.0),
        make_item(2, "First 12:00 Song", "Artist B", "Music", "", 210.0, "/m/2.mp3", 0.0),
    ];

    let post_5959 = ImagingPolicyService::evaluate_station_id(
        dt(2026, 11, 25, 11, 55, 0),
        None,
        &settings,
        Duration::from_secs(150),
        &queue,
        |i| i.is_station_id_cue(),
        false,
        None,
    );
    assert_eq!(StationIdActionKind::InsertIntoQueue, post_5959.action);
    assert_eq!(1, post_5959.insert_index);

    let bucket = ImagingPolicyService::resolve_station_id_hour_bucket(
        dt(2026, 11, 25, 12, 0, 50),
        &settings,
    );
    assert_eq!(dt(2026, 11, 25, 12, 0, 0), bucket);

    let rot_handoff = ImagingPolicyService::evaluate_station_id(
        dt(2026, 11, 25, 11, 55, 0),
        None,
        &settings,
        Duration::from_secs(180),
        &queue,
        |i| i.is_station_id_cue(),
        false,
        Some(1),
    );
    assert_eq!(StationIdActionKind::InsertIntoQueue, rot_handoff.action);
    assert_eq!(1, rot_handoff.insert_index);
}

#[test]
fn plan_projected_sweeper_slots_projects_across_full_hour_enforcing_max_2_and_3min_cooldown() {
    let mut settings = AppSettings::default();
    settings.sweepers_enabled = true;
    // Deliberately test min=3 while max=2 to verify max_songs acts as hard ceiling!
    settings.sweeper_min_songs = 3;
    settings.sweeper_max_songs = 2;
    settings.sweeper_min_cooldown_minutes = 3.0;
    settings.sweeper_avoid_adjacent_imaging = true;
    settings.sweeper_playback_mode = SweeperPlaybackMode::QueueBetweenTracks;

    let queue = vec![
        make_item(1, "Cry of the Soul", "Fabiola", "Music", "", 323.0, "/m/1.mp3", 0.0),
        make_item(2, "Dame Un Chance", "Hector", "Music", "", 165.0, "/m/2.mp3", 0.0),
        make_item(3, "Viejo Gordo", "NG2", "Music", "", 271.0, "/m/3.mp3", 0.0),
        make_item(4, "El Jolgorio", "El Gran Combo", "Music", "", 195.0, "/m/4.mp3", 0.0),
        make_item(5, "El Lechon", "Hector Lavoe", "Music", "", 211.0, "/m/5.mp3", 0.0),
        make_item(6, "Station ID 30s", "Z93", "StationId", "", 32.0, "/id/1.mp3", 0.0),
    ];
    let is_id = vec![false, false, false, false, false, true];
    let sweepers = vec![
        make_item(101, "Bumper 1", "Z93", "Sweeper", "", 6.0, "/s/1.mp3", 0.0),
        make_item(102, "Bumper 2", "Z93", "Sweeper", "", 7.0, "/s/2.mp3", 0.0),
        make_item(103, "Bumper 3", "Z93", "Sweeper", "", 5.0, "/s/3.mp3", 0.0),
    ];

    // Starting with 2 songs already played since last sweeper → should fire before song #1,
    // then after 2 more songs (before song #3), then after 2 more songs (before song #5),
    // and NEVER adjacent to the Station ID!
    let slots = ImagingPolicyService::plan_projected_sweeper_slots(
        &queue,
        &is_id,
        &sweepers,
        dt(2026, 12, 14, 22, 40, 0),
        Duration::from_secs(35),
        None,
        2,
        4, // Stale high target_interval must be clamped to max_songs = 2
        None,
        0,
        &settings,
    );

    let insert_positions: Vec<usize> = slots.iter().map(|s| s.insert_before_index).collect();
    assert_eq!(vec![0, 2, 4], insert_positions);
    // Consecutive projected sweepers must rotate across the pool (no immediate repeat)
    let pool_indices: Vec<usize> = slots.iter().map(|s| s.sweeper_pool_index).collect();
    assert_eq!(vec![0, 1, 2], pool_indices);
}

