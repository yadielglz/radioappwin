use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};

use super::enums::{DeckId, ScheduleEventType, ScheduleRepeatMode, StreamServerType};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ScheduleItem {
    pub id: i32,
    pub title: String,
    pub event_type: ScheduleEventType,
    pub file_path: String,
    pub scheduled_at: NaiveDateTime,
    pub repeat_interval_secs: Option<i64>,
    pub repeat_mode: ScheduleRepeatMode,
    pub tolerance_before_minutes: i32,
    pub tolerance_after_minutes: i32,
    pub is_main: bool,
    pub enabled: bool,
    pub target_deck: DeckId,
    pub is_folder_source: bool,
    pub block_duration_minutes: i32,
    pub playset_id: Option<i32>,
}

impl Default for ScheduleItem {
    fn default() -> Self {
        Self {
            id: 0,
            title: String::new(),
            event_type: ScheduleEventType::Sweep,
            file_path: String::new(),
            scheduled_at: chrono::Local::now().naive_local(),
            repeat_interval_secs: None,
            repeat_mode: ScheduleRepeatMode::None,
            tolerance_before_minutes: 0,
            tolerance_after_minutes: 2,
            is_main: false,
            enabled: true,
            target_deck: DeckId::A,
            is_folder_source: false,
            block_duration_minutes: 60,
            playset_id: None,
        }
    }
}

impl ScheduleItem {
    pub fn source_summary(&self) -> String {
        if let Some(pid) = self.playset_id {
            if pid > 0 {
                return format!("Playset #{pid}");
            }
        }
        self.file_path.clone()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub device_number: i32,
    pub name: String,
}

impl AudioDeviceInfo {
    pub fn display_name(&self) -> String {
        if self.device_number >= 0 {
            format!("{} ({})", self.name, self.device_number)
        } else {
            self.name.clone()
        }
    }
}

#[derive(Debug, Clone)]
pub struct ImportOptions {
    pub category: String,
    pub tags: String,
    pub use_inferred_category: bool,
    pub analyze_after_import: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            category: "Music".to_string(),
            tags: String::new(),
            use_inferred_category: false,
            analyze_after_import: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct StreamConfig {
    pub server_type: StreamServerType,
    pub host: String,
    pub port: u16,
    pub mount: String,
    pub username: String,
    pub password: String,
    pub bitrate: u16,
    pub shoutcast_stream_id: i32,
    pub station_name: String,
    pub station_genre: String,
    pub station_url: String,
    pub station_description: String,
    pub push_track_metadata: bool,
    pub metadata_format: String,
    pub auto_reconnect_enabled: bool,
}

impl Default for StreamConfig {
    fn default() -> Self {
        Self {
            server_type: StreamServerType::Icecast,
            host: "localhost".to_string(),
            port: 8000,
            mount: "radio".to_string(),
            username: "source".to_string(),
            password: String::new(),
            bitrate: 128,
            shoutcast_stream_id: 1,
            station_name: "RadioApp Studio".to_string(),
            station_genre: "Radio".to_string(),
            station_url: "https://radioapp.local".to_string(),
            station_description: "Live Broadcast via RadioApp Studio".to_string(),
            push_track_metadata: true,
            metadata_format: "{artist} - {title}".to_string(),
            auto_reconnect_enabled: true,
        }
    }
}

impl StreamConfig {
    pub fn full_path(&self) -> String {
        let trimmed = self.mount.trim().trim_start_matches('/');
        if trimmed.is_empty() {
            "/".to_string()
        } else {
            format!("/{trimmed}")
        }
    }
}
