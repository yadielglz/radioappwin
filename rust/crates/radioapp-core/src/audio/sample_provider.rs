pub const BROADCAST_SAMPLE_RATE: u32 = 44_100;
pub const BROADCAST_CHANNELS: usize = 2;

/// Native Rust equivalent of NAudio's `ISampleProvider` for interleaved stereo float32 PCM.
pub trait SampleProvider: Send {
    fn sample_rate(&self) -> u32 {
        BROADCAST_SAMPLE_RATE
    }

    fn channels(&self) -> usize {
        BROADCAST_CHANNELS
    }

    /// Reads interleaved float32 samples into `buffer`, returning the number of samples written.
    fn read(&mut self, buffer: &mut [f32]) -> usize;

    /// Optional seek support for track streams.
    fn seek(&mut self, _position_secs: f64) {}
}

/// Simple in-memory stereo float32 provider (used for tests and pre-decoded buffers).
pub struct MemorySampleProvider {
    samples: Vec<f32>,
    pos: usize,
    sample_rate: u32,
}

impl MemorySampleProvider {
    pub fn new(samples: Vec<f32>, sample_rate: u32) -> Self {
        Self {
            samples,
            pos: 0,
            sample_rate,
        }
    }
}

impl SampleProvider for MemorySampleProvider {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn read(&mut self, buffer: &mut [f32]) -> usize {
        let remaining = self.samples.len().saturating_sub(self.pos);
        if remaining == 0 {
            return 0;
        }
        let to_copy = remaining.min(buffer.len());
        buffer[..to_copy].copy_from_slice(&self.samples[self.pos..self.pos + to_copy]);
        self.pos += to_copy;
        to_copy
    }

    fn seek(&mut self, position_secs: f64) {
        let frame = (position_secs.max(0.0) * self.sample_rate as f64).round() as usize;
        self.pos = (frame * BROADCAST_CHANNELS).min(self.samples.len());
    }
}
