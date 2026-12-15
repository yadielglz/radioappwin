use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDateTime, Timelike, Utc, Weekday};
use radioapp_core::audio::*;
use radioapp_core::data::*;
use radioapp_core::models::*;
use radioapp_core::services::*;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use walkdir::WalkDir;

use crate::engine::{AudioPlaybackEngine, EngineEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceTab {
    Console,
    Library,
    Schedule,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSubTab {
    GeneralCloud,
    SweepersAndIds,
    AudioAndTransitions,
    Streaming,
    Updates,
    Diagnostics,
}

#[derive(Debug, Clone)]
pub struct QueueEntry {
    pub item: LibraryItem,
    pub is_auto_dj: bool,
    pub is_projected_station_id: bool,
    pub is_projected_sweeper: bool,
    pub is_overlay_sweeper: bool,
    pub assigned_rotation_key: String,
    pub projected_air_time: Option<NaiveDateTime>,
    pub cue_badge: String,
    pub source_label: String,
}

pub enum BgResult {
    TrackAnalyzed {
        id: i32,
        result: TrackAnalysisResult,
    },
    UpdateChecked(UpdateCheckResult),
    UpdateDownloaded(Result<PathBuf, String>),
    LocalGitChecked(LocalGitSyncResult),
    StreamConnectResult(Result<(), String>),
    StreamTestResult((bool, String)),
}

/// Complete RadioApp Studio state & broadcast automation controller.
pub struct StudioState {
    pub db: RadioDatabase,
    pub settings_service: AppSettingsService,
    pub playset_service: PlaysetService,
    pub rotation_service: RotationService,
    pub keep_alive: CloudKeepAliveService,
    pub engine: Arc<AudioPlaybackEngine>,

    pub settings: AppSettings,
    pub library: Vec<LibraryItem>,
    pub playsets: Vec<Playset>,
    pub schedules: Vec<ScheduleItem>,
    pub queue: Vec<QueueEntry>,
    pub current_track: Option<LibraryItem>,
    pub current_album_art_bytes: Option<Vec<u8>>,
    pub next_transition_summary: String,
    pub status_banner: String,
    pub active_rotation_summary: String,
    pub station_id_status_summary: String,
    pub sweeper_pool_diag: CuePoolDiagnostics,
    pub station_id_pool_diag: CuePoolDiagnostics,
    pub output_devices: Vec<AudioDeviceInfo>,

    // Navigation & UI state
    pub active_tab: WorkspaceTab,
    pub settings_sub_tab: SettingsSubTab,
    pub library_search: String,
    pub library_category_filter: String,
    pub selected_library_id: Option<i32>,
    pub selected_playset_id: Option<i32>,
    pub selected_rotation_day: Weekday,
    pub selected_rotation_block_id: Option<String>,
    pub selected_schedule_id: Option<i32>,
    pub selected_queue_index: Option<usize>,
    pub editing_cart_pad_index: Option<usize>,
    pub new_playset_name: String,
    pub new_playset_smart: bool,
    pub auto_start_os_enabled: bool,

    // Automation state
    pub songs_since_last_sweeper: i32,
    pub target_sweeper_interval: i32,
    pub last_sweeper_played_utc: Option<chrono::DateTime<Utc>>,
    pub last_served_id_bucket: Option<NaiveDateTime>,
    pub last_auto_dj_hour: u32,
    pub sweeper_pool_cursor: usize,
    pub sweeper_projection_dirty: bool,
    pub fired_schedule_keys: HashSet<String>,
    pub last_automation_tick: Instant,
    pub last_stream_reconnect_attempt: Option<Instant>,
    pub manual_tempo: f64,
    pub stream_status_text: String,
    pub stream_test_status: String,

    // Updates
    pub update_result: Option<UpdateCheckResult>,
    pub update_status_text: String,
    pub update_busy: bool,
    pub local_git_status: String,
    pub analysis_in_progress: bool,
    pub request_exit_for_update: bool,

    // Background worker channel
    bg_tx: Sender<BgResult>,
    bg_rx: Receiver<BgResult>,
}

impl StudioState {
    pub fn initialize() -> Self {
        let db = RadioDatabase::open_default().unwrap_or_else(|e| {
            log_error("DB", &format!("Fallback to local db: {e}"));
            RadioDatabase::open("radioapp.db").expect("open fallback db")
        });
        let settings_service = AppSettingsService::new(None);
        let settings = settings_service.load();
        let playset_service = PlaysetService::new(db.clone());
        let rotation_service = RotationService::new(None);
        let mut keep_alive = CloudKeepAliveService::new();
        keep_alive.apply(
            settings.keep_system_awake_while_running,
            settings.elevate_process_priority,
        );

        let engine = Arc::new(AudioPlaybackEngine::new());
        engine.apply_settings(&settings, None);

        let library = db.load_all_library_items().unwrap_or_default();
        let playsets = playset_service
            .get_all_playsets(&library)
            .unwrap_or_default();
        let schedules = db.load_all_schedules().unwrap_or_default();
        let output_devices = AudioPlaybackEngine::get_output_devices();

        let last_served_id_bucket = if !settings.last_served_radio_id_hour_bucket.trim().is_empty()
        {
            parse_naive_datetime(&settings.last_served_radio_id_hour_bucket)
        } else {
            None
        };

        let sweeper_pool_diag = Self::compute_sweeper_diag(&library, &settings);
        let station_id_pool_diag = Self::compute_id_diag(&library, &settings);

        let (bg_tx, bg_rx) = mpsc::channel();
        let now_local = Local::now().naive_local();
        let active_rot = RotationService::resolve_active_rotation(&settings, now_local, Some(&playsets));

        let mut state = Self {
            db,
            settings_service,
            playset_service,
            rotation_service,
            keep_alive,
            engine,
            settings: settings.clone(),
            library,
            playsets,
            schedules,
            queue: Vec::new(),
            current_track: None,
            current_album_art_bytes: None,
            next_transition_summary: "Radio Gapless Ready".to_string(),
            status_banner: format!("RadioApp Studio v{} Ready (Rust Native Engine)", AppVersionInfo::VERSION),
            active_rotation_summary: active_rot.description,
            station_id_status_summary: "Station IDs idle".to_string(),
            sweeper_pool_diag,
            station_id_pool_diag,
            output_devices,
            active_tab: WorkspaceTab::Console,
            settings_sub_tab: SettingsSubTab::GeneralCloud,
            library_search: String::new(),
            library_category_filter: "All".to_string(),
            selected_library_id: None,
            selected_playset_id: None,
            selected_rotation_day: now_local.weekday(),
            selected_rotation_block_id: None,
            selected_schedule_id: None,
            selected_queue_index: None,
            editing_cart_pad_index: None,
            new_playset_name: String::new(),
            new_playset_smart: false,
            auto_start_os_enabled: is_auto_start_enabled(),
            songs_since_last_sweeper: 0,
            target_sweeper_interval: {
                let hi = settings.sweeper_max_songs.max(1);
                settings.sweeper_min_songs.clamp(1, hi)
            },
            last_sweeper_played_utc: None,
            last_served_id_bucket,
            last_auto_dj_hour: now_local.hour(),
            sweeper_pool_cursor: 0,
            sweeper_projection_dirty: true,
            fired_schedule_keys: HashSet::new(),
            last_automation_tick: Instant::now(),
            last_stream_reconnect_attempt: None,
            manual_tempo: 1.0,
            stream_status_text: "OFF AIR — Connect".to_string(),
            stream_test_status: String::new(),
            update_result: None,
            update_status_text: format!("Running v{}", AppVersionInfo::VERSION),
            update_busy: false,
            local_git_status: String::new(),
            analysis_in_progress: false,
            request_exit_for_update: false,
            bg_tx,
            bg_rx,
        };

        // Restore persisted queue if enabled (skip stale auto-projected sweepers so live policy re-projects cleanly)
        if state.settings.restore_queue_on_startup {
            let restored = state.playset_service.load_persisted_queue(&state.library);
            for (item, is_auto) in restored {
                let badge = state.resolve_cue_badge(&item, false);
                if is_auto && (badge == "SWP" || badge == "OVL") {
                    continue;
                }
                state.queue.push(QueueEntry {
                    item,
                    is_auto_dj: is_auto,
                    is_projected_station_id: is_auto && badge == "ID",
                    is_projected_sweeper: false,
                    is_overlay_sweeper: false,
                    assigned_rotation_key: String::new(),
                    projected_air_time: None,
                    cue_badge: badge,
                    source_label: if is_auto { "Auto-DJ".into() } else { "Queued".into() },
                });
            }
        }

        if state.settings.auto_dj_enabled {
            state.ensure_auto_dj_queue();
        }
        state.recalculate_projected_times();
        state.preload_next_from_queue();

        if state.settings.auto_connect_stream_on_startup {
            state.connect_stream();
        }
        if state.settings.auto_start_playback_on_startup {
            state.start_or_resume_playback();
        }
        if state.settings.auto_check_for_updates_on_startup {
            state.check_for_updates_async();
        }

        state
    }

    pub fn update_per_frame(&mut self) {
        // Drain audio engine events
        for ev in self.engine.poll_events() {
            match ev {
                EngineEvent::PreloadedTrackStarted {
                    file_path,
                    plan_summary,
                } => {
                    self.on_preloaded_track_started(&file_path, plan_summary);
                }
                EngineEvent::TrackEnded => {
                    self.advance_to_next_in_queue();
                }
                EngineEvent::PlaybackFailed(msg) => {
                    self.status_banner = msg;
                }
                EngineEvent::StreamFailed(msg) => {
                    self.status_banner = format!("Stream interrupted: {msg}");
                    self.stream_status_text = "STREAM LOST".to_string();
                }
                EngineEvent::ClockStatusChanged { label } => {
                    self.status_banner = format!("Audio Output: {label}");
                }
            }
        }

        // Drain background worker results
        while let Ok(res) = self.bg_rx.try_recv() {
            match res {
                BgResult::TrackAnalyzed { id, result } => {
                    if let Some(item) = self.library.iter_mut().find(|i| i.id == id) {
                        result.apply_to(item);
                        let _ = self.db.upsert_library_item(item);
                        if self.current_track.as_ref().map(|c| c.id) == Some(id) {
                            self.current_track = Some(item.clone());
                        }
                    }
                    self.analysis_in_progress = false;
                    self.refresh_imaging_diagnostics();
                }
                BgResult::UpdateChecked(check) => {
                    self.update_busy = false;
                    self.update_status_text = check.message.clone();
                    self.update_result = Some(check);
                }
                BgResult::UpdateDownloaded(Ok(path)) => {
                    self.update_busy = false;
                    self.update_status_text = format!("Installing {}...", path.display());
                    self.persist_queue_now();
                    self.engine.streaming.disconnect();
                    self.engine.stop();
                    let install_dir = std::env::current_exe()
                        .ok()
                        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                        .unwrap_or_else(|| PathBuf::from("."));
                    match GitUpdateService::launch_downloaded_update(
                        &path,
                        std::process::id(),
                        &install_dir,
                    ) {
                        Ok(()) => {
                            self.request_exit_for_update = true;
                        }
                        Err(e) => {
                            self.update_status_text = format!("Update launch failed: {e}");
                        }
                    }
                }
                BgResult::UpdateDownloaded(Err(e)) => {
                    self.update_busy = false;
                    self.update_status_text = format!("Download failed: {e}");
                }
                BgResult::LocalGitChecked(res) => {
                    self.local_git_status = res.summary;
                }
                BgResult::StreamConnectResult(Ok(())) => {
                    self.status_banner = "Live broadcast stream connected!".to_string();
                    if let Some(cur) = &self.current_track {
                        self.push_now_playing_metadata(cur);
                    }
                }
                BgResult::StreamConnectResult(Err(e)) => {
                    self.status_banner = format!("Stream connect failed: {e}");
                    self.stream_status_text = "OFF AIR — Connect".to_string();
                }
                BgResult::StreamTestResult((_, msg)) => {
                    self.stream_test_status = msg;
                }
            }
        }

        // Update live stream pill & transition summary
        if self.engine.streaming.is_connected() {
            self.stream_status_text = self.engine.streaming.connection_summary();
        } else if !self.stream_status_text.starts_with("Connecting") {
            self.stream_status_text = "OFF AIR — Connect".to_string();
        }

        if let Some(plan) = self.engine.planned_next_transition() {
            self.next_transition_summary = plan.human_summary;
        }

        // 1-second broadcast automation heartbeat
        if self.last_automation_tick.elapsed() >= Duration::from_secs(1) {
            self.last_automation_tick = Instant::now();
            self.tick_automation();
        }
    }

    pub fn save_settings(&mut self) {
        self.settings.sweeper_max_songs = self.settings.sweeper_max_songs.clamp(1, 30);
        self.settings.sweeper_min_songs = self
            .settings
            .sweeper_min_songs
            .clamp(1, self.settings.sweeper_max_songs);
        self.target_sweeper_interval = self
            .target_sweeper_interval
            .clamp(self.settings.sweeper_min_songs, self.settings.sweeper_max_songs);

        self.engine.apply_settings(&self.settings, None);
        self.keep_alive.apply(
            self.settings.keep_system_awake_while_running,
            self.settings.elevate_process_priority,
        );
        if let Err(e) = self.settings_service.save(&self.settings) {
            self.status_banner = format!("Failed saving settings: {e}");
        } else {
            self.status_banner = "Settings saved & applied live.".to_string();
        }
        self.refresh_imaging_diagnostics();
        self.sweeper_projection_dirty = true;
        if self.settings.auto_dj_enabled {
            self.ensure_auto_dj_queue();
        } else {
            self.reproject_sweepers_now();
        }
        self.recalculate_projected_times();
        self.preload_next_from_queue();
    }

    pub fn refresh_imaging_diagnostics(&mut self) {
        self.sweeper_pool_diag = Self::compute_sweeper_diag(&self.library, &self.settings);
        self.station_id_pool_diag = Self::compute_id_diag(&self.library, &self.settings);
    }

    fn compute_sweeper_diag(library: &[LibraryItem], settings: &AppSettings) -> CuePoolDiagnostics {
        ImagingPolicyService::evaluate_cue_pool(
            library,
            &settings.sweeper_folder,
            &settings.sweeper_category_names,
            settings.sweeper_min_duration_seconds,
            settings.sweeper_max_duration_seconds,
            false,
            Some(&settings.radio_id_folder),
            Some(&settings.radio_id_category_names),
        )
    }

    fn compute_id_diag(library: &[LibraryItem], settings: &AppSettings) -> CuePoolDiagnostics {
        ImagingPolicyService::evaluate_cue_pool(
            library,
            &settings.radio_id_folder,
            &settings.radio_id_category_names,
            settings.radio_id_min_duration_seconds,
            settings.radio_id_max_duration_seconds,
            true,
            Some(&settings.sweeper_folder),
            Some(&settings.sweeper_category_names),
        )
    }

    pub fn start_or_resume_playback(&mut self) {
        if self.current_track.is_none() {
            if !self.queue.is_empty() {
                self.advance_to_next_in_queue();
                return;
            }
            if self.settings.auto_dj_enabled {
                self.ensure_auto_dj_queue();
                if !self.queue.is_empty() {
                    self.advance_to_next_in_queue();
                    return;
                }
            }
            if let Some(first) = self.library.first().cloned() {
                self.load_and_play_item(first);
            }
            return;
        }
        self.engine.play();
    }

    pub fn toggle_play_pause(&mut self) {
        match self.engine.playback_state() {
            DeckPlaybackState::Playing => self.engine.pause(),
            DeckPlaybackState::Paused => self.engine.play(),
            DeckPlaybackState::Stopped => self.start_or_resume_playback(),
        }
    }

    pub fn load_and_play_item(&mut self, item: LibraryItem) {
        if let Err(e) = self.engine.load_track(&item) {
            self.status_banner = format!("Load failed: {e}");
            log_warn("Playback", &format!("Load failed for '{}': {e}", item.file_path));
            return;
        }
        self.on_track_started_on_air(&item);
        self.engine.play();
        self.preload_next_from_queue();
    }

    pub fn smooth_mix_next(&mut self) {
        if self.queue.is_empty() && self.settings.auto_dj_enabled {
            self.ensure_auto_dj_queue();
        }
        if let Some(first) = self.queue.first().cloned() {
            if self.current_track.is_some()
                && self.engine.playback_state() == DeckPlaybackState::Playing
            {
                match self.engine.trigger_manual_crossfade(Some(&first.item)) {
                    Ok(true) => return,
                    Ok(false) | Err(_) => {}
                }
            }
            self.advance_to_next_in_queue();
        }
    }

    pub fn advance_to_next_in_queue(&mut self) {
        if self.queue.is_empty() && self.settings.auto_dj_enabled {
            self.ensure_auto_dj_queue();
        }
        if self.queue.is_empty() {
            self.engine.stop();
            return;
        }
        let next = self.queue.remove(0);
        // If this was an overlay sweeper, fire it as ducked overlay and launch the song underneath!
        if next.is_overlay_sweeper && !self.queue.is_empty() {
            let _ = self.engine.play_overlay_file(
                "auto:sweeper",
                &next.item.file_path,
                1.0,
                true,
                self.settings.sweeper_overlay_duck_db,
            );
            self.last_sweeper_played_utc = Some(Utc::now());
            self.songs_since_last_sweeper = 0;
            let song = self.queue.remove(0);
            self.load_and_play_item(song.item);
        } else {
            self.load_and_play_item(next.item);
        }
        if self.settings.auto_dj_enabled {
            self.ensure_auto_dj_queue();
        }
        self.recalculate_projected_times();
        self.persist_queue_now();
    }

    fn on_preloaded_track_started(&mut self, file_path: &str, plan_summary: Option<String>) {
        if let Some(pos) = self
            .queue
            .iter()
            .position(|q| q.item.file_path.eq_ignore_ascii_case(file_path))
        {
            let started = self.queue.remove(pos);
            self.on_track_started_on_air(&started.item);
        } else if let Some(lib_item) = self
            .library
            .iter()
            .find(|i| i.file_path.eq_ignore_ascii_case(file_path))
            .cloned()
        {
            self.on_track_started_on_air(&lib_item);
        }

        if let Some(summary) = plan_summary {
            self.next_transition_summary = summary;
        }
        if self.settings.auto_dj_enabled {
            self.ensure_auto_dj_queue();
        }
        self.recalculate_projected_times();
        self.preload_next_from_queue();
        self.persist_queue_now();
    }

    fn on_track_started_on_air(&mut self, item: &LibraryItem) {
        let now_utc = Utc::now();
        let now_local = Local::now().naive_local();

        self.current_track = Some(item.clone());
        let meta = probe_audio_metadata(Path::new(&item.file_path));
        self.current_album_art_bytes = meta.album_art_bytes;

        self.rotation_service.record_played(item, Some(now_utc));
        let _ = self.db.record_library_item_played(item.id, now_utc);
        if let Some(lib_item) = self.library.iter_mut().find(|i| i.id == item.id) {
            lib_item.play_count += 1;
            lib_item.last_played_at_utc = Some(now_utc);
        }

        let effective_cat = ImagingPolicyService::resolve_effective_category(item, Some(&self.settings));
        if effective_cat.eq_ignore_ascii_case("StationId") {
            let bucket = ImagingPolicyService::resolve_station_id_hour_bucket(now_local, &self.settings);
            self.last_served_id_bucket = Some(bucket);
            self.settings.last_served_radio_id_hour_bucket =
                bucket.format("%Y-%m-%d %H:%M:%S").to_string();
            let _ = self.settings_service.save(&self.settings);
            self.songs_since_last_sweeper = 0;
            self.prune_stale_or_drifted_projected_station_ids();
        } else if effective_cat.eq_ignore_ascii_case("Sweeper") {
            self.songs_since_last_sweeper = 0;
            self.last_sweeper_played_utc = Some(now_utc);
            self.sweeper_pool_cursor = self.sweeper_pool_cursor.wrapping_add(1);
            let hi = self.settings.sweeper_max_songs.max(1);
            let lo = self.settings.sweeper_min_songs.clamp(1, hi);
            self.target_sweeper_interval = if hi > lo {
                lo + (now_utc.timestamp().unsigned_abs() as i32 % (hi - lo + 1))
            } else {
                lo
            };
        } else if RotationService::is_music_candidate(item, Some(&self.settings)) {
            self.songs_since_last_sweeper += 1;
        }
        self.sweeper_projection_dirty = true;

        self.push_now_playing_metadata(item);
        self.write_now_playing_file(item);
    }

    pub fn preload_next_from_queue(&mut self) {
        if let Some(next) = self.queue.first() {
            if !next.is_overlay_sweeper {
                if let Err(e) = self.engine.preload_next(&next.item) {
                    log_warn("Preload", &format!("Preload failed: {e}"));
                }
            }
        } else {
            self.engine.clear_next();
        }
    }

    pub fn enqueue_item(&mut self, item: LibraryItem, is_auto_dj: bool, source_label: &str) {
        let badge = self.resolve_cue_badge(&item, false);
        self.queue.push(QueueEntry {
            item,
            is_auto_dj,
            is_projected_station_id: false,
            is_projected_sweeper: false,
            is_overlay_sweeper: false,
            assigned_rotation_key: String::new(),
            projected_air_time: None,
            cue_badge: badge,
            source_label: source_label.to_string(),
        });
        self.sweeper_projection_dirty = true;
        self.reproject_sweepers_now();
        self.recalculate_projected_times();
        self.preload_next_from_queue();
        self.persist_queue_now();
    }

    pub fn enqueue_random_track(&mut self) {
        let now_local = Local::now().naive_local();
        let active_rot =
            RotationService::resolve_active_rotation(&self.settings, now_local, Some(&self.playsets));
        let ps_tracks = self.resolve_rotation_playset_tracks(&active_rot);
        let queued: Vec<LibraryItem> = self.queue.iter().map(|q| q.item.clone()).collect();
        if let Some(picked) = self.rotation_service.pick_track_for_rotation(
            &self.library,
            &self.settings,
            &active_rot,
            ps_tracks.as_deref(),
            Some(&queued),
            None,
            None,
            false,
        ) {
            self.enqueue_item(picked, false, "Auto-Pick");
        }
    }

    /// Broadcast hour back-timing to XX:59:59 + zero old-rotation spillover + next-hour lead-in + Sweeper/ID projection.
    pub fn ensure_auto_dj_queue(&mut self) {
        if !self.settings.auto_dj_enabled || self.library.is_empty() {
            return;
        }
        let now_local = Local::now().naive_local();
        let active_rot =
            RotationService::resolve_active_rotation(&self.settings, now_local, Some(&self.playsets));
        let active_key = active_rot.identity_key();
        self.active_rotation_summary = active_rot.description.clone();

        let next_hour_start = now_local
            .date()
            .and_hms_opt(now_local.hour(), 0, 0)
            .unwrap()
            + ChronoDuration::hours(1);
        let hour_end_5959 = next_hour_start - ChronoDuration::seconds(1);
        let next_hour_rot = RotationService::resolve_active_rotation(
            &self.settings,
            next_hour_start,
            Some(&self.playsets),
        );
        let next_hour_key = next_hour_rot.identity_key();
        let rotation_changes_at_top = active_key != next_hour_key;

        let (pos, dur) = self.engine.position_and_duration();
        let current_rem = dur.saturating_sub(pos);
        let mut cursor = now_local + ChronoDuration::milliseconds(current_rem.as_millis() as i64);
        for q in &self.queue {
            let ms = if q.item.duration_ms > 0 { q.item.duration_ms as i64 } else { 180_000 };
            cursor += ChronoDuration::milliseconds(ms);
        }

        // Phase 1: Fill current hour cleanly up to XX:59:59
        let target_depth = self.settings.auto_dj_queue_depth.clamp(2, 30) as usize;
        let ps_tracks = self.resolve_rotation_playset_tracks(&active_rot);
        let mut guard = 0;
        while guard < 24 {
            guard += 1;
            let fill_hour = self.settings.auto_dj_fill_current_hour;
            let rem_to_5959_secs = (hour_end_5959 - cursor).num_seconds();
            if fill_hour {
                if rem_to_5959_secs <= 15 {
                    break;
                }
            } else if self.queue.len() >= target_depth {
                break;
            }

            let queued_items: Vec<LibraryItem> = self.queue.iter().map(|q| q.item.clone()).collect();
            let rem_dur = if fill_hour {
                Some(Duration::from_secs(rem_to_5959_secs.max(0) as u64))
            } else {
                None
            };

            let picked = self.rotation_service.pick_track_for_rotation(
                &self.library,
                &self.settings,
                &active_rot,
                ps_tracks.as_deref(),
                Some(&queued_items),
                None,
                rem_dur,
                rotation_changes_at_top,
            );
            let Some(track) = picked else {
                break;
            };
            let track_ms = if track.duration_ms > 0 { track.duration_ms as i64 } else { 180_000 };
            cursor += ChronoDuration::milliseconds(track_ms);

            self.queue.push(QueueEntry {
                item: track,
                is_auto_dj: true,
                is_projected_station_id: false,
                is_projected_sweeper: false,
                is_overlay_sweeper: false,
                assigned_rotation_key: active_key.clone(),
                projected_air_time: None,
                cue_badge: String::new(),
                source_label: "Auto-DJ".to_string(),
            });
            self.sweeper_projection_dirty = true;
        }

        // Phase 2: Pre-queue 2 lead-in tracks from next hour's rotation (smooth handoff across :00!)
        let next_lead_in_count = self
            .queue
            .iter()
            .filter(|q| q.assigned_rotation_key == next_hour_key)
            .count();
        let needed_lead_in = if rotation_changes_at_top { 2usize } else { 1usize };
        if self.settings.auto_dj_fill_current_hour && next_lead_in_count < needed_lead_in {
            let next_ps = self.resolve_rotation_playset_tracks(&next_hour_rot);
            for _ in next_lead_in_count..needed_lead_in {
                let queued_items: Vec<LibraryItem> =
                    self.queue.iter().map(|q| q.item.clone()).collect();
                if let Some(track) = self.rotation_service.pick_track_for_rotation(
                    &self.library,
                    &self.settings,
                    &next_hour_rot,
                    next_ps.as_deref(),
                    Some(&queued_items),
                    None,
                    None,
                    false,
                ) {
                    self.queue.push(QueueEntry {
                        item: track,
                        is_auto_dj: true,
                        is_projected_station_id: false,
                        is_projected_sweeper: false,
                        is_overlay_sweeper: false,
                        assigned_rotation_key: next_hour_key.clone(),
                        projected_air_time: None,
                        cue_badge: String::new(),
                        source_label: format!("Next Hr ({})", next_hour_rot.source_value),
                    });
                    self.sweeper_projection_dirty = true;
                }
            }
        }

        self.project_imaging_into_queue(now_local, current_rem, &active_key, &next_hour_key, rotation_changes_at_top);
        self.recalculate_projected_times();
        self.preload_next_from_queue();
    }

    fn project_imaging_into_queue(
        &mut self,
        now_local: NaiveDateTime,
        current_rem: Duration,
        active_key: &str,
        next_hour_key: &str,
        rotation_changes_at_top: bool,
    ) {
        self.prune_stale_or_drifted_projected_station_ids();

        // 1. Project Station ID at exact rotation boundary or top-of-hour window
        let rot_boundary_idx = if rotation_changes_at_top {
            self.queue
                .iter()
                .position(|q| q.assigned_rotation_key == next_hour_key && active_key != next_hour_key)
        } else {
            None
        };

        let is_playing_id = self
            .current_track
            .as_ref()
            .map(|c| {
                ImagingPolicyService::resolve_effective_category(c, Some(&self.settings))
                    .eq_ignore_ascii_case("StationId")
            })
            .unwrap_or(false);

        let queue_items: Vec<LibraryItem> = self.queue.iter().map(|q| q.item.clone()).collect();
        let settings_ref = &self.settings;
        let decision = ImagingPolicyService::evaluate_station_id(
            now_local,
            self.last_served_id_bucket,
            settings_ref,
            current_rem,
            &queue_items,
            |i| {
                ImagingPolicyService::resolve_effective_category(i, Some(settings_ref))
                    .eq_ignore_ascii_case("StationId")
            },
            is_playing_id,
            rot_boundary_idx,
        );
        self.station_id_status_summary = decision.status_summary.clone();

        if decision.action == StationIdActionKind::InsertIntoQueue && decision.insert_index >= 0 {
            if let Some(id_item) = self.pick_random_station_id() {
                let idx = (decision.insert_index as usize).min(self.queue.len());
                self.queue.insert(
                    idx,
                    QueueEntry {
                        item: id_item,
                        is_auto_dj: true,
                        is_projected_station_id: true,
                        is_projected_sweeper: false,
                        is_overlay_sweeper: false,
                        assigned_rotation_key: String::new(),
                        projected_air_time: None,
                        cue_badge: "ID".to_string(),
                        source_label: "Station ID".to_string(),
                    },
                );
            }
        } else if decision.action == StationIdActionKind::FireHardInterruptNow {
            if let Some(id_item) = self.pick_random_station_id() {
                let _ = self.engine.trigger_manual_crossfade(Some(&id_item));
            }
        } else if decision.action == StationIdActionKind::FireOverlayNow {
            if let Some(id_item) = self.pick_random_station_id() {
                let _ = self.engine.play_overlay_file(
                    "auto:station_id",
                    &id_item.file_path,
                    1.0,
                    true,
                    self.settings.radio_id_overlay_duck_db,
                );
                let bucket = ImagingPolicyService::resolve_station_id_hour_bucket(now_local, &self.settings);
                self.last_served_id_bucket = Some(bucket);
                self.settings.last_served_radio_id_hour_bucket =
                    bucket.format("%Y-%m-%d %H:%M:%S").to_string();
                let _ = self.settings_service.save(&self.settings);
            }
        }

        // 2. Project Sweepers cleanly across the ENTIRE upcoming hour playset
        // (enforcing min/max songs, cooldown minutes, and adjacent imaging guards).
        let has_any_projected_swp = self.queue.iter().any(|q| q.is_projected_sweeper);
        if self.sweeper_projection_dirty
            || (!self.settings.sweepers_enabled && has_any_projected_swp)
            || (self.settings.sweepers_enabled
                && !has_any_projected_swp
                && !self.sweeper_pool_diag.eligible.is_empty()
                && !self.queue.is_empty())
        {
            self.reproject_sweepers_for(now_local, current_rem);
        }
    }

    pub fn reproject_sweepers_now(&mut self) {
        let now_local = Local::now().naive_local();
        let (pos, dur) = self.engine.position_and_duration();
        let current_rem = dur.saturating_sub(pos);
        self.reproject_sweepers_for(now_local, current_rem);
    }

    fn reproject_sweepers_for(&mut self, now_local: NaiveDateTime, current_rem: Duration) {
        self.sweeper_projection_dirty = false;

        // Strip previously auto-projected sweepers (keep manual sweepers & Station IDs)
        self.queue.retain(|q| !q.is_projected_sweeper);

        if !self.settings.sweepers_enabled
            || self.sweeper_pool_diag.eligible.is_empty()
            || self.queue.is_empty()
        {
            return;
        }

        let base_items: Vec<LibraryItem> = self.queue.iter().map(|q| q.item.clone()).collect();
        let is_id_flags: Vec<bool> = self
            .queue
            .iter()
            .map(|q| q.is_projected_station_id)
            .collect();
        let last_swp_local = self
            .last_sweeper_played_utc
            .map(|u| u.with_timezone(&Local).naive_local());

        let slots = ImagingPolicyService::plan_projected_sweeper_slots(
            &base_items,
            &is_id_flags,
            &self.sweeper_pool_diag.eligible,
            now_local,
            current_rem,
            self.current_track.as_ref(),
            self.songs_since_last_sweeper,
            self.target_sweeper_interval,
            last_swp_local,
            self.sweeper_pool_cursor,
            &self.settings,
        );

        // Insert in reverse index order so earlier indices stay exact
        for slot in slots.into_iter().rev() {
            if let Some(swp) = self
                .sweeper_pool_diag
                .eligible
                .get(slot.sweeper_pool_index)
                .cloned()
            {
                let insert_idx = slot.insert_before_index.min(self.queue.len());
                self.queue.insert(
                    insert_idx,
                    QueueEntry {
                        item: swp,
                        is_auto_dj: true,
                        is_projected_station_id: false,
                        is_projected_sweeper: true,
                        is_overlay_sweeper: slot.is_overlay,
                        assigned_rotation_key: String::new(),
                        projected_air_time: None,
                        cue_badge: if slot.is_overlay {
                            "OVL".into()
                        } else {
                            "SWP".into()
                        },
                        source_label: if slot.is_overlay {
                            "Sweeper Overlay".into()
                        } else {
                            "Sweeper".into()
                        },
                    },
                );
            }
        }
    }

    fn prune_stale_or_drifted_projected_station_ids(&mut self) {
        let mut seen = false;
        let served = self.last_served_id_bucket;
        let now_local = Local::now().naive_local();
        let settings_clone = self.settings.clone();
        self.queue.retain(|q| {
            if !q.is_projected_station_id {
                return true;
            }
            if seen {
                return false;
            }
            if let Some(air) = q.projected_air_time {
                let bucket = ImagingPolicyService::resolve_station_id_hour_bucket(air, &settings_clone);
                if served.map(|s| s >= bucket).unwrap_or(false) {
                    return false;
                }
                let dummy_decision = ImagingPolicyService::evaluate_station_id(
                    now_local,
                    served,
                    &settings_clone,
                    Duration::ZERO,
                    &[],
                    |_| false,
                    false,
                    None,
                );
                if !ImagingPolicyService::is_projected_time_within_station_id_window(
                    air,
                    &dummy_decision,
                    &settings_clone,
                ) {
                    return false;
                }
            }
            seen = true;
            true
        });
    }

    fn pick_random_station_id(&self) -> Option<LibraryItem> {
        let pool = &self.station_id_pool_diag.eligible;
        if pool.is_empty() {
            return None;
        }
        let idx = (Utc::now().timestamp_nanos_opt().unwrap_or(0).unsigned_abs() as usize) % pool.len();
        Some(pool[idx].clone())
    }

    pub fn recalculate_projected_times(&mut self) {
        let now = Local::now().naive_local();
        let (pos, dur) = self.engine.position_and_duration();
        let rem = dur.saturating_sub(pos);
        let mut cursor = now + ChronoDuration::milliseconds(rem.as_millis() as i64);
        for q in &mut self.queue {
            q.projected_air_time = Some(cursor);
            if !q.is_overlay_sweeper {
                let ms = if q.item.duration_ms > 0 { q.item.duration_ms as i64 } else { 180_000 };
                cursor += ChronoDuration::milliseconds(ms);
            }
        }
    }

    fn tick_automation(&mut self) {
        let now_local = Local::now().naive_local();
        let active_rot =
            RotationService::resolve_active_rotation(&self.settings, now_local, Some(&self.playsets));
        self.active_rotation_summary = active_rot.description.clone();

        // Top-of-hour rotation transition maintenance
        if now_local.hour() != self.last_auto_dj_hour {
            self.last_auto_dj_hour = now_local.hour();
            if self.settings.auto_dj_enabled {
                let active_key = active_rot.identity_key();
                // Keep manual items, projected Station ID, and pre-queued items matching the NEW active rotation!
                self.queue.retain(|q| {
                    !q.is_auto_dj
                        || q.is_projected_station_id
                        || q.assigned_rotation_key == active_key
                });
                self.ensure_auto_dj_queue();
            }
        } else if self.settings.auto_dj_enabled {
            self.ensure_auto_dj_queue();
        }

        // Silence Watchdog Failover
        if self.settings.silence_watchdog_enabled
            && self.engine.playback_state() == DeckPlaybackState::Playing
        {
            let sil = self.engine.latest_telemetry().consecutive_silence_seconds;
            if sil >= self.settings.silence_watchdog_timeout_seconds.max(3) as f64 {
                log_warn(
                    "Watchdog",
                    &format!("Dead air detected ({sil:.1}s) — advancing to next track!"),
                );
                self.engine.reset_silence_counter();
                self.advance_to_next_in_queue();
            }
        }

        // Scheduled Events evaluation
        self.evaluate_scheduled_events(now_local);

        // Stream auto-reconnect
        if self.settings.stream_auto_reconnect
            && self.stream_status_text == "STREAM LOST"
            && self
                .last_stream_reconnect_attempt
                .map(|t| t.elapsed() >= Duration::from_secs(10))
                .unwrap_or(true)
        {
            self.last_stream_reconnect_attempt = Some(Instant::now());
            self.connect_stream();
        }

        self.recalculate_projected_times();
    }

    fn evaluate_scheduled_events(&mut self, now_local: NaiveDateTime) {
        let mut to_fire = Vec::new();
        for sched in &self.schedules {
            if !sched.enabled {
                continue;
            }
            let diff_sec = (now_local - sched.scheduled_at).num_seconds();
            let before = -(sched.tolerance_before_minutes.max(0) as i64 * 60);
            let after = sched.tolerance_after_minutes.max(1) as i64 * 60;
            let matches_time = match sched.repeat_mode {
                ScheduleRepeatMode::None => diff_sec >= before && diff_sec <= after,
                ScheduleRepeatMode::Daily => {
                    let s_tod = (sched.scheduled_at.hour() * 3600 + sched.scheduled_at.minute() * 60) as i64;
                    let n_tod = (now_local.hour() * 3600 + now_local.minute() * 60 + now_local.second()) as i64;
                    let d = n_tod - s_tod;
                    d >= before && d <= after
                }
                ScheduleRepeatMode::Weekly => {
                    sched.scheduled_at.weekday() == now_local.weekday() && {
                        let s_tod = (sched.scheduled_at.hour() * 3600 + sched.scheduled_at.minute() * 60) as i64;
                        let n_tod = (now_local.hour() * 3600 + now_local.minute() * 60 + now_local.second()) as i64;
                        let d = n_tod - s_tod;
                        d >= before && d <= after
                    }
                }
                ScheduleRepeatMode::Interval => {
                    if let Some(iv) = sched.repeat_interval_secs.filter(|&v| v >= 60) {
                        diff_sec >= 0 && (diff_sec % iv) <= after
                    } else {
                        false
                    }
                }
            };

            if matches_time {
                let key = format!("{}:{}", sched.id, now_local.format("%Y%m%d%H%M"));
                if self.fired_schedule_keys.insert(key) {
                    to_fire.push(sched.clone());
                }
            }
        }

        for sched in to_fire {
            log_info("Schedule", &format!("Firing scheduled event '{}'", sched.title));
            if let Some(pid) = sched.playset_id {
                if let Some(ps) = self.playsets.iter().find(|p| p.id == pid).cloned() {
                    let tracks = self.playset_service.resolve_playset_tracks(&ps, &self.library, false);
                    for (idx, t) in tracks.into_iter().enumerate() {
                        let badge = self.resolve_cue_badge(&t, false);
                        self.queue.insert(
                            idx.min(self.queue.len()),
                            QueueEntry {
                                item: t,
                                is_auto_dj: false,
                                is_projected_station_id: false,
                                is_projected_sweeper: false,
                                is_overlay_sweeper: false,
                                assigned_rotation_key: String::new(),
                                projected_air_time: None,
                                cue_badge: badge,
                                source_label: format!("Sched: {}", sched.title),
                            },
                        );
                    }
                }
            } else if !sched.file_path.trim().is_empty() && Path::new(&sched.file_path).exists() {
                let meta = probe_audio_metadata(Path::new(&sched.file_path));
                let cat = format!("{:?}", sched.event_type);
                let item = LibraryItem {
                    file_path: sched.file_path.clone(),
                    title: if sched.title.trim().is_empty() { meta.title } else { sched.title.clone() },
                    artist: meta.artist,
                    album: meta.album,
                    category: cat,
                    duration_ms: meta.duration.as_millis() as u64,
                    ..Default::default()
                };
                let badge = self.resolve_cue_badge(&item, false);
                self.queue.insert(
                    0,
                    QueueEntry {
                        item,
                        is_auto_dj: false,
                        is_projected_station_id: false,
                        is_projected_sweeper: false,
                        is_overlay_sweeper: false,
                        assigned_rotation_key: String::new(),
                        projected_air_time: None,
                        cue_badge: badge,
                        source_label: format!("Sched: {}", sched.title),
                    },
                );
            }
            self.preload_next_from_queue();
        }
    }

    pub fn trigger_cart_pad(&mut self, slot: usize) {
        if let Some(pad) = self.settings.cart_pads.get(slot).cloned() {
            if pad.file_path.trim().is_empty() {
                self.status_banner = format!("Cart Pad F{} '{}' has no audio file assigned.", slot + 1, pad.label);
                return;
            }
            match self.engine.play_overlay_file(
                &format!("cart:{slot}"),
                &pad.file_path,
                pad.volume as f32,
                pad.duck_music,
                pad.duck_db,
            ) {
                Ok(()) => {
                    self.status_banner = format!("Fired Cart Pad F{}: {}", slot + 1, pad.label);
                }
                Err(e) => {
                    self.status_banner = format!("Cart Pad F{} error: {e}", slot + 1);
                }
            }
        }
    }

    pub fn connect_stream(&mut self) {
        let cfg = self.settings.to_stream_config();
        let streaming = Arc::clone(&self.engine.streaming);
        let tx = self.bg_tx.clone();
        self.stream_status_text = "Connecting...".to_string();
        thread::spawn(move || {
            let res = streaming.connect(cfg);
            let _ = tx.send(BgResult::StreamConnectResult(res));
        });
    }

    pub fn disconnect_stream(&mut self) {
        self.engine.streaming.disconnect();
        self.stream_status_text = "OFF AIR — Connect".to_string();
        self.status_banner = "Disconnected live stream.".to_string();
    }

    pub fn toggle_stream(&mut self) {
        if self.engine.streaming.is_connected() {
            self.disconnect_stream();
        } else {
            self.connect_stream();
        }
    }

    pub fn test_stream_connection_async(&mut self) {
        let cfg = self.settings.to_stream_config();
        let tx = self.bg_tx.clone();
        self.stream_test_status = "Testing TCP connection...".to_string();
        thread::spawn(move || {
            let res = StreamingService::test_connection(&cfg);
            let _ = tx.send(BgResult::StreamTestResult(res));
        });
    }

    pub fn import_files(&mut self, paths: Vec<PathBuf>, category: &str, tags: &str) {
        let existing: HashSet<String> = self
            .library
            .iter()
            .map(|i| i.file_path.to_ascii_lowercase())
            .collect();
        let mut added = 0usize;
        let mut to_analyze = Vec::new();

        for path in paths {
            if !is_supported_audio_file(&path) {
                continue;
            }
            let path_str = path.display().to_string();
            if existing.contains(&path_str.to_ascii_lowercase()) {
                continue;
            }
            let meta = probe_audio_metadata(&path);
            let mut item = LibraryItem {
                file_path: path_str,
                title: meta.title,
                artist: meta.artist,
                album: meta.album,
                category: category.to_string(),
                tags: tags.to_string(),
                duration_ms: meta.duration.as_millis() as u64,
                file_exists_cached: true,
                ..Default::default()
            };
            if self.db.upsert_library_item(&mut item).is_ok() {
                to_analyze.push((item.id, item.file_path.clone()));
                self.library.push(item);
                added += 1;
            }
        }

        self.library
            .sort_by(|a, b| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase()));
        self.refresh_imaging_diagnostics();
        self.status_banner = format!("Imported {added} track(s) into Library.");

        if self.settings.auto_analyze_library_in_background && !to_analyze.is_empty() {
            self.analyze_tracks_async(to_analyze);
        }
    }

    pub fn import_folder(&mut self, folder: &Path, category: &str, tags: &str) {
        let files: Vec<PathBuf> = WalkDir::new(folder)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file() && is_supported_audio_file(e.path()))
            .map(|e| e.into_path())
            .collect();
        self.import_files(files, category, tags);
    }

    pub fn analyze_tracks_async(&mut self, targets: Vec<(i32, String)>) {
        if targets.is_empty() {
            return;
        }
        self.analysis_in_progress = true;
        let silence_db = self.settings.gapless_silence_threshold_db;
        let tx = self.bg_tx.clone();
        thread::spawn(move || {
            for (id, path) in targets {
                if let Ok(result) = analyze_audio_file(Path::new(&path), silence_db) {
                    let _ = tx.send(BgResult::TrackAnalyzed { id, result });
                }
            }
        });
    }

    pub fn check_for_updates_async(&mut self) {
        self.update_busy = true;
        self.update_status_text = "Checking GitHub Releases...".to_string();
        let repo = self.settings.git_update_repository.clone();
        let token = if self.settings.git_update_token.trim().is_empty() {
            None
        } else {
            Some(self.settings.git_update_token.clone())
        };
        let tx = self.bg_tx.clone();
        thread::spawn(move || {
            let res = GitUpdateService::check_for_github_update(&repo, token.as_deref(), None);
            let _ = tx.send(BgResult::UpdateChecked(res));
        });
    }

    pub fn download_and_install_update_async(&mut self, asset: GitHubReleaseAssetInfo) {
        self.update_busy = true;
        self.update_status_text = format!("Downloading {}...", asset.name);
        let token = if self.settings.git_update_token.trim().is_empty() {
            None
        } else {
            Some(self.settings.git_update_token.clone())
        };
        let tx = self.bg_tx.clone();
        thread::spawn(move || {
            let res = GitUpdateService::download_asset(&asset, token.as_deref());
            let _ = tx.send(BgResult::UpdateDownloaded(res));
        });
    }

    pub fn check_local_git_async(&mut self) {
        let path = if self.settings.local_git_repo_path.trim().is_empty() {
            None
        } else {
            Some(self.settings.local_git_repo_path.clone())
        };
        let tx = self.bg_tx.clone();
        self.local_git_status = "Fetching local git...".to_string();
        thread::spawn(move || {
            let res = GitUpdateService::fetch_from_local_git(path.as_deref());
            let _ = tx.send(BgResult::LocalGitChecked(res));
        });
    }

    pub fn persist_queue_now(&self) {
        let items: Vec<LibraryItem> = self.queue.iter().map(|q| q.item.clone()).collect();
        let auto_indices: HashSet<usize> = self
            .queue
            .iter()
            .enumerate()
            .filter(|(_, q)| q.is_auto_dj)
            .map(|(i, _)| i)
            .collect();
        self.playset_service
            .save_persisted_queue(&items, &auto_indices);
    }

    pub fn reload_playsets(&mut self) {
        self.playsets = self
            .playset_service
            .get_all_playsets(&self.library)
            .unwrap_or_default();
    }

    pub fn resolve_rotation_playset_tracks(
        &self,
        rot: &ActiveRotationInfo,
    ) -> Option<Vec<LibraryItem>> {
        if rot.source_kind != RotationSourceKind::Playset {
            return None;
        }
        let pid = rot.playset_id?;
        let ps = self.playsets.iter().find(|p| p.id == pid)?;
        Some(
            self.playset_service
                .resolve_playset_tracks(ps, &self.library, false),
        )
    }

    pub fn playset_track_counts(&self) -> HashMap<i32, usize> {
        self.playsets
            .iter()
            .map(|p| (p.id, p.track_count))
            .collect()
    }

    fn resolve_cue_badge(&self, item: &LibraryItem, is_overlay: bool) -> String {
        let cat = ImagingPolicyService::resolve_effective_category(item, Some(&self.settings));
        if cat.eq_ignore_ascii_case("StationId") {
            "ID".to_string()
        } else if cat.eq_ignore_ascii_case("Sweeper") {
            if is_overlay { "OVL".into() } else { "SWP".into() }
        } else {
            item.queue_cue_label().to_string()
        }
    }

    fn push_now_playing_metadata(&self, item: &LibraryItem) {
        let formatted = self
            .settings
            .stream_metadata_format
            .replace("{artist}", &item.artist)
            .replace("{title}", &item.title)
            .replace("{album}", &item.album);
        let text = if formatted.trim().trim_matches('-').trim().is_empty() {
            item.title.clone()
        } else {
            formatted
        };
        let cfg = self.settings.to_stream_config();
        self.engine.streaming.update_metadata(&cfg, &text);
    }

    fn write_now_playing_file(&self, item: &LibraryItem) {
        if !self.settings.now_playing_file_export_enabled {
            return;
        }
        let path = if self.settings.now_playing_file_path.trim().is_empty() {
            default_app_data_folder().join("now_playing.txt")
        } else {
            PathBuf::from(&self.settings.now_playing_file_path)
        };
        let formatted = self
            .settings
            .now_playing_format
            .replace("{artist}", &item.artist)
            .replace("{title}", &item.title)
            .replace("{album}", &item.album);
        let _ = fs::write(path, formatted);
    }
}
