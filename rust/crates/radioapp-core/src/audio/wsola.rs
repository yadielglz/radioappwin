use std::f64::consts::PI;

use super::sample_provider::{SampleProvider, BROADCAST_CHANNELS};

const WINDOW_FRAMES: usize = 1764; // 40ms @ 44.1 kHz
const HALF_WINDOW_FRAMES: usize = 882; // 20ms synthesis hop (50% overlap -> COLA = 1.0)
const SEARCH_RADIUS_FRAMES: usize = 264; // ±6ms correlation lag search

/// Pitch-preserving stereo WSOLA (Waveform Similarity Overlap-Add) time-stretcher (0.85x..1.18x).
pub struct WsolaTimeStretcher {
    source: Box<dyn SampleProvider>,
    hann_window: Vec<f32>,
    input_ring: Vec<f32>,
    input_frames_buffered: usize,
    analysis_cursor: f64,
    overlap_tail: Vec<f32>,
    has_overlap_tail: bool,
    output_buffer: Vec<f32>,
    output_read_pos: usize,
    output_write_pos: usize,
    tempo: f64,
    source_exhausted: bool,
}

impl WsolaTimeStretcher {
    pub fn new(source: Box<dyn SampleProvider>) -> Self {
        let mut hann_window = vec![0.0_f32; WINDOW_FRAMES];
        for (i, w) in hann_window.iter_mut().enumerate() {
            *w = (0.5 * (1.0 - (2.0 * PI * i as f64 / WINDOW_FRAMES as f64).cos())) as f32;
        }
        Self {
            source,
            hann_window,
            input_ring: vec![0.0_f32; WINDOW_FRAMES * 8 * BROADCAST_CHANNELS],
            input_frames_buffered: 0,
            analysis_cursor: 0.0,
            overlap_tail: vec![0.0_f32; HALF_WINDOW_FRAMES * BROADCAST_CHANNELS],
            has_overlap_tail: false,
            output_buffer: vec![0.0_f32; HALF_WINDOW_FRAMES * 4 * BROADCAST_CHANNELS],
            output_read_pos: 0,
            output_write_pos: 0,
            tempo: 1.0,
            source_exhausted: false,
        }
    }

    pub fn tempo(&self) -> f64 {
        self.tempo
    }

    pub fn set_tempo(&mut self, tempo: f64) {
        self.tempo = tempo.clamp(0.85, 1.18);
    }

    pub fn clear(&mut self) {
        self.input_frames_buffered = 0;
        self.analysis_cursor = 0.0;
        self.output_read_pos = 0;
        self.output_write_pos = 0;
        self.has_overlap_tail = false;
        self.source_exhausted = false;
        self.overlap_tail.fill(0.0);
    }

    pub fn seek_source(&mut self, position_secs: f64) {
        self.source.seek(position_secs);
        self.clear();
    }

    pub fn sample_rate(&self) -> u32 {
        self.source.sample_rate()
    }

    pub fn read(&mut self, buffer: &mut [f32]) -> usize {
        let tempo = self.tempo;

        // Zero-cost transparent bypass when unity tempo and internal buffers are empty
        if (tempo - 1.0).abs() < 0.0008
            && self.output_read_pos >= self.output_write_pos
            && self.input_frames_buffered == 0
            && !self.has_overlap_tail
        {
            return self.source.read(buffer);
        }

        let mut total_written = 0;
        while total_written < buffer.len() {
            let available = self.output_write_pos.saturating_sub(self.output_read_pos);
            if available > 0 {
                let to_copy = available.min(buffer.len() - total_written);
                buffer[total_written..total_written + to_copy].copy_from_slice(
                    &self.output_buffer[self.output_read_pos..self.output_read_pos + to_copy],
                );
                self.output_read_pos += to_copy;
                total_written += to_copy;
                if self.output_read_pos >= self.output_write_pos {
                    self.output_read_pos = 0;
                    self.output_write_pos = 0;
                }
                continue;
            }

            if !self.synthesize_next_hop(tempo) {
                break;
            }
        }
        total_written
    }

    fn synthesize_next_hop(&mut self, tempo: f64) -> bool {
        let required_input_frames =
            self.analysis_cursor.ceil().max(0.0) as usize + WINDOW_FRAMES + SEARCH_RADIUS_FRAMES + 4;
        self.ensure_input_frames(required_input_frames);

        let nominal_pos = self.analysis_cursor.round().max(0.0) as usize;
        if nominal_pos + WINDOW_FRAMES > self.input_frames_buffered {
            let remaining_frames = self.input_frames_buffered.saturating_sub(nominal_pos);
            if remaining_frames == 0 && !self.has_overlap_tail {
                return false;
            }

            self.output_read_pos = 0;
            let flush_frames = remaining_frames.max(if self.has_overlap_tail {
                HALF_WINDOW_FRAMES
            } else {
                0
            });
            let out_samples = (flush_frames * BROADCAST_CHANNELS).min(self.output_buffer.len());
            let frames_to_emit = out_samples / BROADCAST_CHANNELS;
            for f in 0..frames_to_emit {
                let mut l = if f < HALF_WINDOW_FRAMES && self.has_overlap_tail {
                    self.overlap_tail[f * 2]
                } else {
                    0.0
                };
                let mut r = if f < HALF_WINDOW_FRAMES && self.has_overlap_tail {
                    self.overlap_tail[f * 2 + 1]
                } else {
                    0.0
                };
                if f < remaining_frames {
                    let idx = (nominal_pos + f) * BROADCAST_CHANNELS;
                    let w = if f < HALF_WINDOW_FRAMES {
                        self.hann_window[f]
                    } else {
                        1.0
                    };
                    l += self.input_ring[idx] * w;
                    r += self.input_ring[idx + 1] * w;
                }
                self.output_buffer[f * 2] = l;
                self.output_buffer[f * 2 + 1] = r;
            }
            self.output_write_pos = frames_to_emit * BROADCAST_CHANNELS;
            self.input_frames_buffered = 0;
            self.analysis_cursor = 0.0;
            self.has_overlap_tail = false;
            self.overlap_tail.fill(0.0);
            return self.output_write_pos > 0;
        }

        let mut best_pos = nominal_pos;
        if self.has_overlap_tail {
            let min_search = nominal_pos.saturating_sub(SEARCH_RADIUS_FRAMES);
            let max_search = (self.input_frames_buffered - WINDOW_FRAMES)
                .min(nominal_pos + SEARCH_RADIUS_FRAMES);
            let mut best_corr = f64::NEG_INFINITY;

            let mut cand = min_search;
            while cand <= max_search {
                let mut corr = 0.0_f64;
                let mut norm_cand = 1e-6_f64;
                let mut i = 0;
                while i < HALF_WINDOW_FRAMES {
                    let ref_l = self.overlap_tail[i * 2] as f64;
                    let ref_r = self.overlap_tail[i * 2 + 1] as f64;
                    let ci = (cand + i) * 2;
                    let c_l = self.input_ring[ci] as f64;
                    let c_r = self.input_ring[ci + 1] as f64;
                    corr += ref_l * c_l + ref_r * c_r;
                    norm_cand += c_l * c_l + c_r * c_r;
                    i += 4;
                }
                let score = corr / norm_cand.sqrt();
                if score > best_corr {
                    best_corr = score;
                    best_pos = cand;
                }
                cand += 2;
            }
        }

        self.output_read_pos = 0;
        for f in 0..HALF_WINDOW_FRAMES {
            let w = self.hann_window[f];
            let src_idx = (best_pos + f) * BROADCAST_CHANNELS;
            let prev_l = if self.has_overlap_tail {
                self.overlap_tail[f * 2]
            } else {
                0.0
            };
            let prev_r = if self.has_overlap_tail {
                self.overlap_tail[f * 2 + 1]
            } else {
                0.0
            };
            self.output_buffer[f * 2] = prev_l + self.input_ring[src_idx] * w;
            self.output_buffer[f * 2 + 1] = prev_r + self.input_ring[src_idx + 1] * w;
        }
        self.output_write_pos = HALF_WINDOW_FRAMES * BROADCAST_CHANNELS;

        for f in 0..HALF_WINDOW_FRAMES {
            let w = self.hann_window[HALF_WINDOW_FRAMES + f];
            let src_idx = (best_pos + HALF_WINDOW_FRAMES + f) * BROADCAST_CHANNELS;
            self.overlap_tail[f * 2] = self.input_ring[src_idx] * w;
            self.overlap_tail[f * 2 + 1] = self.input_ring[src_idx + 1] * w;
        }
        self.has_overlap_tail = true;

        self.analysis_cursor += HALF_WINDOW_FRAMES as f64 * tempo;

        let safe_discard = (self.analysis_cursor.floor() as isize)
            .saturating_sub(SEARCH_RADIUS_FRAMES as isize + 16)
            .max(0) as usize;
        if safe_discard >= WINDOW_FRAMES {
            let remaining = self.input_frames_buffered.saturating_sub(safe_discard);
            if remaining > 0 {
                self.input_ring.copy_within(
                    safe_discard * BROADCAST_CHANNELS
                        ..(safe_discard + remaining) * BROADCAST_CHANNELS,
                    0,
                );
            }
            self.input_frames_buffered = remaining;
            self.analysis_cursor -= safe_discard as f64;
        }

        true
    }

    fn ensure_input_frames(&mut self, target_frames: usize) {
        if self.source_exhausted || self.input_frames_buffered >= target_frames {
            return;
        }
        let needed_samples =
            (target_frames - self.input_frames_buffered + WINDOW_FRAMES) * BROADCAST_CHANNELS;
        let required_capacity = (self.input_frames_buffered * BROADCAST_CHANNELS) + needed_samples;
        if self.input_ring.len() < required_capacity {
            let new_len = (self.input_ring.len() * 2).max(required_capacity);
            self.input_ring.resize(new_len, 0.0);
        }

        while self.input_frames_buffered < target_frames {
            let write_offset = self.input_frames_buffered * BROADCAST_CHANNELS;
            let to_read = (4096 * BROADCAST_CHANNELS).min(self.input_ring.len() - write_offset);
            if to_read == 0 {
                break;
            }
            let read = self
                .source
                .read(&mut self.input_ring[write_offset..write_offset + to_read]);
            if read == 0 {
                self.source_exhausted = true;
                break;
            }
            self.input_frames_buffered += read / BROADCAST_CHANNELS;
        }
    }
}
