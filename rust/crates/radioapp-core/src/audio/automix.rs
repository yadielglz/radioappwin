use std::f64::consts::PI;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::biquad::LinkwitzRileyCrossover;
use super::sample_provider::{SampleProvider, BROADCAST_CHANNELS, BROADCAST_SAMPLE_RATE};
use super::transition::{TrackCueSnapshot, TransitionPlan, TransitionPlanner, TransitionSettings};
use super::wsola::WsolaTimeStretcher;
use crate::models::{CrossfadeCurve, TransitionMode};

pub type PreloadedTrackStartedCallback = Arc<dyn Fn(String, Option<TransitionPlan>) + Send + Sync>;
pub type TrackQueueExhaustedCallback = Arc<dyn Fn() + Send + Sync>;

pub struct ManagedTrackStream {
    pub cue: TrackCueSnapshot,
    pub stretcher: WsolaTimeStretcher,
    pub static_replay_gain: f32,
    frames_read: i64,
    sample_rate: u32,
}

impl ManagedTrackStream {
    pub fn new(cue: TrackCueSnapshot, provider: Box<dyn SampleProvider>) -> Self {
        let sample_rate = provider.sample_rate();
        Self {
            cue,
            stretcher: WsolaTimeStretcher::new(provider),
            static_replay_gain: 1.0,
            frames_read: 0,
            sample_rate,
        }
    }

    pub fn position(&self) -> Duration {
        Duration::from_secs_f64((self.frames_read.max(0) as f64) / self.sample_rate as f64)
    }

    pub fn duration(&self) -> Duration {
        self.cue.duration
    }

    pub fn read_frames(&mut self, buffer: &mut [f32]) -> usize {
        let read = self.stretcher.read(buffer);
        if read > 0 {
            let frames = (read as f64 / 2.0) * self.stretcher.tempo();
            self.frames_read += frames.round() as i64;
        }
        read
    }

    pub fn seek(&mut self, position: Duration) {
        let clamped = position.min(self.cue.duration);
        self.stretcher.seek_source(clamped.as_secs_f64());
        self.frames_read = (clamped.as_secs_f64() * self.sample_rate as f64).round() as i64;
    }
}

struct AutoMixState {
    outgoing_crossover: LinkwitzRileyCrossover,
    incoming_crossover: LinkwitzRileyCrossover,
    current: Option<ManagedTrackStream>,
    next: Option<ManagedTrackStream>,
    outgoing_fading: Option<ManagedTrackStream>,
    planned_next_transition: Option<TransitionPlan>,
    active_transition: Option<TransitionPlan>,
    settings: TransitionSettings,
    playset_mode_override: Option<TransitionMode>,
    fade_total_frames: usize,
    fade_completed_frames: usize,
    glide_total_frames: f64,
    glide_completed_frames: f64,
    glide_start_tempo: f64,
    out_buf: Vec<f32>,
    in_buf: Vec<f32>,
    user_manual_tempo: f64,
    on_preloaded_started: Option<PreloadedTrackStartedCallback>,
    on_queue_exhausted: Option<TrackQueueExhaustedCallback>,
}

/// Real-time 44.1 kHz stereo float32 AutoMix & RadioGapless sample provider.
#[derive(Clone)]
pub struct AutoMixSampleProvider {
    inner: Arc<Mutex<AutoMixState>>,
}

impl Default for AutoMixSampleProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl AutoMixSampleProvider {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(AutoMixState {
                outgoing_crossover: LinkwitzRileyCrossover::new(BROADCAST_SAMPLE_RATE, 180.0),
                incoming_crossover: LinkwitzRileyCrossover::new(BROADCAST_SAMPLE_RATE, 180.0),
                current: None,
                next: None,
                outgoing_fading: None,
                planned_next_transition: None,
                active_transition: None,
                settings: TransitionSettings::default(),
                playset_mode_override: None,
                fade_total_frames: 0,
                fade_completed_frames: 0,
                glide_total_frames: 0.0,
                glide_completed_frames: 0.0,
                glide_start_tempo: 1.0,
                out_buf: Vec::new(),
                in_buf: Vec::new(),
                user_manual_tempo: 1.0,
                on_preloaded_started: None,
                on_queue_exhausted: None,
            })),
        }
    }

    pub fn set_on_preloaded_started(&self, cb: PreloadedTrackStartedCallback) {
        self.inner.lock().unwrap().on_preloaded_started = Some(cb);
    }

    pub fn set_on_queue_exhausted(&self, cb: TrackQueueExhaustedCallback) {
        self.inner.lock().unwrap().on_queue_exhausted = Some(cb);
    }

    pub fn current_position_and_duration(&self) -> (Duration, Duration) {
        let g = self.inner.lock().unwrap();
        match &g.current {
            Some(c) => (c.position(), c.duration()),
            None => (Duration::ZERO, Duration::ZERO),
        }
    }

    pub fn current_file_path(&self) -> Option<String> {
        self.inner
            .lock()
            .unwrap()
            .current
            .as_ref()
            .map(|c| c.cue.file_path.clone())
    }

    pub fn planned_next_transition(&self) -> Option<TransitionPlan> {
        self.inner.lock().unwrap().planned_next_transition.clone()
    }

    pub fn is_transitioning(&self) -> bool {
        self.inner.lock().unwrap().outgoing_fading.is_some()
    }

    pub fn update_settings(
        &self,
        settings: TransitionSettings,
        playset_mode_override: Option<TransitionMode>,
    ) {
        let mut g = self.inner.lock().unwrap();
        let bass_hz = settings.bass_swap_hz;
        g.settings = settings;
        g.playset_mode_override = playset_mode_override;
        g.outgoing_crossover.configure(BROADCAST_SAMPLE_RATE, bass_hz);
        g.incoming_crossover.configure(BROADCAST_SAMPLE_RATE, bass_hz);

        let settings_clone = g.settings.clone();
        if let Some(cur) = g.current.as_mut() {
            cur.static_replay_gain =
                TransitionPlanner::compute_static_replay_gain(&cur.cue, &settings_clone);
        }
        if let Some(nxt) = g.next.as_mut() {
            nxt.static_replay_gain =
                TransitionPlanner::compute_static_replay_gain(&nxt.cue, &settings_clone);
        }
        recompute_next_transition_locked(&mut g);
    }

    pub fn set_manual_tempo(&self, tempo: f64) {
        let mut g = self.inner.lock().unwrap();
        g.user_manual_tempo = tempo.clamp(0.85, 1.18);
        let manual = g.user_manual_tempo;
        if g.outgoing_fading.is_none() && g.glide_total_frames <= 0.0 {
            if let Some(cur) = g.current.as_mut() {
                cur.stretcher.set_tempo(manual);
            }
        }
    }

    pub fn set_current(&self, mut track: ManagedTrackStream, seek_to_effective_start: bool) {
        let mut g = self.inner.lock().unwrap();
        g.outgoing_fading = None;
        track.static_replay_gain =
            TransitionPlanner::compute_static_replay_gain(&track.cue, &g.settings);
        track.stretcher.set_tempo(g.user_manual_tempo);
        if seek_to_effective_start && track.cue.effective_start() > Duration::ZERO {
            let start = track.cue.effective_start();
            track.seek(start);
        }
        g.current = Some(track);
        g.active_transition = None;
        g.fade_completed_frames = 0;
        g.fade_total_frames = 0;
        g.glide_completed_frames = 0.0;
        g.glide_total_frames = 0.0;
        recompute_next_transition_locked(&mut g);
    }

    pub fn set_next(&self, mut track: ManagedTrackStream) {
        let mut g = self.inner.lock().unwrap();
        track.static_replay_gain =
            TransitionPlanner::compute_static_replay_gain(&track.cue, &g.settings);
        g.next = Some(track);
        recompute_next_transition_locked(&mut g);
    }

    pub fn clear_next(&self) {
        let mut g = self.inner.lock().unwrap();
        g.next = None;
        g.planned_next_transition = None;
    }

    pub fn trigger_manual_crossfade(&self, explicit_next: Option<ManagedTrackStream>) -> bool {
        let (started, cb) = {
            let mut g = self.inner.lock().unwrap();
            if let Some(mut nxt) = explicit_next {
                nxt.static_replay_gain =
                    TransitionPlanner::compute_static_replay_gain(&nxt.cue, &g.settings);
                g.next = Some(nxt);
            }
            let (cur_cue, cur_pos, nxt_cue) = match (&g.current, &g.next) {
                (Some(c), Some(n)) => (c.cue.clone(), c.position(), n.cue.clone()),
                _ => return false,
            };
            let plan = TransitionPlanner::compute_plan(
                &cur_cue,
                &nxt_cue,
                &g.settings,
                true,
                Some(cur_pos),
                None,
            );
            let started = begin_transition_locked(&mut g, plan);
            (started, g.on_preloaded_started.clone())
        };

        if let Some((path, plan)) = started {
            if let Some(cb) = cb {
                cb(path, Some(plan));
            }
            return true;
        }
        false
    }

    pub fn seek_current(&self, position: Duration) {
        if let Some(cur) = self.inner.lock().unwrap().current.as_mut() {
            cur.seek(position);
        }
    }

    pub fn reset(&self) {
        let mut g = self.inner.lock().unwrap();
        g.outgoing_fading = None;
        g.current = None;
        g.next = None;
        g.planned_next_transition = None;
        g.active_transition = None;
        g.fade_completed_frames = 0;
        g.fade_total_frames = 0;
        g.glide_completed_frames = 0.0;
        g.glide_total_frames = 0.0;
        g.user_manual_tempo = 1.0;
    }
}

impl SampleProvider for AutoMixSampleProvider {
    fn read(&mut self, buffer: &mut [f32]) -> usize {
        let mut total_read = 0;
        let total_len = buffer.len();

        while total_read < total_len {
            let mut pending_started: Option<(String, Option<TransitionPlan>, Option<PreloadedTrackStartedCallback>)> = None;
            let mut pending_exhausted: Option<TrackQueueExhaustedCallback> = None;
            let mut should_break = false;

            {
                let mut g = self.inner.lock().unwrap();
                if g.current.is_none() {
                    break;
                }

                if g.outgoing_fading.is_some() {
                    let mixed = read_active_transition_locked(&mut g, &mut buffer[total_read..]);
                    if mixed == 0 {
                        should_break = true;
                    } else {
                        total_read += mixed;
                    }
                } else {
                    let hit_mix_point = match (&g.current, &g.planned_next_transition) {
                        (Some(cur), Some(plan)) => cur.position() >= plan.outgoing_mix_start,
                        _ => false,
                    };

                    if hit_mix_point {
                        if let Some(plan) = g.planned_next_transition.clone() {
                            if let Some((path, started_plan)) = begin_transition_locked(&mut g, plan) {
                                pending_started = Some((path, Some(started_plan), g.on_preloaded_started.clone()));
                            }
                        }
                    } else {
                        let requested = limit_read_samples(
                            g.current.as_ref().unwrap(),
                            g.planned_next_transition.as_ref(),
                            total_len - total_read,
                        );
                        let slice_end = (total_read + requested).min(total_len);
                        let read = g
                            .current
                            .as_mut()
                            .unwrap()
                            .read_frames(&mut buffer[total_read..slice_end]);

                        if read > 0 {
                            apply_static_gain_and_glide_locked(
                                &mut g,
                                &mut buffer[total_read..total_read + read],
                            );
                            total_read += read;

                            let reached_end_without_plan = g.planned_next_transition.is_none()
                                && g.current
                                    .as_ref()
                                    .map(|c| c.position() >= c.cue.effective_end())
                                    .unwrap_or(false);

                            if reached_end_without_plan {
                                match advance_without_crossfade_locked(&mut g) {
                                    Some(path) => {
                                        pending_started = Some((path, None, g.on_preloaded_started.clone()));
                                    }
                                    None => {
                                        pending_exhausted = g.on_queue_exhausted.clone();
                                        should_break = true;
                                    }
                                }
                            }
                        } else {
                            match advance_without_crossfade_locked(&mut g) {
                                Some(path) => {
                                    pending_started = Some((path, None, g.on_preloaded_started.clone()));
                                }
                                None => {
                                    pending_exhausted = g.on_queue_exhausted.clone();
                                    should_break = true;
                                }
                            }
                        }
                    }
                }
            }

            if let Some((path, plan, Some(cb))) = pending_started {
                cb(path, plan);
            }
            if let Some(cb) = pending_exhausted {
                cb();
            }
            if should_break {
                break;
            }
        }

        total_read
    }
}

fn apply_static_gain_and_glide_locked(g: &mut AutoMixState, slice: &mut [f32]) {
    let gain = g.current.as_ref().map(|c| c.static_replay_gain).unwrap_or(1.0);
    if (gain - 1.0).abs() > 0.001 {
        for s in slice.iter_mut() {
            *s *= gain;
        }
    }

    if g.glide_total_frames > 0.0 {
        g.glide_completed_frames += slice.len() as f64 / BROADCAST_CHANNELS as f64;
        let p = (g.glide_completed_frames / g.glide_total_frames).clamp(0.0, 1.0);
        let eased = 0.5 - 0.5 * (p * PI).cos();
        let target = g.user_manual_tempo;
        let current_tempo = g.glide_start_tempo + (target - g.glide_start_tempo) * eased;
        if let Some(cur) = g.current.as_mut() {
            cur.stretcher.set_tempo(current_tempo);
        }
        if p >= 1.0 {
            g.glide_total_frames = 0.0;
            g.glide_completed_frames = 0.0;
            if let Some(cur) = g.current.as_mut() {
                cur.stretcher.set_tempo(target);
            }
        }
    }
}

fn limit_read_samples(
    current: &ManagedTrackStream,
    planned: Option<&TransitionPlan>,
    requested: usize,
) -> usize {
    let stop_point = planned
        .map(|p| p.outgoing_mix_start)
        .unwrap_or_else(|| current.cue.effective_end());
    let remaining_sec = stop_point.as_secs_f64() - current.position().as_secs_f64();
    if remaining_sec <= 0.0 {
        return requested.min(BROADCAST_CHANNELS);
    }
    let mut max_samples = (remaining_sec * BROADCAST_SAMPLE_RATE as f64).ceil() as usize * BROADCAST_CHANNELS;
    max_samples -= max_samples % BROADCAST_CHANNELS;
    requested.min(max_samples).max(BROADCAST_CHANNELS)
}

fn begin_transition_locked(
    g: &mut AutoMixState,
    plan: TransitionPlan,
) -> Option<(String, TransitionPlan)> {
    if g.current.is_none() || g.next.is_none() {
        return None;
    }

    if plan.crossfade_duration <= Duration::from_millis(5) {
        let mut next = g.next.take().unwrap();
        if plan.incoming_start > Duration::ZERO {
            next.seek(plan.incoming_start);
        }
        next.stretcher.set_tempo(g.user_manual_tempo);
        let started_path = next.cue.file_path.clone();
        g.current = Some(next);
        g.planned_next_transition = None;
        g.active_transition = None;
        return Some((started_path, plan));
    }

    let mut outgoing = g.current.take().unwrap();
    let mut incoming = g.next.take().unwrap();
    if plan.incoming_start > Duration::ZERO {
        incoming.seek(plan.incoming_start);
    }
    if plan.use_beat_sync {
        outgoing.stretcher.set_tempo(plan.outgoing_mix_tempo);
        incoming.stretcher.set_tempo(plan.incoming_start_tempo);
    } else {
        incoming.stretcher.set_tempo(g.user_manual_tempo);
    }

    g.outgoing_crossover
        .configure(BROADCAST_SAMPLE_RATE, plan.bass_swap_hz);
    g.incoming_crossover
        .configure(BROADCAST_SAMPLE_RATE, plan.bass_swap_hz);
    g.outgoing_crossover.reset();
    g.incoming_crossover.reset();

    g.fade_total_frames = ((plan.crossfade_duration.as_secs_f64() * BROADCAST_SAMPLE_RATE as f64).round() as usize).max(1);
    g.fade_completed_frames = 0;

    let started_path = incoming.cue.file_path.clone();
    g.outgoing_fading = Some(outgoing);
    g.current = Some(incoming);
    g.planned_next_transition = None;
    g.active_transition = Some(plan.clone());
    Some((started_path, plan))
}

fn read_active_transition_locked(g: &mut AutoMixState, buffer: &mut [f32]) -> usize {
    let plan = match &g.active_transition {
        Some(p) => p.clone(),
        None => return 0,
    };
    let completed = g.fade_completed_frames;
    let total = g.fade_total_frames;

    let requested_frames = buffer.len() / BROADCAST_CHANNELS;
    let frames_to_mix = requested_frames.min(total.saturating_sub(completed).max(1));
    let samples_to_mix = frames_to_mix * BROADCAST_CHANNELS;

    if g.out_buf.len() < samples_to_mix {
        g.out_buf.resize(samples_to_mix, 0.0);
    }
    if g.in_buf.len() < samples_to_mix {
        g.in_buf.resize(samples_to_mix, 0.0);
    }

    let out_read = match g.outgoing_fading.as_mut() {
        Some(o) => o.read_frames(&mut g.out_buf[..samples_to_mix]),
        None => 0,
    };
    let in_read = match g.current.as_mut() {
        Some(i) => i.read_frames(&mut g.in_buf[..samples_to_mix]),
        None => 0,
    };
    let frames_read = out_read.max(in_read) / BROADCAST_CHANNELS;

    let out_replay = g
        .outgoing_fading
        .as_ref()
        .map(|o| o.static_replay_gain)
        .unwrap_or(1.0);
    let in_replay = g
        .current
        .as_ref()
        .map(|i| i.static_replay_gain)
        .unwrap_or(1.0);

    for f in 0..frames_read {
        let p = ((completed + f) as f64 / (total.saturating_sub(1).max(1) as f64)).clamp(0.0, 1.0);
        let s = f * BROADCAST_CHANNELS;

        let o_l = if s + 1 < out_read { g.out_buf[s] * out_replay } else { 0.0 };
        let o_r = if s + 1 < out_read { g.out_buf[s + 1] * out_replay } else { 0.0 };
        let i_l = if s + 1 < in_read { g.in_buf[s] * in_replay } else { 0.0 };
        let i_r = if s + 1 < in_read { g.in_buf[s + 1] * in_replay } else { 0.0 };

        let (mix_l, mix_r) = if plan.use_bass_swap_eq {
            let (o_low_l, o_low_r, o_high_l, o_high_r) = g.outgoing_crossover.split_frame(o_l, o_r);
            let (i_low_l, i_low_r, i_high_l, i_high_r) = g.incoming_crossover.split_frame(i_l, i_r);

            let high_out_gain = (p * PI * 0.5).cos() as f32;
            let high_in_gain = (p * PI * 0.5).sin() as f32;

            let bass_p = ((p - 0.35) / 0.30).clamp(0.0, 1.0);
            let bass_ease = 0.5 - 0.5 * (bass_p * PI).cos();
            let low_out_gain = (1.0 - bass_ease) as f32;
            let low_in_gain = bass_ease as f32;

            (
                (o_low_l * low_out_gain + i_low_l * low_in_gain)
                    + (o_high_l * high_out_gain + i_high_l * high_in_gain),
                (o_low_r * low_out_gain + i_low_r * low_in_gain)
                    + (o_high_r * high_out_gain + i_high_r * high_in_gain),
            )
        } else if plan.full_punch_incoming {
            let ramp_frames = ((BROADCAST_SAMPLE_RATE as f64 * 0.025) as usize)
                .clamp(16, (total / 3).max(16));
            let in_progress = ((completed + f) as f64 / ramp_frames as f64).clamp(0.0, 1.0);
            let g_in = (in_progress * PI * 0.5).sin() as f32;
            let g_out = (p * PI * 0.5).cos() as f32;
            (o_l * g_out + i_l * g_in, o_r * g_out + i_r * g_in)
        } else {
            let (g_out, g_in) = compute_curve_gains(plan.curve, p);
            (o_l * g_out + i_l * g_in, o_r * g_out + i_r * g_in)
        };

        buffer[s] = mix_l;
        buffer[s + 1] = mix_r;
    }

    let finished = frames_read == 0 || completed + frames_read >= total;
    if finished {
        g.outgoing_fading = None;
        g.fade_completed_frames = 0;
        g.fade_total_frames = 0;
        if plan.use_beat_sync && plan.tempo_glide_back_seconds > 0.1 {
            g.glide_start_tempo = plan.incoming_start_tempo;
            g.glide_total_frames = plan.tempo_glide_back_seconds * BROADCAST_SAMPLE_RATE as f64;
            g.glide_completed_frames = 0.0;
        } else {
            let manual = g.user_manual_tempo;
            if let Some(cur) = g.current.as_mut() {
                cur.stretcher.set_tempo(manual);
            }
        }
        g.active_transition = None;
        recompute_next_transition_locked(g);
    } else {
        g.fade_completed_frames += frames_read;
    }

    frames_read * BROADCAST_CHANNELS
}

fn compute_curve_gains(curve: CrossfadeCurve, p: f64) -> (f32, f32) {
    match curve {
        CrossfadeCurve::Linear => ((1.0 - p) as f32, p as f32),
        CrossfadeCurve::SCurve => {
            let s = p * p * (3.0 - 2.0 * p);
            ((s * PI * 0.5).cos() as f32, (s * PI * 0.5).sin() as f32)
        }
        CrossfadeCurve::EqualPower | CrossfadeCurve::BassSwapEq => {
            ((p * PI * 0.5).cos() as f32, (p * PI * 0.5).sin() as f32)
        }
    }
}

fn advance_without_crossfade_locked(g: &mut AutoMixState) -> Option<String> {
    let next = g.next.take();
    g.planned_next_transition = None;
    match next {
        Some(mut nxt) => {
            if nxt.cue.effective_start() > Duration::ZERO {
                let start = nxt.cue.effective_start();
                nxt.seek(start);
            }
            nxt.stretcher.set_tempo(g.user_manual_tempo);
            let path = nxt.cue.file_path.clone();
            g.current = Some(nxt);
            Some(path)
        }
        None => {
            g.current = None;
            None
        }
    }
}

fn recompute_next_transition_locked(g: &mut AutoMixState) {
    match (&g.current, &g.next) {
        (Some(cur), Some(nxt)) => {
            g.planned_next_transition = Some(TransitionPlanner::compute_plan(
                &cur.cue,
                &nxt.cue,
                &g.settings,
                false,
                None,
                g.playset_mode_override,
            ));
        }
        _ => {
            g.planned_next_transition = None;
        }
    }
}
