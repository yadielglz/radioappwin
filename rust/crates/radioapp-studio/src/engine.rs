use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use radioapp_core::audio::*;
use radioapp_core::models::*;
use radioapp_core::services::*;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum EngineEvent {
    PreloadedTrackStarted {
        file_path: String,
        plan_summary: Option<String>,
    },
    TrackEnded,
    PlaybackFailed(String),
    StreamFailed(String),
    ClockStatusChanged {
        label: String,
    },
}

/// Cross-platform master audio playout engine (Windows 11 WASAPI + Linux Debian ALSA)
/// with automatic Headless Broadcast Clock failover (24/7 Cloud PC / RDP-safe),
/// PFL audition output, 8-pad Cartwall overlay bus, and Icecast/SHOUTcast MP3 publishing.
pub struct AudioPlaybackEngine {
    automix: AutoMixSampleProvider,
    mixer_bus: BroadcastMixerBus,
    master_dsp: MasterDspProcessor,
    monitor_stage: LocalMonitorVolumeProvider,
    headless_clock: HeadlessBroadcastClockPlayer,
    pub streaming: Arc<StreamingService>,

    hw_stream: Mutex<Option<cpal::Stream>>,
    pfl_stream: Mutex<Option<cpal::Stream>>,
    event_tx: Sender<EngineEvent>,
    event_rx: Mutex<Receiver<EngineEvent>>,

    state: Mutex<DeckPlaybackState>,
    is_headless: AtomicBool,
    active_clock_label: Mutex<String>,
    output_device_number: Mutex<i32>,
    pfl_device_number: Mutex<i32>,
    auto_fallback_headless: AtomicBool,
    latest_settings: Mutex<AppSettings>,
    mic_duck_active: AtomicBool,
}

impl AudioPlaybackEngine {
    pub fn new() -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        let streaming = Arc::new(StreamingService::new());

        let automix = AutoMixSampleProvider::new();
        let mixer_bus = BroadcastMixerBus::new(Box::new(automix.clone()));

        let stream_for_tap = Arc::clone(&streaming);
        let master_dsp = MasterDspProcessor::new(
            Box::new(mixer_bus.clone()),
            Some(Arc::new(move |pcm| {
                stream_for_tap.enqueue_program_output(pcm);
            })),
        );
        let monitor_stage = LocalMonitorVolumeProvider::new(Box::new(master_dsp.clone()));
        let headless_clock = HeadlessBroadcastClockPlayer::new();

        // Wire AutoMix callbacks
        let tx_pre = event_tx.clone();
        automix.set_on_preloaded_started(Arc::new(move |file_path, plan| {
            let _ = tx_pre.send(EngineEvent::PreloadedTrackStarted {
                file_path,
                plan_summary: plan.map(|p| p.human_summary),
            });
        }));

        let tx_end = event_tx.clone();
        automix.set_on_queue_exhausted(Arc::new(move || {
            let _ = tx_end.send(EngineEvent::TrackEnded);
        }));

        let tx_sf = event_tx.clone();
        streaming.set_on_failed(Arc::new(move |err| {
            let _ = tx_sf.send(EngineEvent::StreamFailed(err));
        }));

        let tx_clk_end = event_tx.clone();
        headless_clock.set_on_stopped(Arc::new(move |_| {
            let _ = tx_clk_end.send(EngineEvent::TrackEnded);
        }));

        Self {
            automix,
            mixer_bus,
            master_dsp,
            monitor_stage,
            headless_clock,
            streaming,
            hw_stream: Mutex::new(None),
            pfl_stream: Mutex::new(None),
            event_tx,
            event_rx: Mutex::new(event_rx),
            state: Mutex::new(DeckPlaybackState::Stopped),
            is_headless: AtomicBool::new(false),
            active_clock_label: Mutex::new("HARDWARE AUDIO".to_string()),
            output_device_number: Mutex::new(-1),
            pfl_device_number: Mutex::new(-1),
            auto_fallback_headless: AtomicBool::new(true),
            latest_settings: Mutex::new(AppSettings::default()),
            mic_duck_active: AtomicBool::new(false),
        }
    }

    pub fn poll_events(&self) -> Vec<EngineEvent> {
        let mut out = Vec::new();
        if let Ok(rx) = self.event_rx.lock() {
            while let Ok(ev) = rx.try_recv() {
                out.push(ev);
            }
        }
        out
    }

    pub fn playback_state(&self) -> DeckPlaybackState {
        *self.state.lock().unwrap()
    }

    pub fn is_headless(&self) -> bool {
        self.is_headless.load(Ordering::Relaxed)
    }

    pub fn clock_status_text(&self) -> String {
        self.active_clock_label.lock().unwrap().clone()
    }

    pub fn position_and_duration(&self) -> (Duration, Duration) {
        self.automix.current_position_and_duration()
    }

    pub fn planned_next_transition(&self) -> Option<TransitionPlan> {
        self.automix.planned_next_transition()
    }

    pub fn latest_telemetry(&self) -> AudioTelemetrySnapshot {
        self.master_dsp.latest_telemetry()
    }

    pub fn reset_silence_counter(&self) {
        self.master_dsp.reset_silence_counter();
    }

    pub fn is_mic_talk_over_active(&self) -> bool {
        self.mic_duck_active.load(Ordering::Relaxed)
    }

    pub fn get_output_devices() -> Vec<AudioDeviceInfo> {
        let mut list = vec![
            AudioDeviceInfo {
                device_number: -1,
                name: "System Default Playback Device".to_string(),
            },
            AudioDeviceInfo {
                device_number: AppVersionInfo::HEADLESS_CLOUD_CLOCK_DEVICE_NUMBER,
                name: "Headless Cloud Broadcast Clock (RDP-Safe, No Soundcard)".to_string(),
            },
        ];
        let host = cpal::default_host();
        if let Ok(devs) = host.output_devices() {
            for (idx, dev) in devs.enumerate() {
                if let Ok(name) = dev.name() {
                    list.push(AudioDeviceInfo {
                        device_number: idx as i32,
                        name,
                    });
                }
            }
        }
        list
    }

    pub fn apply_settings(&self, settings: &AppSettings, playset_override: Option<TransitionMode>) {
        *self.latest_settings.lock().unwrap() = settings.clone();
        *self.output_device_number.lock().unwrap() = settings.output_device_number;
        *self.pfl_device_number.lock().unwrap() = settings.pfl_output_device_number;
        self.auto_fallback_headless
            .store(settings.auto_fallback_to_headless_clock, Ordering::SeqCst);

        self.automix
            .update_settings(TransitionSettings::from_app_settings(settings), playset_override);
        self.master_dsp.configure(
            settings.broadcast_master_gain_db,
            settings.audio_limiter_enabled,
            settings.true_peak_ceiling_db,
            settings.silence_watchdog_threshold_db,
        );
        self.monitor_stage
            .set_monitor_state(settings.local_monitor_volume, settings.local_monitor_muted);
        self.mixer_bus
            .set_mic_ducking(self.mic_duck_active.load(Ordering::Relaxed), settings.mic_duck_db);
    }

    pub fn set_monitor_state(&self, volume: f64, muted: bool) {
        self.monitor_stage.set_monitor_state(volume, muted);
    }

    pub fn set_manual_tempo(&self, tempo: f64) {
        self.automix.set_manual_tempo(tempo);
    }

    pub fn toggle_mic_talk_over(&self, duck_db: f64) -> bool {
        let next = !self.mic_duck_active.load(Ordering::SeqCst);
        self.mic_duck_active.store(next, Ordering::SeqCst);
        self.mixer_bus.set_mic_ducking(next, duck_db);
        next
    }

    pub fn load_track(&self, item: &LibraryItem) -> Result<(), String> {
        let stream = self.create_managed_stream(item)?;
        self.automix.set_current(stream, true);
        self.master_dsp.reset_silence_counter();
        Ok(())
    }

    pub fn preload_next(&self, item: &LibraryItem) -> Result<(), String> {
        let stream = self.create_managed_stream(item)?;
        self.automix.set_next(stream);
        Ok(())
    }

    pub fn clear_next(&self) {
        self.automix.clear_next();
    }

    pub fn trigger_manual_crossfade(&self, explicit_next: Option<&LibraryItem>) -> Result<bool, String> {
        let next_stream = match explicit_next {
            Some(item) => Some(self.create_managed_stream(item)?),
            None => None,
        };
        Ok(self.automix.trigger_manual_crossfade(next_stream))
    }

    pub fn play_overlay_file(
        &self,
        key: &str,
        file_path: &str,
        gain: f32,
        duck_program: bool,
        duck_db: f64,
    ) -> Result<(), String> {
        let dec = SymphoniaSampleProvider::open(Path::new(file_path))?;
        self.mixer_bus.add_overlay(OverlayChannel::new(
            key,
            Box::new(dec),
            gain,
            duck_program,
            duck_db,
        ));
        if self.playback_state() == DeckPlaybackState::Stopped {
            self.start_output_pipeline();
        }
        Ok(())
    }

    pub fn stop_all_overlays(&self) {
        self.mixer_bus.clear_all_overlays();
    }

    pub fn play(&self) {
        let current_state = self.playback_state();
        if current_state == DeckPlaybackState::Playing {
            return;
        }
        if current_state == DeckPlaybackState::Paused {
            if self.is_headless() {
                self.headless_clock.resume();
            } else if let Some(ref stream) = *self.hw_stream.lock().unwrap() {
                let _ = stream.play();
            } else {
                self.start_output_pipeline();
            }
            *self.state.lock().unwrap() = DeckPlaybackState::Playing;
            return;
        }
        self.start_output_pipeline();
    }

    pub fn pause(&self) {
        if self.playback_state() != DeckPlaybackState::Playing {
            return;
        }
        if self.is_headless() {
            self.headless_clock.pause();
        } else if let Some(ref stream) = *self.hw_stream.lock().unwrap() {
            let _ = stream.pause();
        }
        *self.state.lock().unwrap() = DeckPlaybackState::Paused;
    }

    pub fn stop(&self) {
        *self.state.lock().unwrap() = DeckPlaybackState::Stopped;
        self.headless_clock.stop();
        *self.hw_stream.lock().unwrap() = None;
        self.automix.seek_current(Duration::ZERO);
    }

    pub fn seek_seconds(&self, seconds: f64) {
        self.automix
            .seek_current(Duration::from_secs_f64(seconds.max(0.0)));
    }

    pub fn audition_pfl(&self, file_path: &str) -> Result<(), String> {
        self.stop_pfl();
        let mut dec = SymphoniaSampleProvider::open(Path::new(file_path))?;
        let host = cpal::default_host();
        let dev_num = *self.pfl_device_number.lock().unwrap();
        let device = resolve_cpal_output_device(&host, dev_num)
            .ok_or_else(|| "No audio output device available for PFL audition.".to_string())?;
        let config = cpal::StreamConfig {
            channels: 2,
            sample_rate: cpal::SampleRate(BROADCAST_SAMPLE_RATE),
            buffer_size: cpal::BufferSize::Default,
        };
        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    let read = dec.read(data);
                    if read < data.len() {
                        data[read..].fill(0.0);
                    }
                },
                |err| log_warn("PFL", &format!("PFL stream warning: {err}")),
                None,
            )
            .map_err(|e| format!("Failed opening PFL audio output: {e}"))?;
        stream
            .play()
            .map_err(|e| format!("Failed starting PFL audio output: {e}"))?;
        *self.pfl_stream.lock().unwrap() = Some(stream);
        Ok(())
    }

    pub fn stop_pfl(&self) {
        *self.pfl_stream.lock().unwrap() = None;
    }

    fn create_managed_stream(&self, item: &LibraryItem) -> Result<ManagedTrackStream, String> {
        let dec = SymphoniaSampleProvider::open(Path::new(&item.file_path))?;
        let settings = self.latest_settings.lock().unwrap().clone();
        let effective_cat = ImagingPolicyService::resolve_effective_category(item, Some(&settings));
        let mut cue = TrackCueSnapshot::from_library_item(item, Some(&effective_cat));
        if cue.duration.is_zero() && !dec.duration().is_zero() {
            cue.duration = dec.duration();
        }
        Ok(ManagedTrackStream::new(cue, Box::new(dec)))
    }

    fn start_output_pipeline(&self) {
        self.headless_clock.stop();
        *self.hw_stream.lock().unwrap() = None;

        let dev_num = *self.output_device_number.lock().unwrap();
        let force_headless = dev_num == AppVersionInfo::HEADLESS_CLOUD_CLOCK_DEVICE_NUMBER;

        if !force_headless {
            if let Ok(stream) = self.try_open_hardware_output(dev_num) {
                *self.hw_stream.lock().unwrap() = Some(stream);
                self.is_headless.store(false, Ordering::SeqCst);
                *self.active_clock_label.lock().unwrap() = "HARDWARE AUDIO".to_string();
                *self.state.lock().unwrap() = DeckPlaybackState::Playing;
                let _ = self.event_tx.send(EngineEvent::ClockStatusChanged {
                    label: "HARDWARE AUDIO".to_string(),
                });
                return;
            }
        }

        if force_headless || self.auto_fallback_headless.load(Ordering::SeqCst) {
            let label = if force_headless {
                "CLOUD CLOCK (Headless 24/7)".to_string()
            } else {
                "CLOUD CLOCK (Auto-Failover)".to_string()
            };
            self.headless_clock
                .start(Box::new(self.monitor_stage.clone()));
            self.is_headless.store(true, Ordering::SeqCst);
            *self.active_clock_label.lock().unwrap() = label.clone();
            *self.state.lock().unwrap() = DeckPlaybackState::Playing;
            log_info("CloudPC", &format!("Activated {label}"));
            let _ = self.event_tx.send(EngineEvent::ClockStatusChanged {
                label,
            });
        } else {
            let _ = self.event_tx.send(EngineEvent::PlaybackFailed(
                "No hardware audio device available and Headless Clock fallback is disabled."
                    .to_string(),
            ));
        }
    }

    fn try_open_hardware_output(&self, dev_num: i32) -> Result<cpal::Stream, String> {
        let host = cpal::default_host();
        let device = resolve_cpal_output_device(&host, dev_num)
            .ok_or_else(|| "No hardware audio device found".to_string())?;
        let config = cpal::StreamConfig {
            channels: 2,
            sample_rate: cpal::SampleRate(BROADCAST_SAMPLE_RATE),
            buffer_size: cpal::BufferSize::Default,
        };

        let mut provider = self.monitor_stage.clone();
        let tx_err = self.event_tx.clone();
        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    let read = provider.read(data);
                    if read < data.len() {
                        data[read..].fill(0.0);
                    }
                },
                move |err| {
                    log_warn("AudioHardware", &format!("Output stream error: {err}"));
                    let _ = tx_err.send(EngineEvent::PlaybackFailed(format!(
                        "Audio hardware stream interrupted: {err}"
                    )));
                },
                None,
            )
            .map_err(|e| format!("Failed opening hardware output: {e}"))?;
        stream
            .play()
            .map_err(|e| format!("Failed starting hardware output: {e}"))?;
        Ok(stream)
    }
}

fn resolve_cpal_output_device(host: &cpal::Host, dev_num: i32) -> Option<cpal::Device> {
    if dev_num < 0 {
        return host.default_output_device();
    }
    host.output_devices().ok()?.nth(dev_num as usize)
}
