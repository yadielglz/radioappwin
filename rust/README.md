# RadioApp Studio — v26.1214.2102 (Native Rust Edition)

Pure Rust broadcast radio automation workstation for **Windows 11 x64** and **Linux Debian (amd64)**.

## Architecture

- **`crates/radioapp-core`** — Platform-agnostic broadcast DSP, audio engine, scheduler, persistence, streaming, and self-updater:
  - **Audio DSP & Transitions**: `RadioGapless` (FM radio station feel default), two-phase FM Broadcast Sweeper transitions (`Song → Sweeper` lets songs finish cleanly; `Sweeper → Song` sweeps tails over ramps), `AutoMix` beat-sync + WSOLA time-stretcher + LR24 Bass-Swap EQ, `SmartSegue`, `TrueGapless`, `ClassicCrossfade`.
  - **Master Broadcast Bus**: `BroadcastMixerBus` (8-pad Cartwall + Sweeper overlays + Mic Talk-Over ducking), `MasterDspProcessor` (5ms lookahead brickwall true-peak limiter, EBU R128 K-weighted momentary LUFS, dead-air silence watchdog, post-DSP pre-monitor PCM16 stream tap), `LocalMonitorVolumeProvider`.
  - **Multi-Format Decoding & Analysis**: Pure Rust `symphonia` (MP3, WAV, FLAC, M4A/AAC, OGG) + `lofty` metadata/artwork + LAME gapless header parser + single-pass LUFS/BPM/edge-profile/200-bin waveform analyzer.
  - **Scheduling & Imaging Enforcement**: Visual 24-Hour `RotationBlock` scheduler with 59:59 broadcast hour back-timing, zero old-rotation spillover past top-of-hour changes, next-hour lead-in pre-queuing, and strict once-per-hourset Station ID enforcement.
  - **100% Data Compatibility with Legacy C# v26.x**: Reads and upgrades existing `%APPDATA%\RadioApp\radioapp.db` (EF Core SQLite schema) and `settings.json` (PascalCase JSON + integer enums + Win32 DPAPI secrets with exact entropy).
  - **Live Streaming**: Icecast2 (`SOURCE`) + SHOUTcast v1/v2 with bundled `libmp3lame` MP3 encoding and live metadata push.
  - **Cloud PC / Headless Continuity**: Precision drift-compensated `HeadlessBroadcastClockPlayer` automatically takes over if no hardware audio device exists or RDP disconnects.
- **`crates/radioapp-studio`** — Pure Rust native GUI (`egui` / `eframe`) with 60fps custom broadcast widgets (Stereo VU Meter, interactive Waveform Cue Scrubber, 24-Hour Rotation Timeline, Station ID 60-minute Window Bar) and `cpal` WASAPI/ALSA audio output.

## Building Locally

### Linux Debian / Ubuntu
```bash
sudo apt-get install -y pkg-config libasound2-dev libgtk-3-dev libgl1-mesa-dev \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev \
  libwayland-dev libx11-dev libxcursor-dev libxi-dev libxrandr-dev

cd rust
cargo test --workspace
cargo build --release --workspace
./packaging/debian/build-deb.sh
```

### Windows 11 x64
```powershell
cd rust
cargo test --workspace
cargo build --release --workspace
```
