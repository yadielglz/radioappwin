use std::fs::File;
use std::path::Path;
use std::time::Duration;

use lofty::prelude::{Accessor, AudioFile, TaggedFileExt};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

use super::analyzer::{analyze_track, TrackAnalysisResult};
use super::mp3_gapless::parse_mp3_gapless_file;
use super::sample_provider::{SampleProvider, BROADCAST_CHANNELS, BROADCAST_SAMPLE_RATE};

pub const SUPPORTED_AUDIO_EXTENSIONS: &[&str] = &["mp3", "wav", "flac", "m4a", "aac", "ogg", "wma"];

pub fn is_supported_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| {
            SUPPORTED_AUDIO_EXTENSIONS
                .iter()
                .any(|s| s.eq_ignore_ascii_case(ext))
        })
        .unwrap_or(false)
}

#[derive(Debug, Clone)]
pub struct AudioFileMetadata {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: Duration,
    pub album_art_bytes: Option<Vec<u8>>,
}

/// Probes audio file metadata (Title, Artist, Album, Duration, Artwork) via lofty + symphonia fallback.
pub fn probe_audio_metadata(path: &Path) -> AudioFileMetadata {
    let fallback_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown Track")
        .to_string();

    let mut meta = AudioFileMetadata {
        title: fallback_title,
        artist: String::new(),
        album: String::new(),
        duration: Duration::ZERO,
        album_art_bytes: None,
    };

    if let Ok(tagged) = lofty::read_from_path(path) {
        meta.duration = tagged.properties().duration();
        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            if let Some(t) = tag.title() {
                let s = t.trim();
                if !s.is_empty() {
                    meta.title = s.to_string();
                }
            }
            if let Some(a) = tag.artist() {
                meta.artist = a.trim().to_string();
            }
            if let Some(al) = tag.album() {
                meta.album = al.trim().to_string();
            }
            if let Some(pic) = tag.pictures().first() {
                meta.album_art_bytes = Some(pic.data().to_vec());
            }
        }
    }

    if meta.duration.is_zero() {
        if let Ok(dec) = SymphoniaSampleProvider::open(path) {
            meta.duration = dec.duration();
        }
    }

    meta
}

/// Multi-format streaming audio decoder (MP3/WAV/FLAC/AAC/M4A/OGG) normalized to 44.1 kHz stereo f32.
pub struct SymphoniaSampleProvider {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    src_sample_rate: u32,
    src_channels: usize,
    duration: Duration,
    /// Decoded stereo f32 frames resampled to BROADCAST_SAMPLE_RATE
    fifo: Vec<f32>,
    fifo_pos: usize,
    /// Resampler state (linear interpolation fractional phase in source frames)
    resample_pos: f64,
    prev_l: f32,
    prev_r: f32,
    has_prev: bool,
    eof: bool,
}

impl SymphoniaSampleProvider {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("Failed to open '{}': {e}", path.display()))?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());

        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }

        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                mss,
                &FormatOptions {
                    enable_gapless: true,
                    ..Default::default()
                },
                &MetadataOptions::default(),
            )
            .map_err(|e| format!("Unsupported or corrupt audio '{}': {e}", path.display()))?;

        let format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| "No decodable audio tracks found.".to_string())?;

        let track_id = track.id;
        let src_sample_rate = track.codec_params.sample_rate.unwrap_or(BROADCAST_SAMPLE_RATE);
        let src_channels = track
            .codec_params
            .channels
            .map(|c| c.count())
            .unwrap_or(2)
            .max(1);

        let duration = match (track.codec_params.n_frames, track.codec_params.sample_rate) {
            (Some(frames), Some(sr)) if sr > 0 => Duration::from_secs_f64(frames as f64 / sr as f64),
            _ => Duration::ZERO,
        };

        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|e| format!("Failed to initialize decoder: {e}"))?;

        Ok(Self {
            format,
            decoder,
            track_id,
            src_sample_rate,
            src_channels,
            duration,
            fifo: Vec::with_capacity(16384),
            fifo_pos: 0,
            resample_pos: 0.0,
            prev_l: 0.0,
            prev_r: 0.0,
            has_prev: false,
            eof: false,
        })
    }

    pub fn duration(&self) -> Duration {
        self.duration
    }

    fn decode_next_packet(&mut self) -> bool {
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymphoniaError::IoError(e))
                    if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    self.eof = true;
                    return false;
                }
                Err(_) => {
                    self.eof = true;
                    return false;
                }
            };

            if packet.track_id() != self.track_id {
                continue;
            }

            match self.decoder.decode(&packet) {
                Ok(audio_buf) => {
                    let spec = *audio_buf.spec();
                    let channels = spec.channels.count().max(1);
                    let src_sr = spec.rate.max(1);
                    self.src_channels = channels;
                    self.src_sample_rate = src_sr;

                    let mut sample_buf = SampleBuffer::<f32>::new(audio_buf.capacity() as u64, spec);
                    sample_buf.copy_interleaved_ref(audio_buf);
                    let samples = sample_buf.samples();
                    let frames = samples.len() / channels;
                    if frames == 0 {
                        continue;
                    }

                    // Convert to stereo interleaved
                    let mut stereo = Vec::with_capacity(frames * 2);
                    for f in 0..frames {
                        let base = f * channels;
                        let l = samples[base];
                        let r = if channels >= 2 { samples[base + 1] } else { l };
                        stereo.push(l);
                        stereo.push(r);
                    }

                    self.fifo.clear();
                    self.fifo_pos = 0;

                    if src_sr == BROADCAST_SAMPLE_RATE {
                        self.fifo.extend_from_slice(&stereo);
                    } else {
                        // Linear stereo resampler to 44.1 kHz
                        let step = src_sr as f64 / BROADCAST_SAMPLE_RATE as f64;
                        let mut pos = self.resample_pos;
                        while (pos as usize) < frames {
                            let idx = pos as usize;
                            let frac = (pos - idx as f64) as f32;
                            let (l0, r0) = if idx == 0 && self.has_prev && pos < 1.0 {
                                (self.prev_l, self.prev_r)
                            } else {
                                (stereo[idx * 2], stereo[idx * 2 + 1])
                            };
                            let next_idx = (idx + 1).min(frames - 1);
                            let l1 = stereo[next_idx * 2];
                            let r1 = stereo[next_idx * 2 + 1];
                            self.fifo.push(l0 + (l1 - l0) * frac);
                            self.fifo.push(r0 + (r1 - r0) * frac);
                            pos += step;
                        }
                        self.resample_pos = pos - frames as f64;
                        self.prev_l = stereo[(frames - 1) * 2];
                        self.prev_r = stereo[(frames - 1) * 2 + 1];
                        self.has_prev = true;
                    }

                    if !self.fifo.is_empty() {
                        return true;
                    }
                }
                Err(SymphoniaError::DecodeError(_)) => continue,
                Err(_) => {
                    self.eof = true;
                    return false;
                }
            }
        }
    }
}

impl SampleProvider for SymphoniaSampleProvider {
    fn sample_rate(&self) -> u32 {
        BROADCAST_SAMPLE_RATE
    }

    fn channels(&self) -> usize {
        BROADCAST_CHANNELS
    }

    fn read(&mut self, buffer: &mut [f32]) -> usize {
        let mut written = 0;
        while written < buffer.len() {
            let avail = self.fifo.len().saturating_sub(self.fifo_pos);
            if avail > 0 {
                let to_copy = avail.min(buffer.len() - written);
                buffer[written..written + to_copy]
                    .copy_from_slice(&self.fifo[self.fifo_pos..self.fifo_pos + to_copy]);
                self.fifo_pos += to_copy;
                written += to_copy;
                continue;
            }
            if self.eof || !self.decode_next_packet() {
                break;
            }
        }
        written
    }

    fn seek(&mut self, position_secs: f64) {
        let secs = position_secs.max(0.0);
        let whole = secs.floor() as u64;
        let frac = secs - whole as f64;
        let _ = self.format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time: Time::new(whole, frac),
                track_id: Some(self.track_id),
            },
        );
        self.decoder.reset();
        self.fifo.clear();
        self.fifo_pos = 0;
        self.resample_pos = 0.0;
        self.has_prev = false;
        self.eof = false;
    }
}

/// Convenience helper: opens an audio file, runs single-pass broadcast analysis + LAME gapless header parsing.
pub fn analyze_audio_file(
    path: &Path,
    silence_threshold_db: f64,
) -> Result<TrackAnalysisResult, String> {
    let mut decoder = SymphoniaSampleProvider::open(path)?;
    let mut result = analyze_track(&mut decoder, silence_threshold_db);
    let gapless = parse_mp3_gapless_file(path);
    if gapless.has_lame_tag {
        result.encoder_delay_samples = gapless.encoder_delay_samples;
        result.encoder_padding_samples = gapless.encoder_padding_samples;
    }
    Ok(result)
}
