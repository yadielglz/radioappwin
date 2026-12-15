use base64::Engine as _;
use radioapp_core::audio::*;
use radioapp_core::models::*;
use std::f64::consts::PI;
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn generate_sine_stereo(seconds: f64, freq_hz: f64, amplitude: f32, sample_rate: u32) -> Vec<f32> {
    let frames = (seconds * sample_rate as f64) as usize;
    let mut data = vec![0.0_f32; frames * 2];
    for f in 0..frames {
        let s = ((2.0 * PI * freq_hz * f as f64 / sample_rate as f64).sin() as f32) * amplitude;
        data[f * 2] = s;
        data[f * 2 + 1] = s;
    }
    data
}

fn generate_beat_track(seconds: f64, bpm: f64, fade_out_tail: bool, sample_rate: u32) -> Vec<f32> {
    let frames = (seconds * sample_rate as f64) as usize;
    let mut data = vec![0.0_f32; frames * 2];
    let beat_period = 60.0 / bpm;
    for f in 0..frames {
        let t = f as f64 / sample_rate as f64;
        let beat_phase = t % beat_period;
        let env = (-beat_phase * 28.0).exp();
        let kick = (2.0 * PI * 75.0 * t).sin() * env * 0.75;
        let pad = (2.0 * PI * 440.0 * t).sin() * 0.08;
        let master_env = if fade_out_tail && t > seconds - 5.0 {
            ((seconds - t) / 5.0).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let s = ((kick + pad) * master_env) as f32;
        data[f * 2] = s;
        data[f * 2 + 1] = s;
    }
    data
}

fn drain_and_verify_clean(provider: &mut dyn SampleProvider) -> usize {
    let mut buf = vec![0.0_f32; 2048];
    let mut total = 0usize;
    loop {
        let read = provider.read(&mut buf);
        if read == 0 {
            break;
        }
        for &s in &buf[..read] {
            assert!(!s.is_nan(), "DSP emitted NaN sample");
            assert!(!s.is_infinite(), "DSP emitted Infinity sample");
        }
        total += read;
        if total > 44_100 * 2 * 30 {
            break;
        }
    }
    total
}

#[test]
fn linkwitz_riley_crossover_low_plus_high_sums_to_unity_magnitude() {
    let mut crossover = LinkwitzRileyCrossover::new(44_100, 180.0);
    let sine = generate_sine_stereo(1.0, 180.0, 0.5, 44_100);
    let mut sum_in_sq = 0.0_f64;
    let mut sum_out_sq = 0.0_f64;

    for f in 0..(sine.len() / 2) {
        let l = sine[f * 2];
        let r = sine[f * 2 + 1];
        let (low_l, _low_r, high_l, _high_r) = crossover.split_frame(l, r);
        if f > 2000 {
            sum_in_sq += (l as f64) * (l as f64);
            let recombined = (low_l + high_l) as f64;
            sum_out_sq += recombined * recombined;
        }
    }

    let ratio_db = 10.0 * (sum_out_sq / sum_in_sq).log10();
    assert!(
        (-0.25..=0.25).contains(&ratio_db),
        "Expected LR24 unity sum within ±0.25 dB, got {ratio_db}"
    );
}

#[test]
fn audio_track_analyzer_detects_bpm_lufs_and_fade_profile() {
    let beat_audio = generate_beat_track(22.0, 124.0, true, 44_100);
    let mut provider = MemorySampleProvider::new(beat_audio, 44_100);
    let result = analyze_track(&mut provider, -44.0);

    assert!(
        (121.0..=127.0).contains(&result.bpm),
        "Expected BPM ~124, got {}",
        result.bpm
    );
    assert!(
        result.bpm_confidence > 0.35,
        "Expected strong BPM confidence, got {}",
        result.bpm_confidence
    );
    assert!((-26.0..=-4.0).contains(&result.loudness_lufs));
    assert_eq!(TrackEdgeProfile::Fade, result.outro_profile);
    assert!(!result.waveform_peaks_base64.is_empty());
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(&result.waveform_peaks_base64)
        .unwrap();
    assert_eq!(200, decoded.len());
}

#[test]
fn wsola_time_stretcher_slow_down_and_speed_up_adjusts_duration_cleanly() {
    let audio = generate_sine_stereo(2.0, 440.0, 0.4, 44_100);

    let mut fast = WsolaTimeStretcher::new(Box::new(MemorySampleProvider::new(audio.clone(), 44_100)));
    fast.set_tempo(1.06);
    let mut fast_total = 0;
    let mut buf = vec![0.0_f32; 2048];
    loop {
        let r = fast.read(&mut buf);
        if r == 0 {
            break;
        }
        assert!(buf[..r].iter().all(|s| s.is_finite()));
        fast_total += r;
    }
    let fast_secs = fast_total as f64 / (2.0 * 44_100.0);
    assert!((1.75..=1.98).contains(&fast_secs), "fast_secs={fast_secs}");

    let mut slow = WsolaTimeStretcher::new(Box::new(MemorySampleProvider::new(audio, 44_100)));
    slow.set_tempo(0.94);
    let mut slow_total = 0;
    loop {
        let r = slow.read(&mut buf);
        if r == 0 {
            break;
        }
        assert!(buf[..r].iter().all(|s| s.is_finite()));
        slow_total += r;
    }
    let slow_secs = slow_total as f64 / (2.0 * 44_100.0);
    assert!((2.04..=2.25).contains(&slow_secs), "slow_secs={slow_secs}");
}

#[test]
fn mp3_gapless_header_parser_extracts_lame_encoder_delay_and_padding() {
    let mut fake_mp3 = vec![0u8; 512];
    fake_mp3[40..44].copy_from_slice(b"Xing");
    fake_mp3[160..169].copy_from_slice(b"LAME3.100");
    let delay: u16 = 576;
    let padding: u16 = 1536;
    fake_mp3[181] = (delay >> 4) as u8;
    fake_mp3[182] = (((delay & 0x0F) << 4) | ((padding >> 8) & 0x0F)) as u8;
    fake_mp3[183] = (padding & 0xFF) as u8;

    let mut cursor = Cursor::new(fake_mp3);
    let info = parse_mp3_gapless_reader(&mut cursor);

    assert!(info.has_lame_tag);
    assert_eq!(576 + 529, info.encoder_delay_samples);
    assert_eq!(1536, info.encoder_padding_samples);
}

#[test]
fn transition_planner_automix_beat_syncs_compatible_music_and_protects_station_ids() {
    let mut app_s = AppSettings::default();
    app_s.transition_mode = TransitionMode::AutoMix;
    app_s.crossfade_curve = CrossfadeCurve::BassSwapEq;
    let settings = TransitionSettings::from_app_settings(&app_s);

    let song_a = TrackCueSnapshot {
        file_path: "a.mp3".into(),
        category: "Music".into(),
        duration: Duration::from_secs(180),
        start_cue_ms: None,
        intro_cue_ms: None,
        outro_cue_ms: None,
        end_cue_ms: None,
        auto_cue_in_ms: Some(0),
        auto_mix_out_ms: Some(172_000),
        auto_cue_out_ms: Some(179_000),
        bpm: Some(122.0),
        bpm_confidence: Some(0.85),
        first_beat_ms: Some(250),
        outro_beat_ms: Some(171_500),
        loudness_lufs: Some(-13.0),
        true_peak_db: Some(-0.8),
        intro_profile: TrackEdgeProfile::Ramp,
        outro_profile: TrackEdgeProfile::Rhythmic,
        encoder_delay_samples: 0,
        encoder_padding_samples: 0,
    };
    let song_b = TrackCueSnapshot {
        file_path: "b.mp3".into(),
        duration: Duration::from_secs(190),
        auto_mix_out_ms: Some(182_000),
        auto_cue_out_ms: Some(189_000),
        bpm: Some(126.0),
        bpm_confidence: Some(0.90),
        first_beat_ms: Some(300),
        outro_beat_ms: Some(181_000),
        loudness_lufs: Some(-14.5),
        true_peak_db: Some(-1.0),
        outro_profile: TrackEdgeProfile::Fade,
        ..song_a.clone()
    };
    let station_id = TrackCueSnapshot {
        file_path: "id.mp3".into(),
        category: "StationId".into(),
        duration: Duration::from_secs(6),
        auto_mix_out_ms: Some(5800),
        auto_cue_out_ms: Some(6000),
        bpm: Some(124.0),
        bpm_confidence: Some(0.80),
        intro_profile: TrackEdgeProfile::Cold,
        outro_profile: TrackEdgeProfile::Cold,
        ..song_a.clone()
    };

    let music_plan = TransitionPlanner::compute_plan(&song_a, &song_b, &settings, false, None, None);
    assert_eq!("AutoMixBeatSync", music_plan.applied_strategy);
    assert!(music_plan.use_beat_sync);
    assert!(music_plan.use_bass_swap_eq);
    assert!((3.0..=10.0).contains(&music_plan.crossfade_duration.as_secs_f64()));

    let id_plan = TransitionPlanner::compute_plan(&song_a, &station_id, &settings, false, None, None);
    assert_eq!("VoiceCleanBreak", id_plan.applied_strategy);
    assert!(!id_plan.use_beat_sync);
    assert!(id_plan.crossfade_duration.as_secs_f64() <= 0.25);

    let manual = TransitionPlanner::compute_plan(
        &song_a,
        &song_b,
        &settings,
        true,
        Some(Duration::from_secs(45)),
        None,
    );
    assert_eq!("ManualCrossfade", manual.applied_strategy);
    assert_eq!(Duration::from_secs(45), manual.outgoing_mix_start);
}

#[test]
fn automix_sample_provider_executes_seamless_transition_and_raises_track_started() {
    let a_data = generate_sine_stereo(4.0, 220.0, 0.4, 44_100);
    let b_data = generate_sine_stereo(4.0, 440.0, 0.4, 44_100);

    let cue_a = TrackCueSnapshot {
        file_path: "a.wav".into(),
        category: "Music".into(),
        duration: Duration::from_secs(4),
        start_cue_ms: None,
        intro_cue_ms: None,
        outro_cue_ms: None,
        end_cue_ms: None,
        auto_cue_in_ms: Some(0),
        auto_mix_out_ms: Some(3000),
        auto_cue_out_ms: Some(4000),
        bpm: Some(120.0),
        bpm_confidence: Some(0.9),
        first_beat_ms: Some(0),
        outro_beat_ms: Some(3000),
        loudness_lufs: Some(-14.0),
        true_peak_db: Some(-1.0),
        intro_profile: TrackEdgeProfile::Ramp,
        outro_profile: TrackEdgeProfile::Fade,
        encoder_delay_samples: 0,
        encoder_padding_samples: 0,
    };
    let cue_b = TrackCueSnapshot {
        file_path: "b.wav".into(),
        bpm: Some(122.0),
        ..cue_a.clone()
    };

    let mut automix = AutoMixSampleProvider::new();
    let mut app_s = AppSettings::default();
    app_s.transition_mode = TransitionMode::SmartSegue;
    app_s.auto_mix_bass_swap_enabled = true;
    automix.update_settings(TransitionSettings::from_app_settings(&app_s), None);

    let started = Arc::new(Mutex::new(None::<String>));
    let started_clone = Arc::clone(&started);
    automix.set_on_preloaded_started(Arc::new(move |path, _| {
        *started_clone.lock().unwrap() = Some(path);
    }));

    automix.set_current(
        ManagedTrackStream::new(cue_a, Box::new(MemorySampleProvider::new(a_data, 44_100))),
        true,
    );
    automix.set_next(ManagedTrackStream::new(
        cue_b,
        Box::new(MemorySampleProvider::new(b_data, 44_100)),
    ));

    let total_samples = drain_and_verify_clean(&mut automix);
    assert_eq!(Some("b.wav".to_string()), *started.lock().unwrap());
    let total_sec = total_samples as f64 / (2.0 * 44_100.0);
    assert!((5.5..=7.9).contains(&total_sec), "total_sec={total_sec}");
}

#[test]
fn master_dsp_processor_enforces_true_peak_ceiling_and_decouples_monitor_mute() {
    let hot = generate_sine_stereo(0.5, 1000.0, 4.0, 44_100);
    let captured_bytes = Arc::new(AtomicUsize::new(0));
    let max_sample = Arc::new(AtomicUsize::new(0));
    let cap_ref = Arc::clone(&captured_bytes);
    let max_ref = Arc::clone(&max_sample);

    let dsp = MasterDspProcessor::new(
        Box::new(MemorySampleProvider::new(hot, 44_100)),
        Some(Arc::new(move |pcm| {
            cap_ref.fetch_add(pcm.len(), Ordering::Relaxed);
            for c in pcm.chunks_exact(2) {
                let s = i16::from_le_bytes([c[0], c[1]]).unsigned_abs() as usize;
                max_ref.fetch_max(s, Ordering::Relaxed);
            }
        })),
    );
    dsp.configure(0.0, true, -1.0, -50.0);

    let mut monitor = LocalMonitorVolumeProvider::new(Box::new(dsp.clone()));
    monitor.set_monitor_state(0.0, true);

    let mut buf = vec![0.0_f32; 2048];
    let mut max_mon = 0.0_f32;
    let mut block = 0usize;
    loop {
        let r = monitor.read(&mut buf);
        if r == 0 {
            break;
        }
        block += 1;
        if block > 6 {
            for &s in &buf[..r] {
                max_mon = max_mon.max(s.abs());
            }
        }
    }

    assert!(max_mon < 0.01, "Monitor should be muted, got {max_mon}");
    assert!(captured_bytes.load(Ordering::Relaxed) > 80_000);
    let ceiling_linear = db_to_linear(-1.0);
    let max_allowed = (ceiling_linear as f64 * 32767.0) as usize + 8;
    assert!(
        max_sample.load(Ordering::Relaxed) <= max_allowed,
        "Limiter exceeded ceiling: {}",
        max_sample.load(Ordering::Relaxed)
    );
    assert!(dsp.latest_telemetry().limiter_gain_reduction_db > 6.0);
}

#[test]
fn master_dsp_processor_tracks_real_audio_silence_for_watchdog() {
    let silence = vec![0.0_f32; 44_100 * 2 * 2];
    let mut dsp = MasterDspProcessor::new(Box::new(MemorySampleProvider::new(silence, 44_100)), None);
    dsp.configure(0.0, true, -1.0, -50.0);

    let mut buf = vec![0.0_f32; 4096];
    while dsp.read(&mut buf) > 0 {}

    let sil = dsp.latest_telemetry().consecutive_silence_seconds;
    assert!((1.9..=2.1).contains(&sil), "sil={sil}");
}

#[test]
fn transition_planner_automix_matches_double_time_and_half_time_bpms() {
    let mut app_s = AppSettings::default();
    app_s.transition_mode = TransitionMode::AutoMix;
    app_s.crossfade_curve = CrossfadeCurve::BassSwapEq;
    let settings = TransitionSettings::from_app_settings(&app_s);

    let half_time = TrackCueSnapshot {
        file_path: "half.mp3".into(),
        category: "Music".into(),
        duration: Duration::from_secs(180),
        start_cue_ms: None,
        intro_cue_ms: None,
        outro_cue_ms: None,
        end_cue_ms: None,
        auto_cue_in_ms: Some(0),
        auto_mix_out_ms: Some(172_000),
        auto_cue_out_ms: Some(179_000),
        bpm: Some(64.0),
        bpm_confidence: Some(0.80),
        first_beat_ms: Some(200),
        outro_beat_ms: Some(171_500),
        loudness_lufs: Some(-14.0),
        true_peak_db: Some(-1.0),
        intro_profile: TrackEdgeProfile::Ramp,
        outro_profile: TrackEdgeProfile::Fade,
        encoder_delay_samples: 0,
        encoder_padding_samples: 0,
    };
    let full_time = TrackCueSnapshot {
        file_path: "full.mp3".into(),
        bpm: Some(128.0),
        bpm_confidence: Some(0.85),
        ..half_time.clone()
    };

    let plan = TransitionPlanner::compute_plan(&half_time, &full_time, &settings, false, None, None);
    assert_eq!("AutoMixBeatSync", plan.applied_strategy);
    assert!(plan.use_beat_sync);
    assert!((0.99..=1.01).contains(&plan.outgoing_mix_tempo));
    assert!((0.99..=1.01).contains(&plan.incoming_start_tempo));
}

#[test]
fn automix_sample_provider_true_gapless_zero_overlap_exact_length() {
    let a = generate_sine_stereo(2.0, 220.0, 0.4, 44_100);
    let b = generate_sine_stereo(2.0, 440.0, 0.4, 44_100);
    let cue_a = TrackCueSnapshot {
        file_path: "a.wav".into(),
        category: "Music".into(),
        duration: Duration::from_secs(2),
        start_cue_ms: Some(0),
        intro_cue_ms: None,
        outro_cue_ms: None,
        end_cue_ms: Some(2000),
        auto_cue_in_ms: Some(0),
        auto_mix_out_ms: Some(2000),
        auto_cue_out_ms: Some(2000),
        bpm: None,
        bpm_confidence: None,
        first_beat_ms: None,
        outro_beat_ms: None,
        loudness_lufs: Some(-14.0),
        true_peak_db: Some(-1.0),
        intro_profile: TrackEdgeProfile::Cold,
        outro_profile: TrackEdgeProfile::Cold,
        encoder_delay_samples: 0,
        encoder_padding_samples: 0,
    };
    let cue_b = TrackCueSnapshot {
        file_path: "b.wav".into(),
        ..cue_a.clone()
    };

    let mut automix = AutoMixSampleProvider::new();
    let mut s = AppSettings::default();
    s.transition_mode = TransitionMode::TrueGapless;
    automix.update_settings(TransitionSettings::from_app_settings(&s), None);
    automix.set_current(ManagedTrackStream::new(cue_a, Box::new(MemorySampleProvider::new(a, 44_100))), true);
    automix.set_next(ManagedTrackStream::new(cue_b, Box::new(MemorySampleProvider::new(b, 44_100))));

    let total = drain_and_verify_clean(&mut automix);
    let secs = total as f64 / (2.0 * 44_100.0);
    assert!((3.98..=4.02).contains(&secs), "secs={secs}");
}

#[test]
fn automix_sample_provider_manual_crossfade_mid_track_transitions_immediately() {
    let a = generate_sine_stereo(10.0, 220.0, 0.4, 44_100);
    let b = generate_sine_stereo(3.0, 440.0, 0.4, 44_100);
    let cue_a = TrackCueSnapshot {
        file_path: "a.wav".into(),
        category: "Music".into(),
        duration: Duration::from_secs(10),
        start_cue_ms: Some(0),
        intro_cue_ms: None,
        outro_cue_ms: None,
        end_cue_ms: Some(10_000),
        auto_cue_in_ms: Some(0),
        auto_mix_out_ms: Some(9000),
        auto_cue_out_ms: Some(10_000),
        bpm: None,
        bpm_confidence: None,
        first_beat_ms: None,
        outro_beat_ms: None,
        loudness_lufs: Some(-14.0),
        true_peak_db: Some(-1.0),
        intro_profile: TrackEdgeProfile::Cold,
        outro_profile: TrackEdgeProfile::Fade,
        encoder_delay_samples: 0,
        encoder_padding_samples: 0,
    };
    let cue_b = TrackCueSnapshot {
        file_path: "b.wav".into(),
        duration: Duration::from_secs(3),
        end_cue_ms: Some(3000),
        auto_mix_out_ms: Some(2500),
        auto_cue_out_ms: Some(3000),
        ..cue_a.clone()
    };

    let mut automix = AutoMixSampleProvider::new();
    let mut s = AppSettings::default();
    s.manual_skip_crossfade_ms = 500;
    automix.update_settings(TransitionSettings::from_app_settings(&s), None);
    automix.set_current(ManagedTrackStream::new(cue_a, Box::new(MemorySampleProvider::new(a, 44_100))), true);
    automix.set_next(ManagedTrackStream::new(cue_b, Box::new(MemorySampleProvider::new(b, 44_100))));

    let mut warm = vec![0.0_f32; 44_100 * 2];
    automix.read(&mut warm);

    let started = Arc::new(Mutex::new(None::<String>));
    let started_ref = Arc::clone(&started);
    automix.set_on_preloaded_started(Arc::new(move |p, _| {
        *started_ref.lock().unwrap() = Some(p);
    }));

    assert!(automix.trigger_manual_crossfade(None));
    assert_eq!(Some("b.wav".to_string()), *started.lock().unwrap());

    let rem = drain_and_verify_clean(&mut automix);
    let rem_secs = rem as f64 / (2.0 * 44_100.0);
    assert!((2.8..=3.2).contains(&rem_secs), "rem_secs={rem_secs}");
}

#[test]
fn broadcast_mixer_bus_ducks_program_audio_while_cartwall_overlay_plays() {
    let prog = generate_sine_stereo(1.0, 220.0, 0.5, 44_100);
    let cart = vec![0.0_f32; 44_100]; // 0.5s stereo
    let mut mixer = BroadcastMixerBus::new(Box::new(MemorySampleProvider::new(prog, 44_100)));
    mixer.add_overlay(OverlayChannel::new(
        "cart:0",
        Box::new(MemorySampleProvider::new(cart, 44_100)),
        1.0,
        true,
        -12.0,
    ));

    let mut buf = vec![0.0_f32; 44_100 * 2];
    let read = mixer.read(&mut buf);
    assert_eq!(buf.len(), read);

    let ducked_peak = buf[10_000 * 2..15_000 * 2]
        .iter()
        .fold(0.0_f32, |m, &s| m.max(s.abs()));
    let released_peak = buf[39_000 * 2..43_000 * 2]
        .iter()
        .fold(0.0_f32, |m, &s| m.max(s.abs()));

    assert!(ducked_peak < 0.20, "ducked_peak={ducked_peak}");
    assert!(released_peak > 0.38, "released_peak={released_peak}");
}

#[test]
fn automix_song_to_sweeper_preserves_full_song_duration_with_full_punch_entry() {
    let song = generate_sine_stereo(10.0, 220.0, 0.4, 44_100);
    let swp = generate_sine_stereo(4.0, 880.0, 0.5, 44_100);

    let cue_song = TrackCueSnapshot {
        file_path: "song.wav".into(),
        category: "Music".into(),
        duration: Duration::from_secs(10),
        start_cue_ms: None,
        intro_cue_ms: None,
        outro_cue_ms: None,
        end_cue_ms: None,
        auto_cue_in_ms: Some(0),
        auto_mix_out_ms: Some(3500),
        auto_cue_out_ms: Some(10_000),
        bpm: Some(120.0),
        bpm_confidence: Some(0.9),
        first_beat_ms: Some(0),
        outro_beat_ms: Some(3500),
        loudness_lufs: Some(-14.0),
        true_peak_db: Some(-1.0),
        intro_profile: TrackEdgeProfile::Ramp,
        outro_profile: TrackEdgeProfile::Rhythmic,
        encoder_delay_samples: 0,
        encoder_padding_samples: 0,
    };
    let cue_swp = TrackCueSnapshot {
        file_path: "swp.wav".into(),
        category: "Sweeper".into(),
        duration: Duration::from_secs(4),
        auto_mix_out_ms: Some(3000),
        auto_cue_out_ms: Some(4000),
        bpm: None,
        bpm_confidence: None,
        first_beat_ms: None,
        outro_beat_ms: None,
        intro_profile: TrackEdgeProfile::Cold,
        outro_profile: TrackEdgeProfile::Fade,
        ..cue_song.clone()
    };

    let mut automix = AutoMixSampleProvider::new();
    let mut s = AppSettings::default();
    s.transition_mode = TransitionMode::AutoMix;
    automix.update_settings(TransitionSettings::from_app_settings(&s), None);

    let used_plan = Arc::new(Mutex::new(None::<TransitionPlan>));
    let used_ref = Arc::clone(&used_plan);
    automix.set_on_preloaded_started(Arc::new(move |_, plan| {
        *used_ref.lock().unwrap() = plan;
    }));

    automix.set_current(ManagedTrackStream::new(cue_song, Box::new(MemorySampleProvider::new(song, 44_100))), true);
    automix.set_next(ManagedTrackStream::new(cue_swp, Box::new(MemorySampleProvider::new(swp, 44_100))));

    let total = drain_and_verify_clean(&mut automix);
    let secs = total as f64 / (2.0 * 44_100.0);
    let plan = used_plan.lock().unwrap().clone().expect("expected plan");
    assert_eq!("SweeperEntry", plan.applied_strategy);
    assert!(plan.full_punch_incoming);
    assert!((13.5..=14.0).contains(&secs), "secs={secs}");
}

#[test]
fn transition_planner_radio_gapless_plays_cold_and_rhythmic_to_end_and_segues_fade_tails() {
    let settings = TransitionSettings::from_app_settings(&AppSettings::default());
    assert_eq!(TransitionMode::RadioGapless, settings.mode);

    let rhythmic = TrackCueSnapshot {
        file_path: "salsa1.mp3".into(),
        category: "Music".into(),
        duration: Duration::from_secs(240),
        start_cue_ms: None,
        intro_cue_ms: None,
        outro_cue_ms: None,
        end_cue_ms: None,
        auto_cue_in_ms: Some(0),
        auto_mix_out_ms: Some(232_500),
        auto_cue_out_ms: Some(239_000),
        bpm: Some(96.0),
        bpm_confidence: Some(0.90),
        first_beat_ms: Some(200),
        outro_beat_ms: Some(232_000),
        loudness_lufs: Some(-13.0),
        true_peak_db: Some(-0.8),
        intro_profile: TrackEdgeProfile::Ramp,
        outro_profile: TrackEdgeProfile::Rhythmic,
        encoder_delay_samples: 0,
        encoder_padding_samples: 0,
    };
    let cold = TrackCueSnapshot {
        file_path: "cold.mp3".into(),
        outro_profile: TrackEdgeProfile::Cold,
        ..rhythmic.clone()
    };
    let fade = TrackCueSnapshot {
        file_path: "fade.mp3".into(),
        auto_mix_out_ms: Some(235_000),
        auto_cue_out_ms: Some(239_000),
        outro_profile: TrackEdgeProfile::Fade,
        ..rhythmic.clone()
    };
    let next_song = TrackCueSnapshot {
        file_path: "salsa2.mp3".into(),
        duration: Duration::from_secs(210),
        auto_mix_out_ms: Some(203_000),
        auto_cue_out_ms: Some(209_000),
        ..rhythmic.clone()
    };
    let next_cold = TrackCueSnapshot {
        file_path: "next_cold.mp3".into(),
        intro_profile: TrackEdgeProfile::Cold,
        ..next_song.clone()
    };

    let p1 = TransitionPlanner::compute_plan(&rhythmic, &next_song, &settings, false, None, None);
    assert_eq!("RadioGapless", p1.applied_strategy);
    assert!(!p1.use_beat_sync);
    assert!(p1.full_punch_incoming);
    assert!((0.14..=0.22).contains(&p1.crossfade_duration.as_secs_f64()));
    assert!((238.75..=238.90).contains(&p1.outgoing_mix_start.as_secs_f64()));

    let p2 = TransitionPlanner::compute_plan(&cold, &next_cold, &settings, false, None, None);
    assert_eq!("RadioGapless", p2.applied_strategy);
    assert!((0.05..=0.08).contains(&p2.crossfade_duration.as_secs_f64()));

    let p3 = TransitionPlanner::compute_plan(&fade, &next_song, &settings, false, None, None);
    assert_eq!("RadioGaplessFadeSegue", p3.applied_strategy);
    assert!((1.50..=2.10).contains(&p3.crossfade_duration.as_secs_f64()));

    let p4 = TransitionPlanner::compute_plan(&fade, &next_cold, &settings, false, None, None);
    assert_eq!("RadioGaplessFadeSegue", p4.applied_strategy);
    assert!((0.90..=1.25).contains(&p4.crossfade_duration.as_secs_f64()));
}

#[test]
fn automix_radio_gapless_delivers_zero_gap_full_length_broadcast_feel() {
    let a = generate_sine_stereo(4.0, 220.0, 0.4, 44_100);
    let b = generate_sine_stereo(4.0, 440.0, 0.4, 44_100);
    let cue_a = TrackCueSnapshot {
        file_path: "a.wav".into(),
        category: "Music".into(),
        duration: Duration::from_secs(4),
        start_cue_ms: None,
        intro_cue_ms: None,
        outro_cue_ms: None,
        end_cue_ms: None,
        auto_cue_in_ms: Some(0),
        auto_mix_out_ms: Some(2000),
        auto_cue_out_ms: Some(4000),
        bpm: Some(120.0),
        bpm_confidence: Some(0.9),
        first_beat_ms: Some(0),
        outro_beat_ms: Some(2000),
        loudness_lufs: Some(-14.0),
        true_peak_db: Some(-1.0),
        intro_profile: TrackEdgeProfile::Ramp,
        outro_profile: TrackEdgeProfile::Rhythmic,
        encoder_delay_samples: 0,
        encoder_padding_samples: 0,
    };
    let cue_b = TrackCueSnapshot {
        file_path: "b.wav".into(),
        ..cue_a.clone()
    };

    let mut automix = AutoMixSampleProvider::new();
    automix.update_settings(TransitionSettings::from_app_settings(&AppSettings::default()), None);

    let used = Arc::new(Mutex::new(None::<TransitionPlan>));
    let used_ref = Arc::clone(&used);
    automix.set_on_preloaded_started(Arc::new(move |_, plan| {
        *used_ref.lock().unwrap() = plan;
    }));

    automix.set_current(ManagedTrackStream::new(cue_a, Box::new(MemorySampleProvider::new(a, 44_100))), true);
    automix.set_next(ManagedTrackStream::new(cue_b, Box::new(MemorySampleProvider::new(b, 44_100))));

    let total = drain_and_verify_clean(&mut automix);
    let secs = total as f64 / (2.0 * 44_100.0);
    assert_eq!("RadioGapless", used.lock().unwrap().as_ref().unwrap().applied_strategy);
    assert!((7.70..=7.95).contains(&secs), "secs={secs}");
}
