use chrono::{TimeZone, Utc};
use radioapp_core::data::*;
use radioapp_core::models::*;
use radioapp_core::services::*;
use std::collections::HashSet;
use std::fs;

#[test]
fn database_creates_tables_verifies_integrity_and_backups_cleanly() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("radioapp-test.db");
    let db = RadioDatabase::open(&db_path).unwrap();

    let (ok, msg) = db.verify_integrity();
    assert!(ok, "{msg}");

    let backup = db.create_backup(Some(&tmp.path().join("backup.db"))).unwrap();
    assert!(backup.exists());
}

#[test]
fn playset_service_manual_smart_queue_persistence_and_m3u8_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    let db = RadioDatabase::open(tmp.path().join("radioapp-test.db")).unwrap();

    let mut items = vec![
        LibraryItem {
            file_path: tmp.path().join("t1.mp3").display().to_string(),
            title: "Track One".into(),
            artist: "Artist A".into(),
            category: "Music".into(),
            tags: "90s, Rock".into(),
            bpm: Some(122.0),
            duration_ms: 200_000,
            file_exists_cached: true,
            ..Default::default()
        },
        LibraryItem {
            file_path: tmp.path().join("t2.mp3").display().to_string(),
            title: "Track Two".into(),
            artist: "Artist B".into(),
            category: "Music".into(),
            tags: "90s, Pop".into(),
            bpm: Some(128.0),
            duration_ms: 180_000,
            file_exists_cached: true,
            ..Default::default()
        },
        LibraryItem {
            file_path: tmp.path().join("t3.mp3").display().to_string(),
            title: "Track Three".into(),
            artist: "Artist C".into(),
            category: "Sweeper".into(),
            tags: "Jingle".into(),
            bpm: Some(90.0),
            duration_ms: 8_000,
            file_exists_cached: true,
            ..Default::default()
        },
    ];
    for it in &mut items {
        db.upsert_library_item(it).unwrap();
    }

    let svc = PlaysetService::new(db);

    let mut manual = Playset {
        name: "Drive Time".into(),
        kind: PlaysetKind::Manual,
        description: "Afternoon show".into(),
        ..Default::default()
    };
    svc.save_playset(&mut manual).unwrap();
    svc.add_tracks_to_playset(manual.id, &[items[1].id, items[0].id])
        .unwrap();

    let manual_tracks = svc.resolve_playset_tracks(&manual, &items, false);
    assert_eq!(2, manual_tracks.len());
    assert_eq!("Track Two", manual_tracks[0].title);
    assert_eq!("Track One", manual_tracks[1].title);

    let mut smart = Playset {
        name: "Upbeat 90s".into(),
        kind: PlaysetKind::SmartRule,
        ..Default::default()
    };
    smart.set_rule(&SmartPlaysetRule {
        category_filter: "Music".into(),
        required_tags: "90s".into(),
        min_bpm: Some(120.0),
        max_bpm: Some(130.0),
        sort_by: "Bpm".into(),
        ..Default::default()
    });
    svc.save_playset(&mut smart).unwrap();

    let smart_tracks = svc.resolve_playset_tracks(&smart, &items, false);
    assert_eq!(2, smart_tracks.len());
    assert_eq!(Some(122.0), smart_tracks[0].bpm);
    assert_eq!(Some(128.0), smart_tracks[1].bpm);

    let mut auto_set = HashSet::new();
    auto_set.insert(1usize);
    svc.save_persisted_queue(&[items[0].clone(), items[1].clone()], &auto_set);
    let restored = svc.load_persisted_queue(&items);
    assert_eq!(2, restored.len());
    assert_eq!("Track One", restored[0].0.title);
    assert!(!restored[0].1);
    assert!(restored[1].1);

    let m3u_path = tmp.path().join("drive.m3u8");
    PlaysetService::export_m3u8(&m3u_path, "Drive Time", &manual_tracks).unwrap();
    let parsed = PlaysetService::parse_playlist_file(&m3u_path);
    assert_eq!(2, parsed.len());
    assert_eq!(items[1].file_path, parsed[0]);
}

#[test]
fn rotation_service_enforces_artist_separation_and_overnight_hourly_rules() {
    let mut rotation = RotationService::new(Some(42));
    let mut settings = AppSettings::default();
    settings.auto_dj_artist_separation_minutes = 60;
    settings.auto_dj_track_separation_hours = 2;
    let now = Utc.with_ymd_and_hms(2026, 11, 22, 14, 0, 0).unwrap();

    let lib = vec![
        LibraryItem { id: 1, title: "Song 1".into(), artist: "Band A".into(), category: "Music".into(), file_exists_cached: true, ..Default::default() },
        LibraryItem { id: 2, title: "Song 2".into(), artist: "Band A".into(), category: "Music".into(), file_exists_cached: true, ..Default::default() },
        LibraryItem { id: 3, title: "Song 3".into(), artist: "Band B".into(), category: "Music".into(), file_exists_cached: true, ..Default::default() },
        LibraryItem { id: 4, title: "Song 4".into(), artist: "Band C".into(), category: "Music".into(), file_exists_cached: true, ..Default::default() },
    ];

    rotation.record_played(&lib[0], Some(now - chrono::Duration::minutes(5)));
    let picked = rotation
        .pick_next_track(&lib, &settings, None, None, None, Some(now), None, false)
        .unwrap();
    assert_ne!("Band A", picked.artist);

    let serialized = RotationService::serialize_hourly_tag_rules(&[
        HourlyTagRuleItem { start_time: "06:00".into(), end_time: "18:00".into(), tag: "Daytime".into() },
        HourlyTagRuleItem { start_time: "22:00".into(), end_time: "06:00".into(), tag: "LateNight".into() },
    ]);
    let late = RotationService::get_active_rotation(&serialized, "Default", 2 * 3600 + 30 * 60);
    assert_eq!("LateNight", late.tag);
    let day = RotationService::get_active_rotation(&serialized, "Default", 10 * 3600);
    assert_eq!("Daytime", day.tag);
    let fallback = RotationService::get_active_rotation(&serialized, "Default", 19 * 3600);
    assert_eq!("Default", fallback.tag);
}

#[test]
fn app_settings_service_protects_password_and_recovers_from_backup() {
    let tmp = tempfile::tempdir().unwrap();
    let settings_path = tmp.path().join("settings.json");
    let svc = AppSettingsService::new(Some(settings_path.clone()));
    let mut original = AppSettings::default();
    original.stream_password = "SuperSecretRadioPassword!".into();
    original.transition_mode = TransitionMode::AutoMix;
    original.auto_mix_max_tempo_stretch_percent = 5.5;

    svc.save(&original).unwrap();
    let raw = fs::read_to_string(&settings_path).unwrap();
    assert!(!raw.contains("SuperSecretRadioPassword!"));

    let loaded = svc.load();
    assert_eq!("SuperSecretRadioPassword!", loaded.stream_password);
    assert_eq!(5.5, loaded.auto_mix_max_tempo_stretch_percent);

    // Save again to create .bak, then corrupt primary file
    svc.save(&loaded).unwrap();
    fs::write(&settings_path, "{ corrupted json !!!").unwrap();
    let recovered = svc.load();
    assert_eq!("SuperSecretRadioPassword!", recovered.stream_password);
}
