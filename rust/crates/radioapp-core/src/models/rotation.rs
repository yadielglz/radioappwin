use chrono::{NaiveDateTime, Weekday};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::enums::{RotationDayMask, RotationSourceKind};
use super::library::LibraryItem;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct RotationBlock {
    pub id: String,
    pub name: String,
    pub start_time: String,
    pub end_time: String,
    pub days_mask: RotationDayMask,
    pub source_kind: RotationSourceKind,
    pub source_value: String,
    pub playset_id: Option<i32>,
    pub color_hex: String,
    pub priority: i32,
    pub enabled: bool,
    pub artist_separation_override_minutes: Option<i32>,
    pub sweeper_min_songs_override: Option<i32>,
    pub sweeper_max_songs_override: Option<i32>,
}

impl Default for RotationBlock {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4().simple().to_string(),
            name: "Daypart Block".to_string(),
            start_time: "06:00".to_string(),
            end_time: "12:00".to_string(),
            days_mask: RotationDayMask::ALL,
            source_kind: RotationSourceKind::Tag,
            source_value: String::new(),
            playset_id: None,
            color_hex: "#0284C7".to_string(),
            priority: 10,
            enabled: true,
            artist_separation_override_minutes: None,
            sweeper_min_songs_override: None,
            sweeper_max_songs_override: None,
        }
    }
}

impl RotationBlock {
    pub fn time_range_display(&self) -> String {
        format!("{} – {}", self.start_time, self.end_time)
    }

    pub fn days_summary(&self) -> String {
        if self.days_mask == RotationDayMask::ALL {
            return "Every Day".to_string();
        }
        if self.days_mask == RotationDayMask::WEEKDAYS {
            return "Mon–Fri".to_string();
        }
        if self.days_mask == RotationDayMask::WEEKENDS {
            return "Sat–Sun".to_string();
        }
        if self.days_mask == RotationDayMask::NONE {
            return "No Days".to_string();
        }
        let mut parts = Vec::with_capacity(7);
        if self.days_mask.contains(RotationDayMask::MONDAY) { parts.push("Mon"); }
        if self.days_mask.contains(RotationDayMask::TUESDAY) { parts.push("Tue"); }
        if self.days_mask.contains(RotationDayMask::WEDNESDAY) { parts.push("Wed"); }
        if self.days_mask.contains(RotationDayMask::THURSDAY) { parts.push("Thu"); }
        if self.days_mask.contains(RotationDayMask::FRIDAY) { parts.push("Fri"); }
        if self.days_mask.contains(RotationDayMask::SATURDAY) { parts.push("Sat"); }
        if self.days_mask.contains(RotationDayMask::SUNDAY) { parts.push("Sun"); }
        parts.join(", ")
    }

    pub fn source_summary(&self, playset_name: Option<&str>) -> String {
        match self.source_kind {
            RotationSourceKind::AllMusic => "All Music".to_string(),
            RotationSourceKind::Tag => {
                if self.source_value.trim().is_empty() {
                    "Tag: (unset)".to_string()
                } else {
                    format!("Tag: #{}", self.source_value.trim())
                }
            }
            RotationSourceKind::Category => {
                if self.source_value.trim().is_empty() {
                    "Category: (unset)".to_string()
                } else {
                    format!("Category: {}", self.source_value.trim())
                }
            }
            RotationSourceKind::Playset => {
                if let Some(name) = playset_name {
                    if !name.trim().is_empty() {
                        return format!("Playset: {}", name);
                    }
                }
                match self.playset_id {
                    Some(id) => format!("Playset #{id}"),
                    None => "Playset: (unset)".to_string(),
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct RotationCoverageReport {
    pub day: Weekday,
    pub coverage_percent: f64,
    pub active_block_count: usize,
    pub gap_ranges: Vec<String>,
    pub overlap_summaries: Vec<String>,
    pub summary_text: String,
}

#[derive(Debug, Clone)]
pub struct CuePoolDiagnostics {
    pub eligible: Vec<LibraryItem>,
    pub total_folder_or_category_matches: usize,
    pub too_short_count: usize,
    pub too_long_count: usize,
    pub missing_file_count: usize,
    pub min_seconds: f64,
    pub max_seconds: f64,
    pub summary_text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StationIdActionKind {
    None,
    InsertIntoQueue,
    FireHardInterruptNow,
    FireOverlayNow,
}

#[derive(Debug, Clone)]
pub struct StationIdDecision {
    pub action: StationIdActionKind,
    pub insert_index: i32,
    pub target_time_local: NaiveDateTime,
    pub window_start_local: NaiveDateTime,
    pub window_end_local: NaiveDateTime,
    pub already_served_this_hour: bool,
    pub status_summary: String,
}
