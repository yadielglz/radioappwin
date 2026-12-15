use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::sample_provider::{SampleProvider, BROADCAST_CHANNELS, BROADCAST_SAMPLE_RATE};
use crate::models::DeckPlaybackState;

pub type StoppedCallback = Arc<dyn Fn(Option<String>) + Send + Sync>;

/// Precision drift-compensated 44.1 kHz software broadcast clock.
/// Drives AutoMix -> BroadcastMixerBus -> MasterDspProcessor -> StreamingService with ZERO audio hardware dependency.
pub struct HeadlessBroadcastClockPlayer {
    state: Arc<AtomicU8>,
    stop_requested: Arc<AtomicBool>,
    pump_thread: Mutex<Option<JoinHandle<()>>>,
    on_stopped: Mutex<Option<StoppedCallback>>,
}

impl Default for HeadlessBroadcastClockPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl HeadlessBroadcastClockPlayer {
    pub fn new() -> Self {
        Self {
            state: Arc::new(AtomicU8::new(DeckPlaybackState::Stopped as u8)),
            stop_requested: Arc::new(AtomicBool::new(false)),
            pump_thread: Mutex::new(None),
            on_stopped: Mutex::new(None),
        }
    }

    pub fn set_on_stopped(&self, cb: StoppedCallback) {
        *self.on_stopped.lock().unwrap() = Some(cb);
    }

    pub fn playback_state(&self) -> DeckPlaybackState {
        DeckPlaybackState::from_i32(self.state.load(Ordering::SeqCst) as i32)
            .unwrap_or(DeckPlaybackState::Stopped)
    }

    pub fn start(&self, mut provider: Box<dyn SampleProvider>) {
        self.stop_internal(false);
        self.stop_requested.store(false, Ordering::SeqCst);
        self.state
            .store(DeckPlaybackState::Playing as u8, Ordering::SeqCst);

        let state_ref = Arc::clone(&self.state);
        let stop_ref = Arc::clone(&self.stop_requested);
        let on_stopped = self.on_stopped.lock().unwrap().clone();

        let handle = thread::Builder::new()
            .name("RadioApp.HeadlessBroadcastClock".to_string())
            .spawn(move || {
                // 20ms chunks @ 44.1kHz stereo = 882 frames * 2 = 1764 f32 samples
                let chunk_frames = (BROADCAST_SAMPLE_RATE as f64 * 0.020).round() as usize;
                let mut buf = vec![0.0_f32; chunk_frames * BROADCAST_CHANNELS];
                let mut clock_start = Instant::now();
                let mut total_frames_pumped: u64 = 0;

                while !stop_ref.load(Ordering::SeqCst) {
                    let st = DeckPlaybackState::from_i32(state_ref.load(Ordering::SeqCst) as i32)
                        .unwrap_or(DeckPlaybackState::Stopped);

                    if st == DeckPlaybackState::Paused {
                        thread::sleep(Duration::from_millis(25));
                        clock_start = Instant::now();
                        total_frames_pumped = 0;
                        continue;
                    }
                    if st != DeckPlaybackState::Playing {
                        break;
                    }

                    let read = provider.read(&mut buf);
                    if read == 0 {
                        break;
                    }

                    total_frames_pumped += (read / BROADCAST_CHANNELS) as u64;
                    let expected_sec = total_frames_pumped as f64 / BROADCAST_SAMPLE_RATE as f64;
                    let actual_sec = clock_start.elapsed().as_secs_f64();
                    let sleep_ms = (expected_sec - actual_sec) * 1000.0;

                    if sleep_ms < -250.0 {
                        clock_start = Instant::now();
                        total_frames_pumped = 0;
                    } else if sleep_ms > 1.5 {
                        let ms = (sleep_ms.floor() as u64).min(40);
                        if ms > 0 {
                            thread::sleep(Duration::from_millis(ms));
                        }
                    }
                }

                let natural_end = !stop_ref.load(Ordering::SeqCst);
                state_ref.store(DeckPlaybackState::Stopped as u8, Ordering::SeqCst);
                if natural_end {
                    if let Some(cb) = on_stopped {
                        cb(None);
                    }
                }
            })
            .expect("spawn headless broadcast clock");

        *self.pump_thread.lock().unwrap() = Some(handle);
    }

    pub fn pause(&self) {
        if self.playback_state() == DeckPlaybackState::Playing {
            self.state
                .store(DeckPlaybackState::Paused as u8, Ordering::SeqCst);
        }
    }

    pub fn resume(&self) {
        if self.playback_state() == DeckPlaybackState::Paused {
            self.state
                .store(DeckPlaybackState::Playing as u8, Ordering::SeqCst);
        }
    }

    pub fn stop(&self) {
        self.stop_internal(true);
    }

    fn stop_internal(&self, raise_stopped: bool) {
        let was_running = self.playback_state() != DeckPlaybackState::Stopped;
        self.stop_requested.store(true, Ordering::SeqCst);
        self.state
            .store(DeckPlaybackState::Stopped as u8, Ordering::SeqCst);

        if let Some(handle) = self.pump_thread.lock().unwrap().take() {
            if handle.thread().id() != thread::current().id() {
                let _ = handle.join();
            }
        }

        if raise_stopped && was_running {
            if let Some(cb) = self.on_stopped.lock().unwrap().clone() {
                cb(None);
            }
        }
    }
}

impl Drop for HeadlessBroadcastClockPlayer {
    fn drop(&mut self) {
        self.stop_internal(false);
    }
}
