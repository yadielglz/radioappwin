use std::time::Duration;

use super::analyzer::db_to_linear;
use crate::models::{AppSettings, CrossfadeCurve, LibraryItem, TrackEdgeProfile, TransitionMode};

#[derive(Debug, Clone)]
pub struct TrackCueSnapshot {
    pub file_path: String,
    pub category: String,
    pub duration: Duration,
    pub start_cue_ms: Option<i32>,
    pub intro_cue_ms: Option<i32>,
    pub outro_cue_ms: Option<i32>,
    pub end_cue_ms: Option<i32>,
    pub auto_cue_in_ms: Option<i32>,
    pub auto_mix_out_ms: Option<i32>,
    pub auto_cue_out_ms: Option<i32>,
    pub bpm: Option<f64>,
    pub bpm_confidence: Option<f64>,
    pub first_beat_ms: Option<i32>,
    pub outro_beat_ms: Option<i32>,
    pub loudness_lufs: Option<f64>,
    pub true_peak_db: Option<f64>,
    pub intro_profile: TrackEdgeProfile,
    pub outro_profile: TrackEdgeProfile,
    pub encoder_delay_samples: i32,
    pub encoder_padding_samples: i32,
}

impl TrackCueSnapshot {
    pub fn from_library_item(item: &LibraryItem, effective_category_override: Option<&str>) -> Self {
        let effective_category = effective_category_override
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&item.category)
            .to_string();

        Self {
            file_path: item.file_path.clone(),
            category: effective_category,
            duration: item.duration(),
            start_cue_ms: item.start_cue_ms,
            intro_cue_ms: item.intro_cue_ms,
            outro_cue_ms: item.outro_cue_ms,
            end_cue_ms: item.end_cue_ms,
            auto_cue_in_ms: item.auto_cue_in_ms,
            auto_mix_out_ms: item.auto_mix_out_ms,
            auto_cue_out_ms: item.auto_cue_out_ms,
            bpm: item.bpm,
            bpm_confidence: item.bpm_confidence,
            first_beat_ms: item.first_beat_ms,
            outro_beat_ms: item.outro_beat_ms,
            loudness_lufs: item.loudness_lufs,
            true_peak_db: item.true_peak_db,
            intro_profile: item.intro_profile,
            outro_profile: item.outro_profile,
            encoder_delay_samples: item.encoder_delay_samples.unwrap_or(0),
            encoder_padding_samples: item.encoder_padding_samples.unwrap_or(0),
        }
    }

    pub fn is_sweeper(&self) -> bool {
        matches!(
            self.category.trim().to_ascii_lowercase().as_str(),
            "sweeper" | "sweep" | "jingle"
        )
    }

    pub fn is_station_id(&self) -> bool {
        matches!(
            self.category.trim().to_ascii_lowercase().as_str(),
            "stationid" | "station id" | "id"
        )
    }

    pub fn is_commercial(&self) -> bool {
        matches!(
            self.category.trim().to_ascii_lowercase().as_str(),
            "commercial" | "commercials" | "ad" | "ads" | "promo"
        )
    }

    pub fn is_spoken_word(&self) -> bool {
        self.is_station_id()
            || self.is_commercial()
            || self.category.trim().eq_ignore_ascii_case("VoiceTrack")
    }

    pub fn is_music(&self) -> bool {
        !self.is_sweeper() && !self.is_spoken_word()
    }

    pub fn effective_start(&self) -> Duration {
        let ms = self.start_cue_ms.or(self.auto_cue_in_ms).unwrap_or(0).max(0) as u64;
        Duration::from_millis(ms)
    }

    pub fn effective_end(&self) -> Duration {
        let total_ms = self.duration.as_secs_f64() * 1000.0;
        let raw = self
            .end_cue_ms
            .or(self.auto_cue_out_ms)
            .map(|v| v as f64)
            .unwrap_or(total_ms);
        let min_ms = self.effective_start().as_secs_f64() * 1000.0 + 50.0;
        let max_ms = total_ms.max(50.0).max(min_ms);
        Duration::from_secs_f64(raw.clamp(min_ms, max_ms) / 1000.0)
    }

    pub fn effective_mix_out(&self) -> Duration {
        let end_ms = self.effective_end().as_secs_f64() * 1000.0;
        let raw = self
            .outro_cue_ms
            .or(self.auto_mix_out_ms)
            .map(|v| v as f64)
            .unwrap_or(end_ms);
        let min_ms = (self.effective_start().as_secs_f64() * 1000.0 + 50.0).min(end_ms);
        Duration::from_secs_f64(raw.clamp(min_ms, end_ms) / 1000.0)
    }
}

#[derive(Debug, Clone)]
pub struct TransitionSettings {
    pub gapless_enabled: bool,
    pub mode: TransitionMode,
    pub curve: CrossfadeCurve,
    pub max_tempo_stretch_percent: f64,
    pub bass_swap_enabled: bool,
    pub bass_swap_hz: f64,
    pub classic_crossfade_ms: i32,
    pub manual_skip_crossfade_ms: i32,
    pub commercial_gapless_ms: i32,
    pub loudness_target_lufs: f64,
    pub max_gain_db: f64,
    pub normalization_enabled: bool,
}

impl TransitionSettings {
    pub fn from_app_settings(s: &AppSettings) -> Self {
        Self {
            gapless_enabled: s.gapless_playback_enabled,
            mode: s.transition_mode,
            curve: s.crossfade_curve,
            max_tempo_stretch_percent: s.auto_mix_max_tempo_stretch_percent.clamp(0.0, 12.0),
            bass_swap_enabled: s.auto_mix_bass_swap_enabled,
            bass_swap_hz: s.auto_mix_bass_swap_hz.clamp(80.0, 400.0),
            classic_crossfade_ms: s.classic_crossfade_ms.clamp(100, 12_000),
            manual_skip_crossfade_ms: s.manual_skip_crossfade_ms.clamp(100, 4_000),
            commercial_gapless_ms: s.commercial_gapless_ms.clamp(0, 500),
            loudness_target_lufs: s.normalization_target_db.clamp(-24.0, -6.0),
            max_gain_db: s.normalization_max_gain_db.clamp(0.0, 24.0),
            normalization_enabled: s.audio_normalization_enabled,
        }
    }
}

impl Default for TransitionSettings {
    fn default() -> Self {
        Self::from_app_settings(&AppSettings::default())
    }
}

#[derive(Debug, Clone)]
pub struct TransitionPlan {
    pub applied_strategy: String,
    pub outgoing_mix_start: Duration,
    pub incoming_start: Duration,
    pub crossfade_duration: Duration,
    pub curve: CrossfadeCurve,
    pub use_beat_sync: bool,
    pub outgoing_mix_tempo: f64,
    pub incoming_start_tempo: f64,
    pub tempo_glide_back_seconds: f64,
    pub use_bass_swap_eq: bool,
    pub bass_swap_hz: f64,
    pub human_summary: String,
    pub full_punch_incoming: bool,
}

pub struct TransitionPlanner;

impl TransitionPlanner {
    pub fn compute_plan(
        outgoing: &TrackCueSnapshot,
        incoming: &TrackCueSnapshot,
        settings: &TransitionSettings,
        is_manual_skip: bool,
        current_position: Option<Duration>,
        playset_mode_override: Option<TransitionMode>,
    ) -> TransitionPlan {
        let incoming_start = incoming.effective_start();
        let outgoing_end = outgoing.effective_end();

        if is_manual_skip {
            let pos = current_position.unwrap_or(Duration::ZERO);
            let remaining = outgoing_end
                .checked_sub(pos)
                .unwrap_or(Duration::from_millis(100));
            let manual_sec = (settings.manual_skip_crossfade_ms as f64 / 1000.0)
                .min(remaining.as_secs_f64().max(0.08));
            return TransitionPlan {
                applied_strategy: "ManualCrossfade".to_string(),
                outgoing_mix_start: pos,
                incoming_start,
                crossfade_duration: Duration::from_secs_f64(manual_sec),
                curve: CrossfadeCurve::EqualPower,
                use_beat_sync: false,
                outgoing_mix_tempo: 1.0,
                incoming_start_tempo: 1.0,
                tempo_glide_back_seconds: 0.0,
                use_bass_swap_eq: false,
                bass_swap_hz: settings.bass_swap_hz,
                human_summary: format!("Manual Crossfade • {manual_sec:.1}s"),
                full_punch_incoming: false,
            };
        }

        if !settings.gapless_enabled {
            return TransitionPlan {
                applied_strategy: "Disabled".to_string(),
                outgoing_mix_start: outgoing_end,
                incoming_start,
                crossfade_duration: Duration::ZERO,
                curve: CrossfadeCurve::Linear,
                use_beat_sync: false,
                outgoing_mix_tempo: 1.0,
                incoming_start_tempo: 1.0,
                tempo_glide_back_seconds: 0.0,
                use_bass_swap_eq: false,
                bass_swap_hz: settings.bass_swap_hz,
                human_summary: "End-to-End".to_string(),
                full_punch_incoming: false,
            };
        }

        let effective_mode = playset_mode_override.unwrap_or(settings.mode);

        if effective_mode == TransitionMode::TrueGapless {
            return TransitionPlan {
                applied_strategy: "TrueGapless".to_string(),
                outgoing_mix_start: outgoing_end,
                incoming_start,
                crossfade_duration: Duration::ZERO,
                curve: CrossfadeCurve::Linear,
                use_beat_sync: false,
                outgoing_mix_tempo: 1.0,
                incoming_start_tempo: 1.0,
                tempo_glide_back_seconds: 0.0,
                use_bass_swap_eq: false,
                bass_swap_hz: settings.bass_swap_hz,
                human_summary: "True Gapless • 0ms".to_string(),
                full_punch_incoming: false,
            };
        }

        if outgoing.is_spoken_word() || incoming.is_spoken_word() {
            let fade_sec = if outgoing.is_commercial() && incoming.is_commercial() {
                settings.commercial_gapless_ms as f64 / 1000.0
            } else {
                0.18
            };
            let fade_sec = clamp_fade_to_tracks(fade_sec, outgoing, incoming);
            let start = clamp_mix_start(
                outgoing_end.saturating_sub(Duration::from_secs_f64(fade_sec)),
                outgoing,
            );
            let label = if outgoing.is_station_id() || incoming.is_station_id() {
                format!("Clean ID Break • {fade_sec:.2}s")
            } else {
                format!("Tight Spot Segue • {fade_sec:.2}s")
            };
            return TransitionPlan {
                applied_strategy: "VoiceCleanBreak".to_string(),
                outgoing_mix_start: start,
                incoming_start,
                crossfade_duration: Duration::from_secs_f64(fade_sec),
                curve: CrossfadeCurve::EqualPower,
                use_beat_sync: false,
                outgoing_mix_tempo: 1.0,
                incoming_start_tempo: 1.0,
                tempo_glide_back_seconds: 0.0,
                use_bass_swap_eq: false,
                bass_swap_hz: settings.bass_swap_hz,
                human_summary: label,
                full_punch_incoming: false,
            };
        }

        if outgoing.is_sweeper() || incoming.is_sweeper() {
            return build_broadcast_sweeper_plan(outgoing, incoming, settings);
        }

        if effective_mode == TransitionMode::RadioGapless {
            return build_radio_gapless_plan(outgoing, incoming, settings);
        }

        if effective_mode == TransitionMode::ClassicCrossfade {
            let fade_sec = clamp_fade_to_tracks(
                settings.classic_crossfade_ms as f64 / 1000.0,
                outgoing,
                incoming,
            );
            let start = clamp_mix_start(
                outgoing_end.saturating_sub(Duration::from_secs_f64(fade_sec)),
                outgoing,
            );
            let use_bass_swap = settings.curve == CrossfadeCurve::BassSwapEq
                && settings.bass_swap_enabled
                && fade_sec >= 1.5;
            return TransitionPlan {
                applied_strategy: "ClassicCrossfade".to_string(),
                outgoing_mix_start: start,
                incoming_start,
                crossfade_duration: Duration::from_secs_f64(fade_sec),
                curve: settings.curve,
                use_beat_sync: false,
                outgoing_mix_tempo: 1.0,
                incoming_start_tempo: 1.0,
                tempo_glide_back_seconds: 0.0,
                use_bass_swap_eq: use_bass_swap,
                bass_swap_hz: settings.bass_swap_hz,
                human_summary: format!("Crossfade • {fade_sec:.1}s"),
                full_punch_incoming: false,
            };
        }

        if effective_mode == TransitionMode::AutoMix {
            if let Some(plan) = try_build_beat_matched_automix(outgoing, incoming, settings) {
                return plan;
            }
        }

        build_smart_segue_plan(outgoing, incoming, settings)
    }

    pub fn compute_static_replay_gain(
        track: &TrackCueSnapshot,
        settings: &TransitionSettings,
    ) -> f32 {
        if !settings.normalization_enabled {
            return 1.0;
        }
        let Some(lufs) = track.loudness_lufs else {
            return 1.0;
        };
        let mut delta_db = (settings.loudness_target_lufs - lufs).clamp(-18.0, settings.max_gain_db);
        if let Some(tp) = track.true_peak_db {
            let max_safe_boost_db = -1.0 - tp;
            if delta_db > max_safe_boost_db + 3.0 {
                delta_db = max_safe_boost_db + 3.0;
            }
        }
        db_to_linear(delta_db)
    }
}

fn build_broadcast_sweeper_plan(
    outgoing: &TrackCueSnapshot,
    incoming: &TrackCueSnapshot,
    settings: &TransitionSettings,
) -> TransitionPlan {
    let incoming_start = incoming.effective_start();
    let outgoing_end = outgoing.effective_end();

    // Case 1: Song -> Sweeper (LET THE SONG FINISH!)
    if !outgoing.is_sweeper() && incoming.is_sweeper() {
        let sweeper_dur = incoming
            .effective_end()
            .saturating_sub(incoming.effective_start())
            .as_secs_f64()
            .max(0.2);

        if let Some(outro_ms) = outgoing.outro_cue_ms {
            let manual_anchor = clamp_mix_start(Duration::from_millis(outro_ms.max(0) as u64), outgoing);
            let remaining_sec = outgoing_end
                .saturating_sub(manual_anchor)
                .as_secs_f64()
                .max(0.15);
            let fade_sec = clamp_fade_to_tracks(
                remaining_sec.min(1.20_f64.min(sweeper_dur * 0.25)),
                outgoing,
                incoming,
            );
            return TransitionPlan {
                applied_strategy: "SweeperEntry".to_string(),
                outgoing_mix_start: manual_anchor,
                incoming_start,
                crossfade_duration: Duration::from_secs_f64(fade_sec),
                curve: CrossfadeCurve::EqualPower,
                use_beat_sync: false,
                outgoing_mix_tempo: 1.0,
                incoming_start_tempo: 1.0,
                tempo_glide_back_seconds: 0.0,
                use_bass_swap_eq: false,
                bass_swap_hz: settings.bass_swap_hz,
                human_summary: format!("Cue Outro → Sweeper • {fade_sec:.1}s"),
                full_punch_incoming: true,
            };
        }

        if outgoing.outro_profile == TrackEdgeProfile::Fade {
            let fade_tail_sec = outgoing_end
                .saturating_sub(outgoing.effective_mix_out())
                .as_secs_f64();
            if fade_tail_sec >= 0.80 {
                let desired_tail_overlap = (fade_tail_sec * 0.45).clamp(0.70, 1.40);
                let safe_cap = fade_tail_sec
                    .min(desired_tail_overlap)
                    .min((sweeper_dur * 0.25).max(0.25));
                let fade_sec = clamp_fade_to_tracks(safe_cap, outgoing, incoming);
                let start = clamp_mix_start(
                    outgoing_end.saturating_sub(Duration::from_secs_f64(fade_sec)),
                    outgoing,
                );
                return TransitionPlan {
                    applied_strategy: "SweeperEntry".to_string(),
                    outgoing_mix_start: start,
                    incoming_start,
                    crossfade_duration: Duration::from_secs_f64(fade_sec),
                    curve: CrossfadeCurve::EqualPower,
                    use_beat_sync: false,
                    outgoing_mix_tempo: 1.0,
                    incoming_start_tempo: 1.0,
                    tempo_glide_back_seconds: 0.0,
                    use_bass_swap_eq: false,
                    bass_swap_hz: settings.bass_swap_hz,
                    human_summary: format!("Fade Finish → Sweeper • {fade_sec:.1}s"),
                    full_punch_incoming: true,
                };
            }
        }

        let end_kiss_sec = if outgoing.outro_profile == TrackEdgeProfile::Cold {
            0.15
        } else {
            0.25
        };
        let tight_fade_sec = clamp_fade_to_tracks(end_kiss_sec, outgoing, incoming);
        let finish_start = clamp_mix_start(
            outgoing_end.saturating_sub(Duration::from_secs_f64(tight_fade_sec)),
            outgoing,
        );
        return TransitionPlan {
            applied_strategy: "SweeperEntry".to_string(),
            outgoing_mix_start: finish_start,
            incoming_start,
            crossfade_duration: Duration::from_secs_f64(tight_fade_sec),
            curve: CrossfadeCurve::EqualPower,
            use_beat_sync: false,
            outgoing_mix_tempo: 1.0,
            incoming_start_tempo: 1.0,
            tempo_glide_back_seconds: 0.0,
            use_bass_swap_eq: false,
            bass_swap_hz: settings.bass_swap_hz,
            human_summary: format!("Song Finish → Sweeper • {tight_fade_sec:.2}s"),
            full_punch_incoming: true,
        };
    }

    // Case 2: Sweeper -> Next Song (INTELLIGENT RADIO SWEEP!)
    if outgoing.is_sweeper() && !incoming.is_sweeper() {
        let sweeper_dur = outgoing_end
            .saturating_sub(outgoing.effective_start())
            .as_secs_f64()
            .max(0.2);
        let incoming_is_cold_start =
            incoming.intro_profile == TrackEdgeProfile::Cold && incoming.intro_cue_ms.unwrap_or(0) < 1500;
        let incoming_has_long_ramp = incoming.intro_cue_ms.unwrap_or(0) >= 2500
            || matches!(
                incoming.intro_profile,
                TrackEdgeProfile::Ramp | TrackEdgeProfile::Fade
            );

        let desired_sweep_sec = if let Some(outro_ms) = outgoing.outro_cue_ms {
            outgoing_end
                .saturating_sub(Duration::from_millis(outro_ms.max(0) as u64))
                .as_secs_f64()
                .clamp(0.15, 2.50)
        } else if incoming_is_cold_start {
            if outgoing.outro_profile == TrackEdgeProfile::Fade {
                0.30
            } else {
                0.20
            }
        } else if outgoing.outro_profile == TrackEdgeProfile::Cold {
            if incoming_has_long_ramp { 0.38 } else { 0.25 }
        } else if outgoing.outro_profile == TrackEdgeProfile::Fade {
            let mut desired: f64 = if incoming_has_long_ramp { 1.25 } else { 0.90 };
            let measured_tail = outgoing_end
                .saturating_sub(outgoing.effective_mix_out())
                .as_secs_f64();
            if measured_tail >= 0.35 {
                desired = desired.min(measured_tail.max(0.65));
            }
            desired
        } else if incoming_has_long_ramp {
            0.95
        } else {
            0.65
        };

        let max_sweeper_fraction = if outgoing.outro_profile == TrackEdgeProfile::Fade {
            0.25
        } else {
            0.22
        };
        let max_sweeper_sec = (sweeper_dur * max_sweeper_fraction).max(0.15);
        let fade_sec = clamp_fade_to_tracks(desired_sweep_sec.min(max_sweeper_sec), outgoing, incoming);
        let start = clamp_mix_start(
            outgoing_end.saturating_sub(Duration::from_secs_f64(fade_sec)),
            outgoing,
        );
        let label = if incoming_is_cold_start {
            format!("Radio Punch → Song • {fade_sec:.2}s")
        } else {
            format!("Radio Sweep → Song • {fade_sec:.1}s")
        };

        return TransitionPlan {
            applied_strategy: "SweeperSweepOut".to_string(),
            outgoing_mix_start: start,
            incoming_start,
            crossfade_duration: Duration::from_secs_f64(fade_sec),
            curve: CrossfadeCurve::EqualPower,
            use_beat_sync: false,
            outgoing_mix_tempo: 1.0,
            incoming_start_tempo: 1.0,
            tempo_glide_back_seconds: 0.0,
            use_bass_swap_eq: false,
            bass_swap_hz: settings.bass_swap_hz,
            human_summary: label,
            full_punch_incoming: true,
        };
    }

    // Case 3: Sweeper -> Sweeper
    let back_to_back_sec = clamp_fade_to_tracks(0.20, outgoing, incoming);
    let back_to_back_start = clamp_mix_start(
        outgoing_end.saturating_sub(Duration::from_secs_f64(back_to_back_sec)),
        outgoing,
    );
    TransitionPlan {
        applied_strategy: "SweeperSegue".to_string(),
        outgoing_mix_start: back_to_back_start,
        incoming_start,
        crossfade_duration: Duration::from_secs_f64(back_to_back_sec),
        curve: CrossfadeCurve::EqualPower,
        use_beat_sync: false,
        outgoing_mix_tempo: 1.0,
        incoming_start_tempo: 1.0,
        tempo_glide_back_seconds: 0.0,
        use_bass_swap_eq: false,
        bass_swap_hz: settings.bass_swap_hz,
        human_summary: format!("Sweeper Segue • {back_to_back_sec:.2}s"),
        full_punch_incoming: true,
    }
}

fn try_build_beat_matched_automix(
    outgoing: &TrackCueSnapshot,
    incoming: &TrackCueSnapshot,
    settings: &TransitionSettings,
) -> Option<TransitionPlan> {
    let out_bpm = outgoing.bpm?;
    let in_bpm = incoming.bpm?;
    if out_bpm < 55.0 || in_bpm < 55.0 {
        return None;
    }
    let out_conf = outgoing.bpm_confidence.unwrap_or(0.0);
    let in_conf = incoming.bpm_confidence.unwrap_or(0.0);
    if out_conf < 0.35 || in_conf < 0.35 {
        return None;
    }
    if outgoing.outro_profile == TrackEdgeProfile::Cold
        && incoming.intro_profile == TrackEdgeProfile::Cold
    {
        return None;
    }

    let mut effective_in_bpm = in_bpm;
    let direct_ratio = out_bpm / in_bpm;
    let double_ratio = out_bpm / (in_bpm * 2.0);
    let half_ratio = out_bpm / (in_bpm * 0.5);

    let mut best_ratio = direct_ratio;
    if (double_ratio - 1.0).abs() < (best_ratio - 1.0).abs() {
        best_ratio = double_ratio;
        effective_in_bpm = in_bpm * 2.0;
    }
    if (half_ratio - 1.0).abs() < (best_ratio - 1.0).abs() {
        best_ratio = half_ratio;
        effective_in_bpm = in_bpm * 0.5;
    }

    let max_stretch = (settings.max_tempo_stretch_percent / 100.0).max(0.01);
    if (best_ratio - 1.0).abs() > max_stretch * 1.5 {
        return None;
    }

    let target_bpm = 0.5 * (out_bpm + effective_in_bpm);
    let outgoing_tempo = (target_bpm / out_bpm).clamp(1.0 - max_stretch, 1.0 + max_stretch);
    let incoming_tempo =
        ((out_bpm * outgoing_tempo) / effective_in_bpm).clamp(1.0 - max_stretch, 1.0 + max_stretch);

    let matched_bpm = out_bpm * outgoing_tempo;
    let beat_sec = 60.0 / matched_bpm;
    let mix_beats = if matches!(
        outgoing.outro_profile,
        TrackEdgeProfile::Rhythmic | TrackEdgeProfile::Fade
    ) && incoming.intro_profile != TrackEdgeProfile::Cold
    {
        16
    } else {
        8
    };

    let desired_mix_sec = mix_beats as f64 * beat_sec;
    let clamped_mix_sec = clamp_fade_to_tracks(desired_mix_sec, outgoing, incoming);
    let actual_beats = (((clamped_mix_sec / beat_sec).floor() as i32 / 2) * 2).max(4);
    let mut final_mix_sec = clamped_mix_sec.min(actual_beats as f64 * beat_sec);
    if final_mix_sec < 1.8 {
        return None;
    }

    let out_beat_period_ms = 60_000.0 / out_bpm;
    let mut desired_out_start_ms = outgoing.effective_end().as_secs_f64() * 1000.0 - final_mix_sec * 1000.0;
    if let Some(outro_cue) = outgoing.outro_cue_ms {
        desired_out_start_ms = desired_out_start_ms.min(outro_cue as f64);
    } else if let Some(auto_mix) = outgoing.auto_mix_out_ms {
        desired_out_start_ms = desired_out_start_ms.min(auto_mix as f64 - final_mix_sec * 250.0);
    }

    if let Some(outro_beat) = outgoing.outro_beat_ms {
        if outro_beat > 0 {
            let steps = ((desired_out_start_ms - outro_beat as f64) / out_beat_period_ms).round();
            desired_out_start_ms = outro_beat as f64 + steps * out_beat_period_ms;
        }
    }

    let outgoing_start = clamp_mix_start(
        Duration::from_secs_f64(desired_out_start_ms.max(0.0) / 1000.0),
        outgoing,
    );

    let mut incoming_start = incoming.effective_start();
    if incoming.start_cue_ms.is_none() {
        if let Some(first_beat) = incoming.first_beat_ms {
            let delta = first_beat as f64 - incoming.effective_start().as_secs_f64() * 1000.0;
            if (0.0..=1800.0).contains(&delta) {
                incoming_start = Duration::from_millis(first_beat.max(0) as u64);
            }
        }
    }

    let available_out_sec = outgoing
        .effective_end()
        .saturating_sub(outgoing_start)
        .as_secs_f64()
        .max(0.2);
    final_mix_sec = final_mix_sec.min(available_out_sec);

    let use_bass_swap = settings.bass_swap_enabled && final_mix_sec >= 2.0;
    let glide_back_sec = if (incoming_tempo - 1.0).abs() > 0.002 {
        (beat_sec * 8.0).clamp(2.5, 6.0)
    } else {
        0.0
    };
    let eq_tag = if use_bass_swap { "Bass-Swap" } else { "Equal-Power" };

    Some(TransitionPlan {
        applied_strategy: "AutoMixBeatSync".to_string(),
        outgoing_mix_start: outgoing_start,
        incoming_start,
        crossfade_duration: Duration::from_secs_f64(final_mix_sec),
        curve: if use_bass_swap {
            CrossfadeCurve::BassSwapEq
        } else {
            settings.curve
        },
        use_beat_sync: true,
        outgoing_mix_tempo: outgoing_tempo,
        incoming_start_tempo: incoming_tempo,
        tempo_glide_back_seconds: glide_back_sec,
        use_bass_swap_eq: use_bass_swap,
        bass_swap_hz: settings.bass_swap_hz,
        human_summary: format!("AutoMix • {matched_bpm:.0} BPM Sync • {final_mix_sec:.1}s {eq_tag}"),
        full_punch_incoming: false,
    })
}

fn build_radio_gapless_plan(
    outgoing: &TrackCueSnapshot,
    incoming: &TrackCueSnapshot,
    settings: &TransitionSettings,
) -> TransitionPlan {
    let outgoing_end = outgoing.effective_end();
    let incoming_start = incoming.effective_start();

    if let Some(outro_ms) = outgoing.outro_cue_ms {
        let manual_start = clamp_mix_start(Duration::from_millis(outro_ms.max(0) as u64), outgoing);
        let remaining_sec = outgoing_end
            .saturating_sub(manual_start)
            .as_secs_f64()
            .max(0.08);
        let manual_fade = clamp_fade_to_tracks(remaining_sec.min(2.20), outgoing, incoming);
        return TransitionPlan {
            applied_strategy: "RadioGaplessCue".to_string(),
            outgoing_mix_start: manual_start,
            incoming_start,
            crossfade_duration: Duration::from_secs_f64(manual_fade),
            curve: CrossfadeCurve::EqualPower,
            use_beat_sync: false,
            outgoing_mix_tempo: 1.0,
            incoming_start_tempo: 1.0,
            tempo_glide_back_seconds: 0.0,
            use_bass_swap_eq: false,
            bass_swap_hz: settings.bass_swap_hz,
            human_summary: format!("Radio Cue Segue • {manual_fade:.1}s"),
            full_punch_incoming: true,
        };
    }

    if outgoing.outro_profile == TrackEdgeProfile::Fade {
        let fade_tail_sec = outgoing_end
            .saturating_sub(outgoing.effective_mix_out())
            .as_secs_f64();
        if fade_tail_sec >= 1.20 {
            let incoming_cold =
                incoming.intro_profile == TrackEdgeProfile::Cold && incoming.intro_cue_ms.unwrap_or(0) < 1500;
            let desired_tail_segue: f64 = if incoming_cold { 1.10 } else { 1.90 };
            let safe_tail_sec = (fade_tail_sec * 0.75).min(desired_tail_segue.min(2.20));
            let fade_sec = clamp_fade_to_tracks(safe_tail_sec.max(0.25), outgoing, incoming);
            let start = clamp_mix_start(
                outgoing_end.saturating_sub(Duration::from_secs_f64(fade_sec)),
                outgoing,
            );
            return TransitionPlan {
                applied_strategy: "RadioGaplessFadeSegue".to_string(),
                outgoing_mix_start: start,
                incoming_start,
                crossfade_duration: Duration::from_secs_f64(fade_sec),
                curve: CrossfadeCurve::EqualPower,
                use_beat_sync: false,
                outgoing_mix_tempo: 1.0,
                incoming_start_tempo: 1.0,
                tempo_glide_back_seconds: 0.0,
                use_bass_swap_eq: false,
                bass_swap_hz: settings.bass_swap_hz,
                human_summary: format!("Radio Tight Segue • {fade_sec:.1}s"),
                full_punch_incoming: true,
            };
        }
    }

    let seam_sec = match (outgoing.outro_profile, incoming.intro_profile) {
        (TrackEdgeProfile::Cold, TrackEdgeProfile::Cold) => 0.06,
        (TrackEdgeProfile::Cold, _) => 0.10,
        (_, TrackEdgeProfile::Cold) => 0.12,
        _ => 0.18,
    };
    let tight_sec = clamp_fade_to_tracks(seam_sec, outgoing, incoming);
    let tight_start = clamp_mix_start(
        outgoing_end.saturating_sub(Duration::from_secs_f64(tight_sec)),
        outgoing,
    );
    TransitionPlan {
        applied_strategy: "RadioGapless".to_string(),
        outgoing_mix_start: tight_start,
        incoming_start,
        crossfade_duration: Duration::from_secs_f64(tight_sec),
        curve: CrossfadeCurve::EqualPower,
        use_beat_sync: false,
        outgoing_mix_tempo: 1.0,
        incoming_start_tempo: 1.0,
        tempo_glide_back_seconds: 0.0,
        use_bass_swap_eq: false,
        bass_swap_hz: settings.bass_swap_hz,
        human_summary: format!("Radio Gapless • {tight_sec:.2}s"),
        full_punch_incoming: true,
    }
}

fn build_smart_segue_plan(
    outgoing: &TrackCueSnapshot,
    incoming: &TrackCueSnapshot,
    settings: &TransitionSettings,
) -> TransitionPlan {
    let mut target_fade_sec = match (outgoing.outro_profile, incoming.intro_profile) {
        (TrackEdgeProfile::Cold, TrackEdgeProfile::Cold) => 0.10,
        (TrackEdgeProfile::Cold, TrackEdgeProfile::Ramp) => 0.35,
        (TrackEdgeProfile::Cold, TrackEdgeProfile::Fade) => 0.50,
        (TrackEdgeProfile::Fade, TrackEdgeProfile::Cold) => 1.40,
        (TrackEdgeProfile::Fade, TrackEdgeProfile::Ramp) => 2.20,
        (TrackEdgeProfile::Fade, TrackEdgeProfile::Fade) => 2.60,
        (TrackEdgeProfile::Rhythmic, TrackEdgeProfile::Cold) => 0.25,
        (TrackEdgeProfile::Rhythmic, TrackEdgeProfile::Ramp) => 0.85,
        (TrackEdgeProfile::Rhythmic, TrackEdgeProfile::Fade) => 1.10,
        _ => (settings.classic_crossfade_ms as f64 / 1000.0).clamp(0.35, 1.50),
    };

    let mix_anchor = outgoing
        .outro_cue_ms
        .map(|ms| Duration::from_millis(ms.max(0) as u64))
        .unwrap_or_else(|| outgoing.effective_mix_out());
    let tail_available = outgoing
        .effective_end()
        .saturating_sub(mix_anchor)
        .as_secs_f64()
        .max(0.2);
    if outgoing.outro_profile == TrackEdgeProfile::Fade && tail_available > target_fade_sec {
        target_fade_sec = tail_available.min(3.2);
    }

    let fade_sec = clamp_fade_to_tracks(target_fade_sec, outgoing, incoming);
    let mix_start = if outgoing.outro_cue_ms.is_some() {
        clamp_mix_start(mix_anchor, outgoing)
    } else {
        clamp_mix_start(
            outgoing
                .effective_end()
                .saturating_sub(Duration::from_secs_f64(fade_sec)),
            outgoing,
        )
    };

    let actual_fade_sec = fade_sec.min(
        outgoing
            .effective_end()
            .saturating_sub(mix_start)
            .as_secs_f64()
            .max(0.08),
    );
    let use_bass_swap = settings.bass_swap_enabled
        && settings.curve == CrossfadeCurve::BassSwapEq
        && actual_fade_sec >= 2.2;
    let curve = if use_bass_swap {
        CrossfadeCurve::BassSwapEq
    } else {
        CrossfadeCurve::EqualPower
    };

    TransitionPlan {
        applied_strategy: "SmartSegue".to_string(),
        outgoing_mix_start: mix_start,
        incoming_start: incoming.effective_start(),
        crossfade_duration: Duration::from_secs_f64(actual_fade_sec),
        curve,
        use_beat_sync: false,
        outgoing_mix_tempo: 1.0,
        incoming_start_tempo: 1.0,
        tempo_glide_back_seconds: 0.0,
        use_bass_swap_eq: use_bass_swap,
        bass_swap_hz: settings.bass_swap_hz,
        human_summary: format!(
            "Smart Segue • {actual_fade_sec:.1}s ({:?}→{:?})",
            outgoing.outro_profile, incoming.intro_profile
        ),
        full_punch_incoming: !use_bass_swap,
    }
}

fn clamp_fade_to_tracks(
    desired_sec: f64,
    outgoing: &TrackCueSnapshot,
    incoming: &TrackCueSnapshot,
) -> f64 {
    let out_dur = outgoing
        .effective_end()
        .saturating_sub(outgoing.effective_start())
        .as_secs_f64()
        .max(0.2);
    let in_dur = incoming
        .effective_end()
        .saturating_sub(incoming.effective_start())
        .as_secs_f64()
        .max(0.2);
    let max_allowed = 12.0_f64.min((out_dur * 0.35).min(in_dur * 0.35));
    desired_sec.clamp(0.05, max_allowed.max(0.05))
}

fn clamp_mix_start(candidate: Duration, outgoing: &TrackCueSnapshot) -> Duration {
    let min_start = outgoing.effective_start() + Duration::from_millis(200);
    let max_start = outgoing.effective_end().saturating_sub(Duration::from_millis(50));
    if max_start <= min_start {
        return outgoing.effective_start();
    }
    if candidate < min_start {
        min_start
    } else if candidate > max_start {
        max_start
    } else {
        candidate
    }
}
