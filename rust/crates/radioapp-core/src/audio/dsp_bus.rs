use std::sync::{Arc, Mutex};

use super::analyzer::{db_to_linear, linear_to_db};
use super::biquad::EbuR128KWeightingFilter;
use super::sample_provider::{SampleProvider, BROADCAST_CHANNELS, BROADCAST_SAMPLE_RATE};

pub type BroadcastTapCallback = Arc<dyn Fn(&[u8]) + Send + Sync>;

#[derive(Debug, Clone, Copy)]
pub struct AudioTelemetrySnapshot {
    pub peak_left_db: f64,
    pub peak_right_db: f64,
    pub rms_left_db: f64,
    pub rms_right_db: f64,
    pub momentary_lufs: f64,
    pub limiter_gain_reduction_db: f64,
    pub consecutive_silence_seconds: f64,
    pub is_clipping: bool,
}

impl Default for AudioTelemetrySnapshot {
    fn default() -> Self {
        Self {
            peak_left_db: -72.0,
            peak_right_db: -72.0,
            rms_left_db: -72.0,
            rms_right_db: -72.0,
            momentary_lufs: -70.0,
            limiter_gain_reduction_db: 0.0,
            consecutive_silence_seconds: 0.0,
            is_clipping: false,
        }
    }
}

pub struct OverlayChannel {
    pub key: String,
    pub provider: Box<dyn SampleProvider>,
    pub gain: f32,
    pub duck_program: bool,
    pub duck_linear_target: f32,
}

impl OverlayChannel {
    pub fn new(
        key: impl Into<String>,
        provider: Box<dyn SampleProvider>,
        gain: f32,
        duck_program: bool,
        duck_db: f64,
    ) -> Self {
        Self {
            key: key.into(),
            provider,
            gain: gain.clamp(0.0, 2.0),
            duck_program,
            duck_linear_target: db_to_linear(duck_db.clamp(-24.0, 0.0)),
        }
    }
}

struct MixerBusInner {
    program_source: Box<dyn SampleProvider>,
    overlays: Vec<OverlayChannel>,
    overlay_buf: Vec<f32>,
    current_duck_gain: f32,
    manual_mic_duck_active: bool,
    manual_mic_duck_target: f32,
}

/// Mixes primary Program Deck audio with concurrent Cartwall pads, Sweeper overlays, and Mic Talk-Over.
#[derive(Clone)]
pub struct BroadcastMixerBus {
    inner: Arc<Mutex<MixerBusInner>>,
}

impl BroadcastMixerBus {
    pub fn new(program_source: Box<dyn SampleProvider>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(MixerBusInner {
                program_source,
                overlays: Vec::new(),
                overlay_buf: Vec::new(),
                current_duck_gain: 1.0,
                manual_mic_duck_active: false,
                manual_mic_duck_target: 0.25,
            })),
        }
    }

    pub fn has_active_overlays(&self) -> bool {
        !self.inner.lock().unwrap().overlays.is_empty()
    }

    pub fn add_overlay(&self, channel: OverlayChannel) {
        let mut g = self.inner.lock().unwrap();
        g.overlays.retain(|o| !o.key.eq_ignore_ascii_case(&channel.key));
        g.overlays.push(channel);
    }

    pub fn stop_overlay(&self, key: &str) {
        let mut g = self.inner.lock().unwrap();
        g.overlays.retain(|o| !o.key.eq_ignore_ascii_case(key));
    }

    pub fn clear_all_overlays(&self) {
        self.inner.lock().unwrap().overlays.clear();
    }

    pub fn set_mic_ducking(&self, active: bool, duck_db: f64) {
        let mut g = self.inner.lock().unwrap();
        g.manual_mic_duck_active = active;
        g.manual_mic_duck_target = db_to_linear(duck_db.clamp(-24.0, 0.0));
    }
}

impl SampleProvider for BroadcastMixerBus {
    fn read(&mut self, buffer: &mut [f32]) -> usize {
        let mut g = self.inner.lock().unwrap();
        let count = buffer.len();
        let program_read = g.program_source.read(buffer);

        if program_read == 0 && g.overlays.is_empty() {
            return 0;
        }

        let output_samples = if !g.overlays.is_empty() && program_read < count {
            buffer[program_read..count].fill(0.0);
            count
        } else {
            program_read
        };

        let frames = output_samples / BROADCAST_CHANNELS;
        let mut duck_until_frame = if g.manual_mic_duck_active { frames } else { 0 };
        let mut active_duck_target = if g.manual_mic_duck_active {
            g.manual_mic_duck_target
        } else {
            1.0
        };

        let overlay_count = g.overlays.len();
        let mut reads = Vec::with_capacity(overlay_count);
        if overlay_count > 0 {
            let needed = output_samples * overlay_count;
            if g.overlay_buf.len() < needed {
                g.overlay_buf.resize(needed, 0.0);
            }
            for idx in 0..overlay_count {
                let slice_start = idx * output_samples;
                let slice_end = slice_start + output_samples;
                let mut temp = vec![0.0_f32; output_samples];
                let r = g.overlays[idx].provider.read(&mut temp);
                g.overlay_buf[slice_start..slice_end].copy_from_slice(&temp);
                let duck_prog = g.overlays[idx].duck_program;
                let duck_target = g.overlays[idx].duck_linear_target;
                let gain = g.overlays[idx].gain;
                if duck_prog && r > 0 {
                    active_duck_target = active_duck_target.min(duck_target);
                    duck_until_frame = duck_until_frame.max(r / BROADCAST_CHANNELS);
                }
                reads.push((r, gain));
            }
        }

        let attack_coeff = 1.0 - (-1.0_f32 / (0.015 * BROADCAST_SAMPLE_RATE as f32)).exp();
        let release_coeff = 1.0 - (-1.0_f32 / (0.250 * BROADCAST_SAMPLE_RATE as f32)).exp();

        for f in 0..frames {
            let frame_target = if f < duck_until_frame {
                active_duck_target
            } else {
                1.0
            };
            let coeff = if frame_target < g.current_duck_gain {
                attack_coeff
            } else {
                release_coeff
            };
            g.current_duck_gain += (frame_target - g.current_duck_gain) * coeff;
            let s = f * BROADCAST_CHANNELS;
            buffer[s] *= g.current_duck_gain;
            buffer[s + 1] *= g.current_duck_gain;
        }

        if overlay_count > 0 {
            for (idx, &(r, gain)) in reads.iter().enumerate() {
                if r > 0 {
                    let slice_start = idx * output_samples;
                    for i in 0..r {
                        buffer[i] += g.overlay_buf[slice_start + i] * gain;
                    }
                }
            }
            let mut idx = 0usize;
            g.overlays.retain(|_| {
                let keep = reads[idx].0 >= output_samples;
                idx += 1;
                keep
            });
        }

        output_samples
    }
}

const LOOKAHEAD_FRAMES: usize = 220; // 5.0 ms @ 44.1 kHz

struct MasterDspInner {
    source: Box<dyn SampleProvider>,
    broadcast_tap: Option<BroadcastTapCallback>,
    meter_k_filter: EbuR128KWeightingFilter,
    delay_l: [f32; LOOKAHEAD_FRAMES],
    delay_r: [f32; LOOKAHEAD_FRAMES],
    delay_index: usize,
    limiter_gain: f32,
    release_coeff: f32,
    limiter_enabled: bool,
    master_gain_linear: f32,
    ceiling_linear: f32,
    silence_threshold_db: f64,
    momentary_power: f64,
    momentary_alpha: f64,
    consecutive_silence_seconds: f64,
    latest_telemetry: AudioTelemetrySnapshot,
    pcm_scratch: Vec<u8>,
}

/// Broadcast Master DSP stage: Gain + 5ms Lookahead True-Peak Limiter + Telemetry + Pre-Monitor PCM16 Tap.
#[derive(Clone)]
pub struct MasterDspProcessor {
    inner: Arc<Mutex<MasterDspInner>>,
}

impl MasterDspProcessor {
    pub fn new(
        source: Box<dyn SampleProvider>,
        broadcast_tap: Option<BroadcastTapCallback>,
    ) -> Self {
        Self {
            inner: Arc::new(Mutex::new(MasterDspInner {
                source,
                broadcast_tap,
                meter_k_filter: EbuR128KWeightingFilter::new(BROADCAST_SAMPLE_RATE),
                delay_l: [0.0; LOOKAHEAD_FRAMES],
                delay_r: [0.0; LOOKAHEAD_FRAMES],
                delay_index: 0,
                limiter_gain: 1.0,
                release_coeff: 1.0 - (-1.0_f32 / (0.080 * BROADCAST_SAMPLE_RATE as f32)).exp(),
                limiter_enabled: true,
                master_gain_linear: 1.0,
                ceiling_linear: 0.89125,
                silence_threshold_db: -50.0,
                momentary_power: 0.0,
                momentary_alpha: 1.0 - (-1.0_f64 / (0.400 * BROADCAST_SAMPLE_RATE as f64)).exp(),
                consecutive_silence_seconds: 0.0,
                latest_telemetry: AudioTelemetrySnapshot::default(),
                pcm_scratch: Vec::with_capacity(8192),
            })),
        }
    }

    pub fn set_broadcast_tap(&self, tap: Option<BroadcastTapCallback>) {
        self.inner.lock().unwrap().broadcast_tap = tap;
    }

    pub fn configure(
        &self,
        master_gain_db: f64,
        limiter_enabled: bool,
        true_peak_ceiling_db: f64,
        silence_threshold_db: f64,
    ) {
        let mut g = self.inner.lock().unwrap();
        g.master_gain_linear = db_to_linear(master_gain_db.clamp(-24.0, 12.0));
        g.limiter_enabled = limiter_enabled;
        g.ceiling_linear = db_to_linear(true_peak_ceiling_db.clamp(-6.0, -0.1));
        g.silence_threshold_db = silence_threshold_db.clamp(-72.0, -24.0);
    }

    pub fn reset_silence_counter(&self) {
        let mut g = self.inner.lock().unwrap();
        g.consecutive_silence_seconds = 0.0;
        g.latest_telemetry.consecutive_silence_seconds = 0.0;
    }

    pub fn latest_telemetry(&self) -> AudioTelemetrySnapshot {
        self.inner.lock().unwrap().latest_telemetry
    }
}

impl SampleProvider for MasterDspProcessor {
    fn read(&mut self, buffer: &mut [f32]) -> usize {
        let mut g = self.inner.lock().unwrap();
        let read = g.source.read(buffer);
        if read == 0 {
            return 0;
        }

        let master_gain = g.master_gain_linear;
        let limiter_on = g.limiter_enabled;
        let ceiling = g.ceiling_linear;
        let release_coeff = g.release_coeff;

        let mut peak_l = 1e-6_f32;
        let mut peak_r = 1e-6_f32;
        let mut sum_sq_l = 0.0_f64;
        let mut sum_sq_r = 0.0_f64;
        let mut min_limiter_gain = 1.0_f32;
        let mut clipped = false;

        let frames = read / BROADCAST_CHANNELS;
        for f in 0..frames {
            let s = f * BROADCAST_CHANNELS;
            let in_l = buffer[s] * master_gain;
            let in_r = buffer[s + 1] * master_gain;

            let (out_l, out_r) = if limiter_on {
                let idx = g.delay_index;
                let delayed_l = g.delay_l[idx];
                let delayed_r = g.delay_r[idx];
                g.delay_l[idx] = in_l;
                g.delay_r[idx] = in_r;
                g.delay_index = (idx + 1) % LOOKAHEAD_FRAMES;

                let detector_peak = in_l
                    .abs()
                    .max(in_r.abs())
                    .max(delayed_l.abs().max(delayed_r.abs()));
                let desired_gain = if detector_peak > ceiling {
                    ceiling / detector_peak
                } else {
                    1.0
                };

                if desired_gain < g.limiter_gain {
                    g.limiter_gain += (desired_gain - g.limiter_gain) * 0.25;
                } else {
                    g.limiter_gain += (desired_gain - g.limiter_gain) * release_coeff;
                }

                if g.limiter_gain < min_limiter_gain {
                    min_limiter_gain = g.limiter_gain;
                }

                (
                    (delayed_l * g.limiter_gain).clamp(-ceiling, ceiling),
                    (delayed_r * g.limiter_gain).clamp(-ceiling, ceiling),
                )
            } else {
                if in_l.abs() > 0.999 || in_r.abs() > 0.999 {
                    clipped = true;
                }
                (in_l.clamp(-1.0, 1.0), in_r.clamp(-1.0, 1.0))
            };

            buffer[s] = out_l;
            buffer[s + 1] = out_r;

            let abs_l = out_l.abs();
            let abs_r = out_r.abs();
            if abs_l > peak_l {
                peak_l = abs_l;
            }
            if abs_r > peak_r {
                peak_r = abs_r;
            }
            sum_sq_l += (out_l as f64) * (out_l as f64);
            sum_sq_r += (out_r as f64) * (out_r as f64);

            let (k_l, k_r) = g.meter_k_filter.process_frame(out_l, out_r);
            let alpha = g.momentary_alpha;
            g.momentary_power += ((k_l * k_l + k_r * k_r) - g.momentary_power) * alpha;
        }

        let rms_l = (sum_sq_l / frames.max(1) as f64).sqrt();
        let rms_r = (sum_sq_r / frames.max(1) as f64).sqrt();
        let rms_combined_db = linear_to_db(rms_l.max(rms_r));
        let block_sec = frames as f64 / BROADCAST_SAMPLE_RATE as f64;

        if rms_combined_db < g.silence_threshold_db {
            g.consecutive_silence_seconds += block_sec;
        } else {
            g.consecutive_silence_seconds = 0.0;
        }

        let momentary_lufs = if g.momentary_power > 1e-10 {
            (-0.691 + 10.0 * g.momentary_power.log10()).clamp(-70.0, 0.0)
        } else {
            -70.0
        };
        let gr_db = if min_limiter_gain < 0.999 {
            -linear_to_db(min_limiter_gain as f64)
        } else {
            0.0
        };

        g.latest_telemetry = AudioTelemetrySnapshot {
            peak_left_db: linear_to_db(peak_l as f64),
            peak_right_db: linear_to_db(peak_r as f64),
            rms_left_db: linear_to_db(rms_l),
            rms_right_db: linear_to_db(rms_r),
            momentary_lufs,
            limiter_gain_reduction_db: gr_db,
            consecutive_silence_seconds: g.consecutive_silence_seconds,
            is_clipping: clipped,
        };

        if let Some(tap) = g.broadcast_tap.clone() {
            g.pcm_scratch.clear();
            g.pcm_scratch.reserve(read * 2);
            for &sample_f in &buffer[..read] {
                let sample = (sample_f as f64 * 32767.0).clamp(-32768.0, 32767.0) as i16;
                g.pcm_scratch.extend_from_slice(&sample.to_le_bytes());
            }
            let bytes = g.pcm_scratch.clone();
            drop(g);
            tap(&bytes);
        }

        read
    }
}

struct MonitorInner {
    source: Box<dyn SampleProvider>,
    target_gain: f32,
    smoothed_gain: f32,
    muted: bool,
}

/// Post-Broadcast-Tap Local Monitor Volume & Mute stage.
#[derive(Clone)]
pub struct LocalMonitorVolumeProvider {
    inner: Arc<Mutex<MonitorInner>>,
}

impl LocalMonitorVolumeProvider {
    pub fn new(source: Box<dyn SampleProvider>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(MonitorInner {
                source,
                target_gain: 0.85,
                smoothed_gain: 0.85,
                muted: false,
            })),
        }
    }

    pub fn set_monitor_state(&self, volume: f64, muted: bool) {
        let mut g = self.inner.lock().unwrap();
        g.target_gain = volume.clamp(0.0, 1.0) as f32;
        g.muted = muted;
    }
}

impl SampleProvider for LocalMonitorVolumeProvider {
    fn read(&mut self, buffer: &mut [f32]) -> usize {
        let mut g = self.inner.lock().unwrap();
        let read = g.source.read(buffer);
        if read == 0 {
            return 0;
        }
        let target = if g.muted { 0.0 } else { g.target_gain };
        let mut i = 0;
        while i < read {
            g.smoothed_gain += (target - g.smoothed_gain) * 0.005;
            buffer[i] *= g.smoothed_gain;
            if i + 1 < read {
                buffer[i + 1] *= g.smoothed_gain;
            }
            i += 2;
        }
        read
    }
}
