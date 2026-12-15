use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use super::enums::{PlaysetKind, TransitionMode};
use super::library::format_duration_secs;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Playset {
    pub id: i32,
    pub name: String,
    pub description: String,
    pub kind: PlaysetKind,
    pub accent_color: String,
    pub transition_mode_override: Option<TransitionMode>,
    pub rule_json: String,
    pub created_at_utc: DateTime<Utc>,
    pub updated_at_utc: DateTime<Utc>,
    #[serde(skip)]
    pub track_count: usize,
    #[serde(skip)]
    pub total_duration: Duration,
}

impl Default for Playset {
    fn default() -> Self {
        let now = Utc::now();
        Self {
            id: 0,
            name: String::new(),
            description: String::new(),
            kind: PlaysetKind::Manual,
            accent_color: "#0284C7".to_string(),
            transition_mode_override: None,
            rule_json: String::new(),
            created_at_utc: now,
            updated_at_utc: now,
            track_count: 0,
            total_duration: Duration::ZERO,
        }
    }
}

impl Playset {
    pub fn kind_label(&self) -> &'static str {
        if self.kind == PlaysetKind::SmartRule {
            "SMART"
        } else {
            "SET"
        }
    }

    pub fn summary_text(&self) -> String {
        format!(
            "{} tracks • {}",
            self.track_count,
            format_duration_secs(self.total_duration.as_secs_f64())
        )
    }

    pub fn parse_rule(&self) -> SmartPlaysetRule {
        if self.rule_json.trim().is_empty() {
            return SmartPlaysetRule::default();
        }
        serde_json::from_str(&self.rule_json).unwrap_or_default()
    }

    pub fn set_rule(&mut self, rule: &SmartPlaysetRule) {
        self.rule_json = serde_json::to_string(rule).unwrap_or_default();
        self.updated_at_utc = Utc::now();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct PlaysetEntry {
    pub id: i32,
    pub playset_id: i32,
    pub library_item_id: i32,
    pub sort_order: i32,
    pub custom_transition_ms: Option<i32>,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct SmartPlaysetRule {
    pub category_filter: String,
    pub required_tags: String,
    pub any_tags: String,
    pub excluded_tags: String,
    pub min_bpm: Option<f64>,
    pub max_bpm: Option<f64>,
    pub min_duration_seconds: Option<i32>,
    pub max_duration_seconds: Option<i32>,
    pub folder_contains: String,
    pub only_never_played: bool,
    pub not_played_within_hours: Option<i32>,
    pub sort_by: String,
    pub max_tracks: i32,
}

impl Default for SmartPlaysetRule {
    fn default() -> Self {
        Self {
            category_filter: String::new(),
            required_tags: String::new(),
            any_tags: String::new(),
            excluded_tags: String::new(),
            min_bpm: None,
            max_bpm: None,
            min_duration_seconds: None,
            max_duration_seconds: None,
            folder_contains: String::new(),
            only_never_played: false,
            not_played_within_hours: None,
            sort_by: "Title".to_string(),
            max_tracks: 200,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct PersistedQueueItem {
    pub id: i32,
    pub sort_order: i32,
    pub library_item_id: Option<i32>,
    pub file_path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub category: String,
    pub duration_ticks: i64,
    pub is_auto_dj: bool,
    pub source_playset_id: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct CartPadConfig {
    pub slot_index: usize,
    pub label: String,
    pub file_path: String,
    pub color_hex: String,
    pub duck_music: bool,
    pub duck_db: f64,
    pub volume: f64,
}

impl Default for CartPadConfig {
    fn default() -> Self {
        Self {
            slot_index: 0,
            label: String::new(),
            file_path: String::new(),
            color_hex: "#8B5CF6".to_string(),
            duck_music: true,
            duck_db: -9.0,
            volume: 1.0,
        }
    }
}

impl CartPadConfig {
    pub fn hotkey(&self) -> String {
        format!("F{}", self.slot_index + 1)
    }

    pub fn create_defaults() -> Vec<CartPadConfig> {
        let labels = [
            "STATION ID",
            "SWEEPER 1",
            "SWEEPER 2",
            "JINGLE DROP",
            "PROMO SPOT",
            "NEWS INTRO",
            "FX STINGER",
            "OUTRO BED",
        ];
        let colors = [
            "#0284C7", "#8B5CF6", "#7C3AED", "#EC4899", "#F59E0B", "#10B981", "#06B6D4", "#EF4444",
        ];
        (0..8)
            .map(|i| CartPadConfig {
                slot_index: i,
                label: labels[i].to_string(),
                file_path: String::new(),
                color_hex: colors[i].to_string(),
                duck_music: true,
                duck_db: -9.0,
                volume: 1.0,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct HourlyTagRuleItem {
    pub start_time: String,
    pub end_time: String,
    pub tag: String,
}

impl Default for HourlyTagRuleItem {
    fn default() -> Self {
        Self {
            start_time: "06:00".to_string(),
            end_time: "12:00".to_string(),
            tag: String::new(),
        }
    }
}
