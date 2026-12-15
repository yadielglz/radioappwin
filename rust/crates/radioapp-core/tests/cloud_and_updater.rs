use radioapp_core::audio::*;
use radioapp_core::models::*;
use radioapp_core::services::*;
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

struct FiniteSineProvider {
    total_frames: usize,
    frames_read: usize,
}

impl FiniteSineProvider {
    fn new(secs: f64) -> Self {
        Self {
            total_frames: (44_100.0 * secs) as usize,
            frames_read: 0,
        }
    }
}

impl SampleProvider for FiniteSineProvider {
    fn read(&mut self, buffer: &mut [f32]) -> usize {
        let frames_req = buffer.len() / 2;
        let rem = self.total_frames.saturating_sub(self.frames_read);
        if rem == 0 {
            return 0;
        }
        let to_write = frames_req.min(rem);
        for i in 0..to_write {
            let s = 0.25 * (2.0 * std::f32::consts::PI * 440.0 * (self.frames_read + i) as f32 / 44_100.0).sin();
            buffer[i * 2] = s;
            buffer[i * 2 + 1] = s;
        }
        self.frames_read += to_write;
        to_write * 2
    }
}

#[test]
fn headless_broadcast_clock_pumps_master_dsp_tap_and_raises_stopped_on_eof() {
    let tapped = Arc::new(AtomicUsize::new(0));
    let tapped_ref = Arc::clone(&tapped);
    let dsp = MasterDspProcessor::new(
        Box::new(FiniteSineProvider::new(0.12)),
        Some(Arc::new(move |pcm| {
            tapped_ref.fetch_add(pcm.len(), Ordering::Relaxed);
        })),
    );

    let stopped = Arc::new(AtomicBool::new(false));
    let stopped_ref = Arc::clone(&stopped);
    let clock = HeadlessBroadcastClockPlayer::new();
    clock.set_on_stopped(Arc::new(move |_| {
        stopped_ref.store(true, Ordering::SeqCst);
    }));

    clock.start(Box::new(dsp));
    let deadline = Instant::now() + Duration::from_secs(3);
    while !stopped.load(Ordering::SeqCst) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }

    assert!(stopped.load(Ordering::SeqCst), "Headless clock did not signal EOF");
    assert_eq!(DeckPlaybackState::Stopped, clock.playback_state());
    let bytes = tapped.load(Ordering::Relaxed);
    assert!((18_000..=25_000).contains(&bytes), "bytes={bytes}");
}

#[test]
fn headless_broadcast_clock_supports_pause_resume_and_explicit_stop() {
    let tapped = Arc::new(AtomicUsize::new(0));
    let tapped_ref = Arc::clone(&tapped);
    let dsp = MasterDspProcessor::new(
        Box::new(FiniteSineProvider::new(2.0)),
        Some(Arc::new(move |pcm| {
            tapped_ref.fetch_add(pcm.len(), Ordering::Relaxed);
        })),
    );

    let clock = HeadlessBroadcastClockPlayer::new();
    clock.start(Box::new(dsp));
    thread::sleep(Duration::from_millis(70));
    assert_eq!(DeckPlaybackState::Playing, clock.playback_state());
    assert!(tapped.load(Ordering::Relaxed) > 0);

    clock.pause();
    assert_eq!(DeckPlaybackState::Paused, clock.playback_state());
    thread::sleep(Duration::from_millis(50));
    let paused_bytes = tapped.load(Ordering::Relaxed);
    thread::sleep(Duration::from_millis(60));
    assert_eq!(paused_bytes, tapped.load(Ordering::Relaxed));

    clock.resume();
    assert_eq!(DeckPlaybackState::Playing, clock.playback_state());
    thread::sleep(Duration::from_millis(70));
    assert!(tapped.load(Ordering::Relaxed) > paused_bytes);

    clock.stop();
    assert_eq!(DeckPlaybackState::Stopped, clock.playback_state());
}

#[test]
fn cloud_keep_alive_updates_state_safely() {
    let mut ka = CloudKeepAliveService::new();
    ka.apply(true, true);
    assert!(ka.is_keep_awake_active());
    assert!(ka.is_high_priority_active());
    ka.apply(false, false);
    assert!(!ka.is_keep_awake_active());
    assert!(!ka.is_high_priority_active());
}

#[test]
fn git_update_service_compares_versions_accurately() {
    assert!(GitUpdateService::is_newer_version("26.1125.1210", "26.1214.2103"));
    assert!(GitUpdateService::is_newer_version("26.1214.2100", "26.1214.2103"));
    assert!(GitUpdateService::is_newer_version("v26.1125.1210", "v26.1214.2103"));
    assert!(!GitUpdateService::is_newer_version("26.1214.2103", "26.1214.2103"));
    assert!(!GitUpdateService::is_newer_version("26.1214.2103", "26.1125.1210"));
    assert!(GitUpdateService::is_newer_version("26.1120.1000", "26.1123.1000"));
}

#[test]
fn git_update_service_parses_win11_and_debian_release_assets_and_skips_drafts() {
    let sample_json = r#"
    [
      {
        "tag_name": "v99.0.0",
        "name": "Draft Future Build",
        "draft": true,
        "assets": []
      },
      {
        "tag_name": "v26.1215.1000-win7",
        "name": "Win7 Legacy",
        "draft": false,
        "assets": []
      },
      {
        "tag_name": "v26.1214.2103",
        "name": "RadioApp Studio 26.1214.2103 (Rust — Win11 x64 + Debian)",
        "draft": false,
        "body": "Rust release.",
        "html_url": "https://github.com/yadielglz/radioappwin/releases/tag/v26.1214.2103",
        "published_at": "2026-12-14T23:00:00Z",
        "assets": [
          { "name": "RadioApp-26.1214.2103-Win64-Setup.msi", "url": "https://api.github.com/repos/yadielglz/radioappwin/releases/assets/101", "browser_download_url": "https://example.com/setup.msi", "size": 5500000, "content_type": "application/octet-stream" },
          { "name": "RadioApp-26.1214.2103-Win64-Portable.zip", "browser_download_url": "https://example.com/portable.zip", "size": 6600000, "content_type": "application/zip" },
          { "name": "radioapp-studio_26.1214.2103_amd64.deb", "browser_download_url": "https://example.com/app.deb", "size": 8900000, "content_type": "application/vnd.debian.binary-package" },
          { "name": "radioapp-studio-26.1214.2103-linux-amd64.tar.gz", "browser_download_url": "https://example.com/app.tar.gz", "size": 10000000, "content_type": "application/gzip" }
        ]
      }
    ]
    "#;

    let res = GitUpdateService::parse_releases_json(sample_json, "26.1125.1210");
    assert!(res.success);
    assert!(res.update_available);
    assert_eq!("26.1214.2103", res.latest_version);
    assert_eq!("RadioApp-26.1214.2103-Win64-Setup.msi", res.msi_asset.as_ref().unwrap().name);
    assert_eq!("https://api.github.com/repos/yadielglz/radioappwin/releases/assets/101", res.msi_asset.as_ref().unwrap().api_url);
    assert_eq!("RadioApp-26.1214.2103-Win64-Portable.zip", res.portable_zip_asset.as_ref().unwrap().name);
    assert_eq!("radioapp-studio_26.1214.2103_amd64.deb", res.deb_asset.as_ref().unwrap().name);
    assert_eq!("radioapp-studio-26.1214.2103-linux-amd64.tar.gz", res.linux_tar_asset.as_ref().unwrap().name);

    let up_to_date = GitUpdateService::parse_releases_json(sample_json, "26.1214.2103");
    assert!(up_to_date.success);
    assert!(!up_to_date.update_available);
}

#[test]
fn app_settings_defaults_and_version_match_v26_1214_2103() {
    let settings = AppSettings::default();
    assert!(settings.cloud_unattended_mode_enabled);
    assert!(settings.auto_fallback_to_headless_clock);
    assert!(settings.keep_system_awake_while_running);
    assert!(settings.elevate_process_priority);
    assert!(settings.auto_check_for_updates_on_startup);
    assert_eq!(AppVersionInfo::DEFAULT_GITHUB_REPOSITORY, settings.git_update_repository);
    assert_eq!("26.1214.2103", AppVersionInfo::VERSION);
    assert_eq!(TransitionMode::RadioGapless, settings.transition_mode);
    assert_eq!(1, settings.radio_id_tolerance_before_minutes);
}

#[test]
fn git_update_service_validates_msi_zip_deb_and_builds_elevated_scripts() {
    let tmp = tempfile::tempdir().unwrap();

    let bad_msi = tmp.path().join("bad.msi");
    fs::write(&bad_msi, "x".repeat(8192)).unwrap();
    let err = GitUpdateService::validate_downloaded_package(&bad_msi).unwrap_err();
    assert!(err.contains("not a valid Windows Installer"));

    let valid_msi = tmp.path().join("RadioApp-26.1214.2103-Win64-Setup.msi");
    let mut msi_bytes = vec![0u8; 8192];
    msi_bytes[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    fs::write(&valid_msi, &msi_bytes).unwrap();
    assert!(GitUpdateService::validate_downloaded_package(&valid_msi).is_ok());

    let valid_zip = tmp.path().join("RadioApp-26.1214.2103-Win64-Portable.zip");
    let mut zip_bytes = vec![0u8; 8192];
    zip_bytes[..4].copy_from_slice(b"PK\x03\x04");
    fs::write(&valid_zip, &zip_bytes).unwrap();
    assert!(GitUpdateService::validate_downloaded_package(&valid_zip).is_ok());

    let valid_deb = tmp.path().join("radioapp-studio_26.1214.2103_amd64.deb");
    let mut deb_bytes = vec![0u8; 8192];
    deb_bytes[..8].copy_from_slice(b"!<arch>\n");
    fs::write(&valid_deb, &deb_bytes).unwrap();
    assert!(GitUpdateService::validate_downloaded_package(&valid_deb).is_ok());

    let msi_script = GitUpdateService::build_msi_updater_script(
        &valid_msi.display().to_string(),
        12345,
        r"C:\Program Files\RadioApp",
        &tmp.path().display().to_string(),
    );
    assert!(msi_script.contains("-Verb RunAs"));
    assert!(msi_script.contains("/qb!"));
    assert!(msi_script.contains("/l*v"));
    assert!(msi_script.contains("last-msi-install.log"));

    let zip_script = GitUpdateService::build_zip_updater_script(
        &valid_zip.display().to_string(),
        12345,
        r"C:\Program Files\RadioApp",
        &tmp.path().display().to_string(),
    );
    assert!(zip_script.contains("Expand-Archive"));
    assert!(zip_script.contains("-Verb RunAs"));

    let deb_script = GitUpdateService::build_deb_updater_script(
        &valid_deb.display().to_string(),
        12345,
        &tmp.path().display().to_string(),
    );
    assert!(deb_script.contains("dpkg -i"));
}

#[test]
fn app_settings_service_migrates_legacy_csharp_json_and_protects_tokens() {
    let tmp = tempfile::tempdir().unwrap();
    let settings_path = tmp.path().join("settings.json");

    // Exact legacy C# v26.1124 settings.json format (PascalCase + integer enum!)
    fs::write(
        &settings_path,
        r#"{ "TransitionMode": 0, "GaplessPlaybackEnabled": true, "RadioIdMinute": 0, "RadioIdToleranceBeforeMinutes": 5 }"#,
    )
    .unwrap();

    let svc = AppSettingsService::new(Some(settings_path.clone()));
    let mut migrated = svc.load();
    assert_eq!(TransitionMode::RadioGapless, migrated.transition_mode);
    assert_eq!(1, migrated.radio_id_tolerance_before_minutes);
    assert_eq!(3, migrated.settings_schema_version);

    // Explicit user overrides after migration MUST be preserved + secrets protected on disk
    migrated.transition_mode = TransitionMode::AutoMix;
    migrated.radio_id_tolerance_before_minutes = 3;
    migrated.git_update_token = "github_pat_secret_12345".into();
    svc.save(&migrated).unwrap();

    let raw_disk = fs::read_to_string(&settings_path).unwrap();
    assert!(!raw_disk.contains("github_pat_secret_12345"));

    let reloaded = svc.load();
    assert_eq!(TransitionMode::AutoMix, reloaded.transition_mode);
    assert_eq!(3, reloaded.radio_id_tolerance_before_minutes);
    assert_eq!("github_pat_secret_12345", reloaded.git_update_token);

    let export_path = tmp.path().join("export.json");
    svc.export_backup(&reloaded, &export_path).unwrap();
    let raw_export = fs::read_to_string(&export_path).unwrap();
    assert!(!raw_export.contains("github_pat_secret_12345"));
}
