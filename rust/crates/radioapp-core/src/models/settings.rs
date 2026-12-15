use serde::{Deserialize, Serialize};

use super::enums::{
    AppVersionInfo, CrossfadeCurve, RotationSourceKind, StationIdEnforcementMode, StreamServerType,
    SweeperPlaybackMode, TransitionMode,
};
use super::playset::CartPadConfig;
use super::rotation::RotationBlock;
use super::stream_schedule::StreamConfig;

/// Full persistent station settings — 100% PascalCase JSON compatible with C# RadioApp `settings.json`!
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AppSettings {
    // General & Lifecycle
    pub auto_connect_stream_on_startup: bool,
    pub auto_start_playback_on_startup: bool,
    pub minimize_to_tray: bool,
    pub close_to_tray: bool,
    pub start_minimized_to_tray: bool,
    pub restore_queue_on_startup: bool,

    // Cloud PC / Unattended RDP Continuity
    pub cloud_unattended_mode_enabled: bool,
    pub auto_fallback_to_headless_clock: bool,
    pub keep_system_awake_while_running: bool,
    pub elevate_process_priority: bool,

    // Git / GitHub Self-Updater
    pub git_update_repository: String,
    pub git_update_token: String,
    pub git_update_token_encrypted: String,
    pub auto_check_for_updates_on_startup: bool,
    pub local_git_repo_path: String,

    // Library & Analysis
    pub enable_library_background_refresh: bool,
    pub auto_analyze_library_in_background: bool,
    pub watched_library_folders: Vec<String>,

    // Sweepers & Station IDs — Thresholds & Enforcement
    pub sweepers_enabled: bool,
    pub sweeper_folder: String,
    pub sweeper_min_songs: i32,
    pub sweeper_max_songs: i32,
    pub sweeper_min_duration_seconds: f64,
    pub sweeper_max_duration_seconds: f64,
    pub sweeper_min_cooldown_minutes: f64,
    pub sweeper_playback_mode: SweeperPlaybackMode,
    pub sweeper_intro_overlay_enabled: bool,
    pub sweeper_overlay_duck_db: f64,
    pub sweeper_avoid_adjacent_imaging: bool,
    pub sweeper_category_names: String,

    pub radio_ids_enabled: bool,
    pub radio_id_folder: String,
    pub radio_id_minute: i32,
    pub radio_id_tolerance_before_minutes: i32,
    pub radio_id_tolerance_after_minutes: i32,
    pub radio_id_min_duration_seconds: f64,
    pub radio_id_max_duration_seconds: f64,
    pub radio_id_enforcement_mode: StationIdEnforcementMode,
    pub radio_id_overlay_duck_db: f64,
    pub radio_id_category_names: String,
    pub last_served_radio_id_hour_bucket: String,

    pub settings_schema_version: i32,

    // Gapless Radio Station & Smart Transition Engine
    pub gapless_playback_enabled: bool,
    pub transition_mode: TransitionMode,
    pub crossfade_curve: CrossfadeCurve,
    pub auto_mix_max_tempo_stretch_percent: f64,
    pub auto_mix_bass_swap_enabled: bool,
    pub auto_mix_bass_swap_hz: f64,
    pub classic_crossfade_ms: i32,
    pub manual_skip_crossfade_ms: i32,
    pub commercial_gapless_ms: i32,
    pub gapless_silence_threshold_db: f64,
    pub gapless_silence_hold_milliseconds: i32,
    pub gapless_scan_window_seconds: f64,

    // Auto-DJ & Visual Rotation Manager
    pub auto_dj_enabled: bool,
    pub auto_dj_fill_current_hour: bool,
    pub auto_dj_queue_depth: i32,
    pub rotation_default_source_kind: RotationSourceKind,
    pub auto_dj_default_tag: String,
    pub rotation_default_playset_id: Option<i32>,
    pub auto_dj_hourly_tag_rules: String,
    pub rotation_blocks: Vec<RotationBlock>,
    pub auto_dj_artist_separation_minutes: i32,
    pub auto_dj_track_separation_hours: i32,
    pub auto_dj_commercial_interval_songs: i32,

    // Watchdog & Top-of-Hour
    pub silence_watchdog_enabled: bool,
    pub silence_watchdog_timeout_seconds: i32,
    pub silence_watchdog_threshold_db: f64,
    pub emergency_fallback_playset_id: Option<i32>,

    pub top_of_hour_sync_enabled: bool,
    pub top_of_hour_target_minute: i32,

    // Metadata Export
    pub now_playing_file_export_enabled: bool,
    pub now_playing_file_path: String,
    pub now_playing_format: String,

    // Audio Devices, Routing & Broadcast DSP
    pub output_device_number: i32,
    pub pfl_output_device_number: i32,
    pub input_device_number: i32,
    pub local_monitor_volume: f64,
    pub local_monitor_muted: bool,
    pub broadcast_master_gain_db: f64,
    pub mic_talk_over_enabled: bool,
    pub mic_duck_db: f64,

    pub audio_normalization_enabled: bool,
    pub normalization_target_db: f64,
    pub normalization_max_gain_db: f64,
    pub true_peak_ceiling_db: f64,
    pub audio_limiter_enabled: bool,

    // Stream Publishing
    pub stream_server_type: StreamServerType,
    pub stream_host: String,
    pub stream_port: u16,
    pub stream_mount: String,
    pub stream_username: String,
    pub stream_password: String,
    pub stream_password_encrypted: String,
    pub stream_bitrate: u16,
    pub stream_shoutcast_stream_id: i32,
    pub stream_station_name: String,
    pub stream_station_genre: String,
    pub stream_station_url: String,
    pub stream_station_description: String,
    pub stream_push_metadata: bool,
    pub stream_metadata_format: String,
    pub stream_auto_reconnect: bool,

    // Cartwall Pads
    pub cart_pads: Vec<CartPadConfig>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_connect_stream_on_startup: false,
            auto_start_playback_on_startup: false,
            minimize_to_tray: true,
            close_to_tray: true,
            start_minimized_to_tray: false,
            restore_queue_on_startup: true,

            cloud_unattended_mode_enabled: true,
            auto_fallback_to_headless_clock: true,
            keep_system_awake_while_running: true,
            elevate_process_priority: true,

            git_update_repository: AppVersionInfo::DEFAULT_GITHUB_REPOSITORY.to_string(),
            git_update_token: String::new(),
            git_update_token_encrypted: String::new(),
            auto_check_for_updates_on_startup: true,
            local_git_repo_path: String::new(),

            enable_library_background_refresh: true,
            auto_analyze_library_in_background: true,
            watched_library_folders: Vec::new(),

            sweepers_enabled: false,
            sweeper_folder: String::new(),
            sweeper_min_songs: 3,
            sweeper_max_songs: 6,
            sweeper_min_duration_seconds: 1.0,
            sweeper_max_duration_seconds: 15.0,
            sweeper_min_cooldown_minutes: 4.0,
            sweeper_playback_mode: SweeperPlaybackMode::QueueBetweenTracks,
            sweeper_intro_overlay_enabled: true,
            sweeper_overlay_duck_db: -9.0,
            sweeper_avoid_adjacent_imaging: true,
            sweeper_category_names: "Sweeper,Sweep,Jingle".to_string(),

            radio_ids_enabled: false,
            radio_id_folder: String::new(),
            radio_id_minute: 0,
            radio_id_tolerance_before_minutes: 1,
            radio_id_tolerance_after_minutes: 5,
            radio_id_min_duration_seconds: 1.5,
            radio_id_max_duration_seconds: 20.0,
            radio_id_enforcement_mode: StationIdEnforcementMode::HardInterruptAtDeadline,
            radio_id_overlay_duck_db: -10.0,
            radio_id_category_names: "StationId,Station ID,ID".to_string(),
            last_served_radio_id_hour_bucket: String::new(),

            settings_schema_version: 0,

            gapless_playback_enabled: true,
            transition_mode: TransitionMode::RadioGapless,
            crossfade_curve: CrossfadeCurve::EqualPower,
            auto_mix_max_tempo_stretch_percent: 6.0,
            auto_mix_bass_swap_enabled: true,
            auto_mix_bass_swap_hz: 180.0,
            classic_crossfade_ms: 3000,
            manual_skip_crossfade_ms: 650,
            commercial_gapless_ms: 120,
            gapless_silence_threshold_db: -42.0,
            gapless_silence_hold_milliseconds: 650,
            gapless_scan_window_seconds: 25.0,

            auto_dj_enabled: false,
            auto_dj_fill_current_hour: true,
            auto_dj_queue_depth: 8,
            rotation_default_source_kind: RotationSourceKind::AllMusic,
            auto_dj_default_tag: String::new(),
            rotation_default_playset_id: None,
            auto_dj_hourly_tag_rules: String::new(),
            rotation_blocks: Vec::new(),
            auto_dj_artist_separation_minutes: 45,
            auto_dj_track_separation_hours: 2,
            auto_dj_commercial_interval_songs: 6,

            silence_watchdog_enabled: true,
            silence_watchdog_timeout_seconds: 6,
            silence_watchdog_threshold_db: -50.0,
            emergency_fallback_playset_id: None,

            top_of_hour_sync_enabled: true,
            top_of_hour_target_minute: 0,

            now_playing_file_export_enabled: true,
            now_playing_file_path: String::new(),
            now_playing_format: "{artist} - {title}".to_string(),

            output_device_number: -1,
            pfl_output_device_number: -1,
            input_device_number: -1,
            local_monitor_volume: 0.85,
            local_monitor_muted: false,
            broadcast_master_gain_db: 0.0,
            mic_talk_over_enabled: false,
            mic_duck_db: -12.0,

            audio_normalization_enabled: true,
            normalization_target_db: -14.0,
            normalization_max_gain_db: 9.0,
            true_peak_ceiling_db: -1.0,
            audio_limiter_enabled: true,

            stream_server_type: StreamServerType::Icecast,
            stream_host: "localhost".to_string(),
            stream_port: 8000,
            stream_mount: "radio".to_string(),
            stream_username: "source".to_string(),
            stream_password: String::new(),
            stream_password_encrypted: String::new(),
            stream_bitrate: 128,
            stream_shoutcast_stream_id: 1,
            stream_station_name: "RadioApp Studio".to_string(),
            stream_station_genre: "Radio".to_string(),
            stream_station_url: "https://radioapp.local".to_string(),
            stream_station_description: "Live Broadcast via RadioApp Studio".to_string(),
            stream_push_metadata: true,
            stream_metadata_format: "{artist} - {title}".to_string(),
            stream_auto_reconnect: true,

            cart_pads: CartPadConfig::create_defaults(),
        }
    }
}

impl AppSettings {
    pub fn to_stream_config(&self) -> StreamConfig {
        StreamConfig {
            server_type: self.stream_server_type,
            host: self.stream_host.clone(),
            port: self.stream_port,
            mount: self.stream_mount.clone(),
            username: self.stream_username.clone(),
            password: self.stream_password.clone(),
            bitrate: self.stream_bitrate,
            shoutcast_stream_id: self.stream_shoutcast_stream_id,
            station_name: self.stream_station_name.clone(),
            station_genre: self.stream_station_genre.clone(),
            station_url: self.stream_station_url.clone(),
            station_description: self.stream_station_description.clone(),
            push_track_metadata: self.stream_push_metadata,
            metadata_format: self.stream_metadata_format.clone(),
            auto_reconnect_enabled: self.stream_auto_reconnect,
        }
    }
}
