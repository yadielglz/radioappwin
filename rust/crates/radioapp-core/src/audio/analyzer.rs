use base64::Engine as _;
use std::time::Duration;

use super::biquad::{EbuR128KWeightingFilter, StereoBiquadFilter};
use super::sample_provider::SampleProvider;
use crate::models::{AppVersionInfo, LibraryItem, TrackEdgeProfile};

const WAVEFORM_BINS: usize = 200;
const RMS_WINDOW_SECONDS: f64 = 0.05;
const ONSET_HOP_SECONDS: f64 = 0.01;

#[derive(Debug, Clone)]
pub struct TrackAnalysisResult {
    pub duration: Duration,
    pub loudness_lufs: f64,
    pub true_peak_db: f64,
    pub bpm: f64,
    pub bpm_confidence: f64,
    pub first_beat_ms: i32,
    pub outro_beat_ms: i32,
    pub auto_cue_in_ms: i32,
    pub auto_mix_out_ms: i32,
    pub auto_cue_out_ms: i32,
    pub intro_profile: TrackEdgeProfile,
    pub outro_profile: TrackEdgeProfile,
    pub encoder_delay_samples: i32,
    pub encoder_padding_samples: i32,
    pub waveform_peaks_base64: String,
}

impl TrackAnalysisResult {
    pub fn apply_to(&self, item: &mut LibraryItem) {
        item.loudness_lufs = Some((self.loudness_lufs * 100.0).round() / 100.0);
        item.true_peak_db = Some((self.true_peak_db * 100.0).round() / 100.0);
        item.bpm = if self.bpm > 0.0 {
            Some((self.bpm * 10.0).round() / 10.0)
        } else {
            None
        };
        item.bpm_confidence = Some((self.bpm_confidence * 1000.0).round() / 1000.0);
        item.first_beat_ms = Some(self.first_beat_ms);
        item.outro_beat_ms = Some(self.outro_beat_ms);
        item.auto_cue_in_ms = Some(self.auto_cue_in_ms);
        item.auto_mix_out_ms = Some(self.auto_mix_out_ms);
        item.auto_cue_out_ms = Some(self.auto_cue_out_ms);
        item.intro_profile = self.intro_profile;
        item.outro_profile = self.outro_profile;
        item.encoder_delay_samples = Some(self.encoder_delay_samples);
        item.encoder_padding_samples = Some(self.encoder_padding_samples);
        item.waveform_peaks_base64 = Some(self.waveform_peaks_base64.clone());
        item.analysis_version = AppVersionInfo::CURRENT_ANALYSIS_VERSION;
        if !self.duration.is_zero() {
            item.duration_ms = self.duration.as_millis() as u64;
        }
    }
}

#[inline]
pub fn linear_to_db(linear: f64) -> f64 {
    20.0 * linear.max(1e-6).log10()
}

#[inline]
pub fn db_to_linear(db: f64) -> f32 {
    10.0_f64.powf(db / 20.0) as f32
}

/// Single-pass streaming broadcast audio analyzer (EBU R128 LUFS, true peak, RMS envelope,
/// Cold/Ramp/Fade/Rhythmic intro/outro profiles, BPM + beat phase, 200-bar waveform).
pub fn analyze_track(
    provider: &mut dyn SampleProvider,
    silence_threshold_db: f64,
) -> TrackAnalysisResult {
    let sample_rate = provider.sample_rate();
    let sr_f = sample_rate as f64;

    let mut k_filter = EbuR128KWeightingFilter::new(sample_rate);
    let mut bass_filter = StereoBiquadFilter::new();
    bass_filter.configure_low_pass(sr_f, 200.0, 0.7071067811865476);

    let rms_block_frames = ((sr_f * RMS_WINDOW_SECONDS).round() as usize).max(1);
    let onset_hop_frames = ((sr_f * ONSET_HOP_SECONDS).round() as usize).max(1);
    let lufs_sub_block_frames = ((sr_f * 0.1).round() as usize).max(1);

    let mut rms_db_frames = Vec::with_capacity(4096);
    let mut lufs_sub_block_means = Vec::with_capacity(2048);
    let mut onset_strengths = Vec::with_capacity(16384);
    let mut coarse_peaks = Vec::with_capacity(4096);

    let mut rms_sum_sq = 0.0_f64;
    let mut rms_count = 0_usize;

    let mut lufs_sub_sum_sq = 0.0_f64;
    let mut lufs_sub_count = 0_usize;

    let mut onset_bass_sum_sq = 0.0_f64;
    let mut onset_full_sum_sq = 0.0_f64;
    let mut onset_count = 0_usize;
    let mut prev_onset_energy = 0.0_f64;

    let mut coarse_peak = 0.0_f32;
    let mut global_peak = 1e-6_f32;
    let mut total_frames: u64 = 0;

    let mut read_buf = vec![0.0_f32; 8192];
    loop {
        let samples_read = provider.read(&mut read_buf);
        if samples_read == 0 {
            break;
        }
        let frames_read = samples_read / 2;
        for f in 0..frames_read {
            let l = read_buf[f * 2];
            let r = read_buf[f * 2 + 1];

            let abs_peak = l.abs().max(r.abs());
            if abs_peak > global_peak {
                global_peak = abs_peak;
            }
            if abs_peak > coarse_peak {
                coarse_peak = abs_peak;
            }

            let mono_sq = 0.5 * ((l as f64) * (l as f64) + (r as f64) * (r as f64));
            rms_sum_sq += mono_sq;
            rms_count += 1;

            let (k_l, k_r) = k_filter.process_frame(l, r);
            lufs_sub_sum_sq += k_l * k_l + k_r * k_r;
            lufs_sub_count += 1;

            let (b_l, b_r) = bass_filter.process_frame(l as f64, r as f64);
            onset_bass_sum_sq += 0.5 * (b_l * b_l + b_r * b_r);
            onset_full_sum_sq += mono_sq;
            onset_count += 1;

            total_frames += 1;

            if rms_count >= rms_block_frames {
                let rms = (rms_sum_sq / rms_count as f64).sqrt();
                rms_db_frames.push(linear_to_db(rms));
                coarse_peaks.push(coarse_peak);
                rms_sum_sq = 0.0;
                rms_count = 0;
                coarse_peak = 0.0;
            }

            if lufs_sub_count >= lufs_sub_block_frames {
                lufs_sub_block_means.push(lufs_sub_sum_sq / lufs_sub_count as f64);
                lufs_sub_sum_sq = 0.0;
                lufs_sub_count = 0;
            }

            if onset_count >= onset_hop_frames {
                let bass_rms = (onset_bass_sum_sq / onset_count as f64).sqrt();
                let full_rms = (onset_full_sum_sq / onset_count as f64).sqrt();
                let combined_energy = 0.65 * bass_rms + 0.35 * full_rms;
                let flux = (combined_energy - prev_onset_energy).max(0.0);
                prev_onset_energy = prev_onset_energy * 0.6 + combined_energy * 0.4;
                onset_strengths.push(flux as f32);
                onset_bass_sum_sq = 0.0;
                onset_full_sum_sq = 0.0;
                onset_count = 0;
            }
        }
    }

    if rms_count > 0 {
        let rms = (rms_sum_sq / rms_count as f64).sqrt();
        rms_db_frames.push(linear_to_db(rms));
        coarse_peaks.push(coarse_peak);
    }
    if lufs_sub_count > 0 {
        lufs_sub_block_means.push(lufs_sub_sum_sq / lufs_sub_count as f64);
    }

    let duration = Duration::from_secs_f64(total_frames as f64 / sr_f);
    let integrated_lufs = compute_ebu_r128_integrated_lufs(&lufs_sub_block_means);
    let true_peak_db = linear_to_db(global_peak as f64);

    let (cue_in_ms, mix_out_ms, cue_out_ms, intro_profile, outro_profile) =
        analyze_energy_envelope(&rms_db_frames, duration, integrated_lufs, silence_threshold_db);

    let (bpm, bpm_confidence, first_beat_ms, outro_beat_ms) =
        estimate_bpm_and_phase(&onset_strengths, duration, cue_in_ms, mix_out_ms);

    let waveform_peaks_base64 = encode_waveform_bins(&coarse_peaks, WAVEFORM_BINS);

    TrackAnalysisResult {
        duration,
        loudness_lufs: integrated_lufs,
        true_peak_db,
        bpm,
        bpm_confidence,
        first_beat_ms,
        outro_beat_ms,
        auto_cue_in_ms: cue_in_ms,
        auto_mix_out_ms: mix_out_ms,
        auto_cue_out_ms: cue_out_ms,
        intro_profile,
        outro_profile,
        encoder_delay_samples: 0,
        encoder_padding_samples: 0,
        waveform_peaks_base64,
    }
}

fn compute_ebu_r128_integrated_lufs(sub_blocks_100ms: &[f64]) -> f64 {
    if sub_blocks_100ms.is_empty() {
        return -24.0;
    }

    let mut block_powers = Vec::with_capacity(sub_blocks_100ms.len());
    if sub_blocks_100ms.len() < 4 {
        let sum: f64 = sub_blocks_100ms.iter().sum();
        block_powers.push(sum / sub_blocks_100ms.len() as f64);
    } else {
        for i in 0..=sub_blocks_100ms.len() - 4 {
            let mean = 0.25
                * (sub_blocks_100ms[i]
                    + sub_blocks_100ms[i + 1]
                    + sub_blocks_100ms[i + 2]
                    + sub_blocks_100ms[i + 3]);
            block_powers.push(mean);
        }
    }

    let abs_gate_power = 10.0_f64.powf((-70.0 + 0.691) / 10.0);
    let mut abs_sum = 0.0;
    let mut abs_count = 0usize;
    for &p in &block_powers {
        if p > abs_gate_power {
            abs_sum += p;
            abs_count += 1;
        }
    }
    if abs_count == 0 {
        return -40.0;
    }

    let ungated_lufs = -0.691 + 10.0 * (abs_sum / abs_count as f64).log10();
    let rel_gate_lufs = ungated_lufs - 10.0;
    let rel_gate_power = 10.0_f64.powf((rel_gate_lufs + 0.691) / 10.0);

    let mut rel_sum = 0.0;
    let mut rel_count = 0usize;
    for &p in &block_powers {
        if p > abs_gate_power && p > rel_gate_power {
            rel_sum += p;
            rel_count += 1;
        }
    }

    if rel_count == 0 {
        return ungated_lufs.clamp(-60.0, 0.0);
    }
    (-0.691 + 10.0 * (rel_sum / rel_count as f64).log10()).clamp(-60.0, 0.0)
}

fn analyze_energy_envelope(
    rms_db: &[f64],
    duration: Duration,
    integrated_lufs: f64,
    silence_threshold_db: f64,
) -> (i32, i32, i32, TrackEdgeProfile, TrackEdgeProfile) {
    let total_ms = (duration.as_secs_f64() * 1000.0).round() as i32;
    if rms_db.len() < 4 || total_ms < 500 {
        return (0, total_ms, total_ms, TrackEdgeProfile::Cold, TrackEdgeProfile::Cold);
    }

    let frame_ms = RMS_WINDOW_SECONDS * 1000.0;
    let effective_silence_db = silence_threshold_db.clamp(-66.0, -24.0);
    let mix_trigger_db = (integrated_lufs - 16.0).clamp(effective_silence_db + 6.0, -18.0);
    let body_energy_db = (integrated_lufs - 4.0).clamp(-34.0, -6.0);

    let mut cue_in_frame = 0usize;
    let max_head_frame = (rms_db.len() - 2).min((15000.0 / frame_ms) as usize);
    for i in 0..max_head_frame {
        if rms_db[i] >= effective_silence_db && rms_db[i + 1] >= effective_silence_db {
            cue_in_frame = i.saturating_sub(1);
            break;
        }
    }
    let cue_in_ms = (cue_in_frame as f64 * frame_ms).round() as i32;

    let mut cue_out_frame = rms_db.len() - 1;
    let min_tail_frame = (cue_in_frame + 4).max(rms_db.len().saturating_sub((35000.0 / frame_ms) as usize));
    for i in (min_tail_frame..rms_db.len()).rev() {
        if rms_db[i] >= effective_silence_db {
            cue_out_frame = (rms_db.len() - 1).min(i + 2);
            break;
        }
    }
    let cue_out_ms = total_ms.min(((cue_out_frame + 1) as f64 * frame_ms).round() as i32);

    let intro_profile = classify_intro(rms_db, cue_in_frame, body_energy_db, frame_ms);

    let tail_scan_start = (cue_in_frame + 10).max(cue_out_frame.saturating_sub((25000.0 / frame_ms) as usize));
    let mut mix_out_frame = cue_out_frame;
    for i in (tail_scan_start..=cue_out_frame).rev() {
        if rms_db[i] >= mix_trigger_db {
            mix_out_frame = cue_out_frame.min(i + 2);
            break;
        }
    }

    let outro_profile = classify_outro(rms_db, cue_out_frame, mix_out_frame, body_energy_db, frame_ms);
    let low_bound = (cue_in_ms + 250).min(cue_out_ms);
    let mut mix_out_ms = ((mix_out_frame as f64 * frame_ms).round() as i32).clamp(low_bound, cue_out_ms);

    if outro_profile == TrackEdgeProfile::Rhythmic && cue_out_ms - cue_in_ms > 30_000 {
        let earlier_mix = (cue_in_ms + 15_000).max(cue_out_ms - 6_500);
        mix_out_ms = mix_out_ms.min(earlier_mix);
    }

    (cue_in_ms, mix_out_ms, cue_out_ms, intro_profile, outro_profile)
}

fn classify_intro(rms_db: &[f64], cue_in_frame: usize, body_energy_db: f64, frame_ms: f64) -> TrackEdgeProfile {
    let half_sec_frames = ((500.0 / frame_ms) as usize).max(2);
    let four_sec_frames = ((4000.0 / frame_ms) as usize).max(8);
    if cue_in_frame + half_sec_frames >= rms_db.len() {
        return TrackEdgeProfile::Cold;
    }

    let mut immediate_peak = f64::NEG_INFINITY;
    for &v in &rms_db[cue_in_frame..rms_db.len().min(cue_in_frame + half_sec_frames)] {
        if v > immediate_peak {
            immediate_peak = v;
        }
    }
    if immediate_peak >= body_energy_db - 3.5 {
        return TrackEdgeProfile::Cold;
    }

    let limit = rms_db.len().min(cue_in_frame + four_sec_frames);
    let reach_frame = (cue_in_frame..limit).find(|&i| rms_db[i] >= body_energy_db - 4.0);
    let Some(rf) = reach_frame else {
        return TrackEdgeProfile::Fade;
    };

    let rise_ms = (rf - cue_in_frame) as f64 * frame_ms;
    if rise_ms <= 800.0 {
        TrackEdgeProfile::Cold
    } else {
        TrackEdgeProfile::Ramp
    }
}

fn classify_outro(
    rms_db: &[f64],
    cue_out_frame: usize,
    mix_out_frame: usize,
    body_energy_db: f64,
    frame_ms: f64,
) -> TrackEdgeProfile {
    let fade_tail_frames = cue_out_frame.saturating_sub(mix_out_frame);
    let fade_tail_seconds = fade_tail_frames as f64 * frame_ms / 1000.0;
    if fade_tail_seconds >= 2.2 {
        return TrackEdgeProfile::Fade;
    }

    let window_frames = ((6000.0 / frame_ms) as usize).max(8);
    let start = cue_out_frame.saturating_sub(window_frames);
    if cue_out_frame.saturating_sub(start) < 12 {
        return TrackEdgeProfile::Cold;
    }

    let mid = (start + cue_out_frame) / 2;
    let first_half_avg = average_db(rms_db, start, mid);
    let second_half_avg = average_db(rms_db, mid, cue_out_frame);
    let drop_db = first_half_avg - second_half_avg;
    if drop_db >= 6.5 {
        return TrackEdgeProfile::Fade;
    }

    let mean = average_db(rms_db, start, cue_out_frame);
    let count = (cue_out_frame - start).max(1);
    let variance: f64 = rms_db[start..cue_out_frame]
        .iter()
        .map(|&v| {
            let d = v - mean;
            d * d
        })
        .sum();
    let std_dev = (variance / count as f64).sqrt();

    if second_half_avg >= body_energy_db - 7.0 && std_dev >= 1.8 && fade_tail_seconds < 1.2 {
        return TrackEdgeProfile::Rhythmic;
    }
    if fade_tail_seconds < 1.4 {
        TrackEdgeProfile::Cold
    } else {
        TrackEdgeProfile::Fade
    }
}

fn average_db(values: &[f64], start: usize, end: usize) -> f64 {
    if end <= start || start >= values.len() {
        return -60.0;
    }
    let end = end.min(values.len());
    let sum: f64 = values[start..end].iter().sum();
    sum / (end - start) as f64
}

fn estimate_bpm_and_phase(
    onsets: &[f32],
    duration: Duration,
    cue_in_ms: i32,
    mix_out_ms: i32,
) -> (f64, f64, i32, i32) {
    if onsets.len() < 400 || duration.as_secs_f64() < 12.0 {
        return (0.0, 0.0, cue_in_ms, mix_out_ms);
    }

    let hop_rate = (1.0 / ONSET_HOP_SECONDS).round() as usize; // 100 Hz
    let max_analyze_frames = onsets.len().min(90 * hop_rate);
    let start_idx = (onsets.len() - max_analyze_frames) / 2;
    let n = max_analyze_frames.min(onsets.len() - start_idx);

    let mean: f64 = onsets[start_idx..start_idx + n]
        .iter()
        .map(|&v| v as f64)
        .sum::<f64>()
        / n as f64;

    let mut centered = vec![0.0_f32; n];
    let mut energy = 0.0_f64;
    for i in 0..n {
        let v = (onsets[start_idx + i] - (mean * 0.8) as f32).max(0.0);
        centered[i] = v;
        energy += (v as f64) * (v as f64);
    }
    if energy < 1e-6 {
        return (0.0, 0.0, cue_in_ms, mix_out_ms);
    }

    let min_lag = (60.0 * hop_rate as f64 / 180.0).floor() as usize;
    let max_lag = (60.0 * hop_rate as f64 / 65.0).ceil() as usize;
    let mut acf = vec![0.0_f64; max_lag + 1];

    let mut best_score = 0.0_f64;
    let mut best_lag = 0usize;
    let mut score_sum = 0.0_f64;
    let mut score_count = 0usize;

    for lag in min_lag..=max_lag {
        let limit = n.saturating_sub(lag);
        if limit == 0 {
            continue;
        }
        let mut sum = 0.0_f64;
        for i in 0..limit {
            sum += centered[i] as f64 * centered[i + lag] as f64;
        }
        let mut harmonic = 0.0_f64;
        let lag2 = lag * 2;
        if lag2 < n {
            let lim2 = n - lag2;
            for i in 0..lim2 {
                harmonic += centered[i] as f64 * centered[i + lag2] as f64;
            }
            harmonic /= lim2.max(1) as f64;
        }
        let base_corr = sum / limit.max(1) as f64;
        let bpm = 60.0 * hop_rate as f64 / lag as f64;
        let prior = (-0.5 * ((bpm / 120.0).ln() / 0.42).powi(2)).exp();
        let score = (base_corr + 0.5 * harmonic) * (0.7 + 0.3 * prior);
        acf[lag] = score;
        score_sum += score;
        score_count += 1;
        if score > best_score {
            best_score = score;
            best_lag = lag;
        }
    }

    if best_lag == 0 || best_score <= 1e-9 {
        return (0.0, 0.0, cue_in_ms, mix_out_ms);
    }

    let mut refined_lag = best_lag as f64;
    if best_lag > min_lag && best_lag < max_lag {
        let y0 = acf[best_lag - 1];
        let y1 = acf[best_lag];
        let y2 = acf[best_lag + 1];
        let denom = y0 - 2.0 * y1 + y2;
        if denom.abs() > 1e-12 {
            let delta = (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5);
            refined_lag = best_lag as f64 + delta;
        }
    }

    let detected_bpm = 60.0 * hop_rate as f64 / refined_lag;
    let avg_score = score_sum / score_count.max(1) as f64;
    let ratio = best_score / avg_score.max(1e-9);
    let confidence = ((ratio - 1.15) / 2.2).clamp(0.0, 1.0);

    let total_ms = (duration.as_secs_f64() * 1000.0) as i32;
    let first_beat_ms = find_beat_anchor_ms(
        onsets,
        hop_rate,
        refined_lag,
        cue_in_ms,
        total_ms.min(cue_in_ms + 20_000),
        true,
    );
    let outro_beat_ms = find_beat_anchor_ms(
        onsets,
        hop_rate,
        refined_lag,
        cue_in_ms.max(mix_out_ms - 20_000),
        mix_out_ms,
        false,
    );

    (detected_bpm, confidence, first_beat_ms, outro_beat_ms)
}

fn find_beat_anchor_ms(
    onsets: &[f32],
    hop_rate: usize,
    beat_lag: f64,
    window_start_ms: i32,
    window_end_ms: i32,
    prefer_earliest: bool,
) -> i32 {
    if onsets.is_empty() {
        return if prefer_earliest {
            window_start_ms
        } else {
            window_end_ms
        };
    }
    let start = ((window_start_ms.max(0) as f64 / 1000.0 * hop_rate as f64) as usize)
        .min(onsets.len().saturating_sub(1));
    let end = ((window_end_ms.max(0) as f64 / 1000.0 * hop_rate as f64) as usize)
        .clamp(start, onsets.len());
    let period = (beat_lag.round() as usize).max(1);
    if end.saturating_sub(start) < period * 2 {
        return if prefer_earliest {
            window_start_ms
        } else {
            window_end_ms
        };
    }

    let mut best_phase_score = -1.0_f64;
    let mut best_phase = 0usize;
    for phase in 0..period {
        let mut score = 0.0_f64;
        let mut hits = 0usize;
        let mut idx = (start + phase) as f64;
        while idx < end as f64 {
            let i = idx.round() as usize;
            if i < onsets.len() {
                score += onsets[i] as f64;
                hits += 1;
            }
            idx += beat_lag;
        }
        if hits > 0 && score / hits as f64 > best_phase_score {
            best_phase_score = score / hits as f64;
            best_phase = phase;
        }
    }

    if prefer_earliest {
        return (((start + best_phase) as f64) * 1000.0 / hop_rate as f64).round() as i32;
    }

    let mut last_beat = (start + best_phase) as f64;
    while last_beat + beat_lag <= end as f64 {
        last_beat += beat_lag;
    }
    (last_beat * 1000.0 / hop_rate as f64).round() as i32
}

fn encode_waveform_bins(coarse_peaks: &[f32], bin_count: usize) -> String {
    if coarse_peaks.is_empty() {
        return String::new();
    }
    let max_peak = coarse_peaks
        .iter()
        .copied()
        .fold(0.001_f32, f32::max);
    let mut bins = vec![0u8; bin_count];
    for (b, slot) in bins.iter_mut().enumerate() {
        let from = (b * coarse_peaks.len()) / bin_count;
        let to = (((b + 1) * coarse_peaks.len()) / bin_count).max(from + 1).min(coarse_peaks.len());
        let mut peak = 0.0_f32;
        for &p in &coarse_peaks[from..to] {
            if p > peak {
                peak = p;
            }
        }
        let normalized = (peak / max_peak).clamp(0.0, 1.0) as f64;
        let visual = normalized.powf(0.72);
        *slot = (visual * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    base64::engine::general_purpose::STANDARD.encode(bins)
}
