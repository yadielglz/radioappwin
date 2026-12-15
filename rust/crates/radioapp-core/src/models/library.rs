use base64::Engine as _;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

use super::enums::{AppVersionInfo, TrackEdgeProfile};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct LibraryItem {
    pub id: i32,
    pub file_path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub category: String,
    pub tags: String,
    pub duration_ms: u64,
    pub date_added: DateTime<Utc>,
    pub source_modified_at_utc: Option<DateTime<Utc>>,
    pub last_played_at_utc: Option<DateTime<Utc>>,
    pub play_count: i32,
    pub start_cue_ms: Option<i32>,
    pub intro_cue_ms: Option<i32>,
    pub outro_cue_ms: Option<i32>,
    pub end_cue_ms: Option<i32>,
    pub bpm: Option<f64>,
    pub bpm_confidence: Option<f64>,
    pub first_beat_ms: Option<i32>,
    pub outro_beat_ms: Option<i32>,
    pub loudness_lufs: Option<f64>,
    pub true_peak_db: Option<f64>,
    pub auto_cue_in_ms: Option<i32>,
    pub auto_mix_out_ms: Option<i32>,
    pub auto_cue_out_ms: Option<i32>,
    pub intro_profile: TrackEdgeProfile,
    pub outro_profile: TrackEdgeProfile,
    pub encoder_delay_samples: Option<i32>,
    pub encoder_padding_samples: Option<i32>,
    pub waveform_peaks_base64: Option<String>,
    pub analysis_version: i32,
    pub file_exists_cached: bool,
}

impl Default for LibraryItem {
    fn default() -> Self {
        Self {
            id: 0,
            file_path: String::new(),
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            category: "Music".to_string(),
            tags: String::new(),
            duration_ms: 0,
            date_added: Utc::now(),
            source_modified_at_utc: None,
            last_played_at_utc: None,
            play_count: 0,
            start_cue_ms: None,
            intro_cue_ms: None,
            outro_cue_ms: None,
            end_cue_ms: None,
            bpm: None,
            bpm_confidence: None,
            first_beat_ms: None,
            outro_beat_ms: None,
            loudness_lufs: None,
            true_peak_db: None,
            auto_cue_in_ms: None,
            auto_mix_out_ms: None,
            auto_cue_out_ms: None,
            intro_profile: TrackEdgeProfile::Unknown,
            outro_profile: TrackEdgeProfile::Unknown,
            encoder_delay_samples: None,
            encoder_padding_samples: None,
            waveform_peaks_base64: None,
            analysis_version: 0,
            file_exists_cached: true,
        }
    }
}

impl LibraryItem {
    pub fn duration(&self) -> Duration {
        Duration::from_millis(self.duration_ms)
    }

    pub fn duration_seconds(&self) -> f64 {
        self.duration_ms as f64 / 1000.0
    }

    pub fn set_duration_seconds(&mut self, secs: f64) {
        self.duration_ms = (secs.max(0.0) * 1000.0).round() as u64;
    }

    pub fn is_analyzed(&self) -> bool {
        self.analysis_version >= AppVersionInfo::CURRENT_ANALYSIS_VERSION
    }

    pub fn effective_start_cue_ms(&self) -> i32 {
        self.start_cue_ms.or(self.auto_cue_in_ms).unwrap_or(0).max(0)
    }

    pub fn effective_end_cue_ms(&self) -> i32 {
        self.end_cue_ms
            .or(self.auto_cue_out_ms)
            .unwrap_or(self.duration_ms as i32)
            .max(0)
    }

    pub fn effective_mix_out_ms(&self) -> i32 {
        self.outro_cue_ms
            .or(self.auto_mix_out_ms)
            .unwrap_or_else(|| self.effective_end_cue_ms())
    }

    pub fn is_sweeper_cue(&self) -> bool {
        matches!(
            self.category.trim().to_ascii_lowercase().as_str(),
            "sweeper" | "sweep" | "jingle"
        )
    }

    pub fn is_station_id_cue(&self) -> bool {
        matches!(
            self.category.trim().to_ascii_lowercase().as_str(),
            "stationid" | "station id" | "id"
        )
    }

    pub fn is_commercial_cue(&self) -> bool {
        matches!(
            self.category.trim().to_ascii_lowercase().as_str(),
            "commercial" | "commercials" | "ad" | "ads" | "promo"
        )
    }

    pub fn is_spoken_word_cue(&self) -> bool {
        self.is_station_id_cue()
            || self.is_commercial_cue()
            || self.category.trim().eq_ignore_ascii_case("VoiceTrack")
    }

    pub fn queue_cue_label(&self) -> &'static str {
        if self.is_station_id_cue() {
            "ID"
        } else if self.is_sweeper_cue() {
            "SWP"
        } else if self.is_commercial_cue() {
            "AD"
        } else if self.category.trim().eq_ignore_ascii_case("VoiceTrack") {
            "VT"
        } else {
            ""
        }
    }

    pub fn duration_text(&self) -> String {
        format_duration_secs(self.duration_seconds())
    }

    pub fn bpm_text(&self) -> String {
        match self.bpm {
            Some(b) if b > 0.0 => format!("{b:.1}"),
            _ => "—".to_string(),
        }
    }

    pub fn loudness_text(&self) -> String {
        match self.loudness_lufs {
            Some(l) => format!("{l:.1} LUFS"),
            None => "—".to_string(),
        }
    }

    pub fn file_name(&self) -> String {
        Path::new(&self.file_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string()
    }

    pub fn decoded_waveform_peaks(&self) -> Option<Vec<u8>> {
        let b64 = self.waveform_peaks_base64.as_deref()?.trim();
        if b64.is_empty() {
            return None;
        }
        base64::engine::general_purpose::STANDARD.decode(b64).ok()
    }
}

pub fn format_duration_secs(total_secs: f64) -> String {
    let total = total_secs.max(0.0).round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}
