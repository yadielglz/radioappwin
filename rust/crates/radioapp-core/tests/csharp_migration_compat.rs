use radioapp_core::data::*;
use radioapp_core::models::*;
use radioapp_core::services::*;
use rusqlite::Connection;
use std::fs;

#[test]
fn reads_existing_csharp_ef_core_sqlite_database_seamlessly() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("legacy_csharp_radioapp.db");

    // Create a realistic legacy C# v26.1125.1210 EF Core SQLite database directly via raw SQL
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE LibraryItems (
                Id INTEGER PRIMARY KEY AUTOINCREMENT,
                FilePath TEXT NOT NULL,
                Title TEXT NOT NULL,
                Artist TEXT NOT NULL,
                Album TEXT NOT NULL,
                Category TEXT NOT NULL,
                Tags TEXT NOT NULL,
                Duration TEXT NOT NULL,
                DateAdded TEXT NOT NULL,
                PlayCount INTEGER NOT NULL DEFAULT 0,
                Bpm REAL NULL,
                LoudnessLufs REAL NULL,
                IntroProfile INTEGER NOT NULL DEFAULT 0,
                OutroProfile INTEGER NOT NULL DEFAULT 0,
                AnalysisVersion INTEGER NOT NULL DEFAULT 0,
                FileExistsCached INTEGER NOT NULL DEFAULT 1
            );
            INSERT INTO LibraryItems (FilePath, Title, Artist, Album, Category, Tags, Duration, DateAdded, PlayCount, Bpm, LoudnessLufs, IntroProfile, OutroProfile, AnalysisVersion, FileExistsCached)
            VALUES ('C:\\Music\\VivirMiVida.mp3', 'Vivir Mi Vida', 'Marc Anthony', '3.0', 'Music', 'salsa, morning', '00:04:12.5000000', '2026-11-24 14:30:00.123456', 7, 96.5, -12.8, 2, 4, 1, 1);

            CREATE TABLE ScheduleItems (
                Id INTEGER PRIMARY KEY AUTOINCREMENT,
                Title TEXT NOT NULL,
                EventType INTEGER NOT NULL,
                FilePath TEXT NOT NULL,
                ScheduledAt TEXT NOT NULL,
                RepeatInterval TEXT NULL,
                Enabled INTEGER NOT NULL DEFAULT 1,
                TargetDeck INTEGER NOT NULL DEFAULT 0
            );
            INSERT INTO ScheduleItems (Title, EventType, FilePath, ScheduledAt, RepeatInterval, Enabled, TargetDeck)
            VALUES ('Top Hour Promo', 2, 'C:\\Spots\\promo.mp3', '2026-11-25 12:00:00', '01:00:00', 1, 0);",
        )
        .unwrap();
    }

    // Open with Rust RadioDatabase: should auto-upgrade missing columns & tables without losing data!
    let db = RadioDatabase::open(&db_path).unwrap();
    let (ok, msg) = db.verify_integrity();
    assert!(ok, "{msg}");

    let items = db.load_all_library_items().unwrap();
    assert_eq!(1, items.len());
    assert_eq!("Vivir Mi Vida", items[0].title);
    assert_eq!("Marc Anthony", items[0].artist);
    assert_eq!(252_500, items[0].duration_ms);
    assert_eq!(7, items[0].play_count);
    assert_eq!(Some(96.5), items[0].bpm);
    assert_eq!(TrackEdgeProfile::Ramp, items[0].intro_profile);
    assert_eq!(TrackEdgeProfile::Rhythmic, items[0].outro_profile);
    assert!(items[0].is_analyzed());

    let schedules = db.load_all_schedules().unwrap();
    assert_eq!(1, schedules.len());
    assert_eq!("Top Hour Promo", schedules[0].title);
    assert_eq!(ScheduleEventType::Commercial, schedules[0].event_type);
    assert_eq!(Some(3600), schedules[0].repeat_interval_secs);
}

#[test]
fn reads_existing_csharp_pascal_case_settings_json_with_rotation_blocks_and_cart_pads() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("settings.json");

    let csharp_json = r##"{
      "SettingsSchemaVersion": 3,
      "AutoDjEnabled": true,
      "AutoDjFillCurrentHour": true,
      "TransitionMode": 4,
      "CrossfadeCurve": 1,
      "SweepersEnabled": true,
      "SweeperFolder": "C:\\Media\\Sweepers",
      "RadioIdsEnabled": true,
      "RadioIdFolder": "C:\\Media\\StationIDs",
      "RadioIdMinute": 0,
      "RadioIdToleranceBeforeMinutes": 1,
      "RadioIdToleranceAfterMinutes": 5,
      "RadioIdEnforcementMode": 1,
      "StreamServerType": 1,
      "StreamHost": "radio.example.com",
      "StreamPort": 8010,
      "StreamPasswordEncrypted": "b64:TXlTZWNyZXRTdHJlYW1QYXNz",
      "StreamShoutcastStreamId": 2,
      "RotationBlocks": [
        {
          "Id": "abc123",
          "Name": "Morning Salsa",
          "StartTime": "06:00",
          "EndTime": "12:00",
          "DaysMask": 62,
          "SourceKind": 1,
          "SourceValue": "salsa",
          "ColorHex": "#F59E0B",
          "Priority": 20,
          "Enabled": true
        }
      ],
      "CartPads": [
        {
          "SlotIndex": 0,
          "Label": "Z93 LEGAL ID",
          "FilePath": "C:\\Media\\StationIDs\\legal.mp3",
          "ColorHex": "#0284C7",
          "DuckMusic": true,
          "DuckDb": -10.0,
          "Volume": 1.0
        }
      ]
    }"##;
    fs::write(&path, csharp_json).unwrap();

    let svc = AppSettingsService::new(Some(path));
    let s = svc.load();

    assert!(s.auto_dj_enabled);
    assert_eq!(TransitionMode::RadioGapless, s.transition_mode);
    assert_eq!(StreamServerType::Shoutcast, s.stream_server_type);
    assert_eq!("MySecretStreamPass", s.stream_password);
    assert_eq!(2, s.stream_shoutcast_stream_id);
    assert_eq!(1, s.rotation_blocks.len());
    assert_eq!("Morning Salsa", s.rotation_blocks[0].name);
    assert_eq!(RotationDayMask::WEEKDAYS, s.rotation_blocks[0].days_mask);
    assert_eq!(RotationSourceKind::Tag, s.rotation_blocks[0].source_kind);
    assert_eq!(8, s.cart_pads.len());
    assert_eq!("Z93 LEGAL ID", s.cart_pads[0].label);
}

#[test]
fn csharp_timespan_parsing_and_formatting_round_trip() {
    assert_eq!(225_000, parse_csharp_timespan_ms("00:03:45"));
    assert_eq!(225_123, parse_csharp_timespan_ms("00:03:45.1230000"));
    assert_eq!(90_061_000, parse_csharp_timespan_ms("1.01:01:01"));
    assert_eq!("00:03:45", format_csharp_timespan_ms(225_000));
    assert_eq!("00:03:45.5000000", format_csharp_timespan_ms(225_500));
}
