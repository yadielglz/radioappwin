using System;
using System.Collections.Generic;
using System.IO;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Threading;
using Microsoft.Win32;
using NAudio.Wave;
using NAudio.Wave.SampleProviders;
using RadioApp.Audio;
using RadioApp.Models;

namespace RadioApp.Services;

/// <summary>
/// Windows 10/11 & Cloud PC master audio playout engine hosting:
/// - AutoMixSampleProvider (AutoMix Beat-Sync + Smart Segue + True Gapless + Manual Crossfade)
/// - BroadcastMixerBus (Program + 8-Channel Cartwall Overlay + Live Mic Talk-Over Ducking)
/// - MasterDspProcessor (Broadcast Gain + 5ms Lookahead True-Peak Limiter + Live LUFS/Peak Telemetry + Broadcast PCM Tap)
/// - LocalMonitorVolumeProvider (Decoupled Studio Monitor Volume/Mute)
/// - In unattended mode the program runs on HeadlessBroadcastClockPlayer and sound devices only get a copy
/// - Independent PFL / Audition Preview Player on selectable cue output device
/// </summary>
public sealed class AudioPlaybackService : IDisposable
{
	private readonly AutoMixSampleProvider _autoMix = new AutoMixSampleProvider();
	private readonly BroadcastMixerBus _mixerBus;
	private readonly MasterDspProcessor _masterDsp;
	private readonly LocalMonitorVolumeProvider _monitorStage;
	private readonly SwitchableOutputFeed _outputFeed;
	private readonly LocalMonitorOutput _localMonitor;
	private readonly DispatcherTimer _uiTimer;
	private readonly object _outputGate = new object();

	private IWavePlayer? _masterOutput;
	private int _outputDeviceNumber = -1;
	private bool _autoFallbackToHeadless = true;
	private bool _cloudUnattendedMode = true;
	private bool _isUsingHeadlessClock;
	private bool _failedOver;
	private volatile bool _sessionDisconnected;
	private bool _usingSubstituteDevice;
	private string _outputDeviceName = string.Empty;
	private string _pflDeviceName = string.Empty;
	private int _restoreCheckRunning;
	private DateTime _lastOutputFailureUtc = DateTime.MinValue;
	private readonly DispatcherTimer _deviceTimer;
	private DateTime _restoredAtUtc = DateTime.MinValue;
	private DateTime _nextRestoreUtc = DateTime.MinValue;
	private TimeSpan _restoreBackoff = MinRestoreBackoff;
	private static readonly TimeSpan MinRestoreBackoff = TimeSpan.FromSeconds(10);
	private static readonly TimeSpan MaxRestoreBackoff = TimeSpan.FromMinutes(20);
	private volatile bool _disposed;
	private AppSettings? _latestSettings;
	private DeckPlaybackState _state = DeckPlaybackState.Stopped;

	// PFL Audition Player
	private WaveOutEvent? _pflOutput;
	private WaveStream? _pflReader;
	private int _pflDeviceNumber = -1;

	// Live Mic Talk-Over Capture
	private WaveInEvent? _micInput;
	private BufferedWaveProvider? _micBuffer;
	private bool _micActive;

	public DeckPlaybackState State => _state;
	public TimeSpan Position => _autoMix.CurrentTrack?.Position ?? TimeSpan.Zero;
	public TimeSpan Duration => _autoMix.CurrentTrack?.Duration ?? TimeSpan.Zero;
	public TransitionPlan? PlannedNextTransition => _autoMix.PlannedNextTransition;
	public bool IsTransitioning => _autoMix.IsTransitioning;
	public bool IsMicTalkOverActive => _micActive;
	public bool IsPflPlaying => _pflOutput != null && _pflOutput.PlaybackState == PlaybackState.Playing;
	public bool IsUsingHeadlessClock => _isUsingHeadlessClock;
	public bool HasTrack => _autoMix.CurrentTrack != null;
	public string? CurrentFilePath => _autoMix.CurrentTrack?.Cue.FilePath;

	/// <summary>
	/// What the operator (or automation) wants, as opposed to what the deck is doing. Cleared only by
	/// Stop, Pause and Eject, so a deck that died can be told apart from one stopped on purpose.
	/// </summary>
	public bool WantsPlayback { get; set; }

	/// <summary>Frames pulled by the output so far; stands still when the device has stalled.</summary>
	public long FramesRendered => _masterDsp.TotalFramesRendered;
	public AudioTelemetrySnapshot LatestTelemetry => _masterDsp.LatestTelemetry;

	/// <summary>
	/// In unattended mode the program always runs on the software clock and a sound device only gets a
	/// copy, so Remote Desktop connecting, disconnecting or changing devices never touches the broadcast.
	/// </summary>
	private bool BroadcastIsIndependent => _cloudUnattendedMode;

	public string ActiveClockStatusText => _isUsingHeadlessClock
		? (_failedOver
			? (_sessionDisconnected ? "CLOUD CLOCK (RDP Failover Active)" : "CLOUD CLOCK (Sound device lost, retrying)")
			: BroadcastIsIndependent && _outputDeviceNumber != AppVersionInfo.HeadlessCloudClockDeviceNumber
				? $"CLOUD CLOCK (24/7, {_localMonitor.Status})"
				: "CLOUD CLOCK (Headless 24/7)")
		: (_usingSubstituteDevice ? $"WINDOWS DEFAULT ('{_outputDeviceName}' not connected)" : "HARDWARE AUDIO");

	public event Action<DeckPlaybackState, TimeSpan, TimeSpan>? PlaybackUpdated;
	public event Action<AudioTelemetrySnapshot>? TelemetryUpdated;
	public event Action<string, bool>? OutputEngineStatusChanged;
	public event Action? TrackEnded;
	public event Action? MicTalkOverLost;
	public event Action<string, TransitionPlan?>? PreloadedTrackStarted;
	public event Action<string>? PlaybackFailed;
	public event Action<byte[]>? ProgramOutputAvailable;

	static AudioPlaybackService()
	{
		// Register Windows 10/11 MediaFoundation decoder for FLAC, M4A, AAC, WMA
		AudioFileProbeCore.PlatformExtendedReaderFactory = path => new MediaFoundationReader(path);
	}

	public AudioPlaybackService()
	{
		_mixerBus = new BroadcastMixerBus(_autoMix) { ContinuousOutput = true, ProgramActive = false };
		_masterDsp = new MasterDspProcessor(_mixerBus, pcm => ProgramOutputAvailable?.Invoke(pcm));
		_monitorStage = new LocalMonitorVolumeProvider(_masterDsp);
		var tee = new MonitorTee(new SampleToWaveProvider16(_monitorStage));
		_outputFeed = new SwitchableOutputFeed(tee);
		_localMonitor = new LocalMonitorOutput(tee);
		_localMonitor.StatusChanged += ReportOutputStatus;

		_autoMix.PreloadedTrackStarted += OnAutoMixPreloadedTrackStarted;
		_autoMix.TrackQueueExhausted += OnAutoMixQueueExhausted;

		if (OperatingSystem.IsWindows())
		{
			try
			{
				SystemEvents.SessionSwitch += OnWindowsSessionSwitch;
			}
			catch (Exception ex)
			{
				LogService.Warn("CloudPC", $"Could not subscribe to SystemEvents.SessionSwitch: {ex.Message}");
			}
		}

		// Above rendering priority: on a PC without a GPU (Cloud PC, RDP) drawing can use up all
		// lower-priority time, and the position shown would then stand still.
		_uiTimer = new DispatcherTimer(DispatcherPriority.DataBind)
		{
			Interval = TimeSpan.FromMilliseconds(100.0)
		};
		_uiTimer.Tick += (_, _) =>
		{
			PlaybackUpdated?.Invoke(_state, Position, Duration);
			TelemetryUpdated?.Invoke(_masterDsp.LatestTelemetry);
		};
		_uiTimer.Start();

		_deviceTimer = new DispatcherTimer(DispatcherPriority.Normal) { Interval = TimeSpan.FromSeconds(15) };
		_deviceTimer.Tick += (_, _) => TryRestoreConfiguredDevice();
		_deviceTimer.Start();
	}

	public static IReadOnlyList<AudioDeviceInfo> GetOutputDevices()
	{
		var devices = new List<AudioDeviceInfo>
		{
			new AudioDeviceInfo { DeviceNumber = -1, Name = "Windows Default Playback Device" },
			new AudioDeviceInfo { DeviceNumber = AppVersionInfo.HeadlessCloudClockDeviceNumber, Name = "Headless Cloud Broadcast Clock (RDP-Safe, No Soundcard)" }
		};
		try
		{
			for (int i = 0; i < WaveOut.DeviceCount; i++)
			{
				WaveOutCapabilities caps = WaveOut.GetCapabilities(i);
				devices.Add(new AudioDeviceInfo { DeviceNumber = i, Name = caps.ProductName });
			}
		}
		catch (Exception ex)
		{
			LogService.Warn("AudioDevices", $"WaveOut enumeration warning: {ex.Message}");
		}
		return devices;
	}

	public static IReadOnlyList<AudioDeviceInfo> GetInputDevices()
	{
		var devices = new List<AudioDeviceInfo>
		{
			new AudioDeviceInfo { DeviceNumber = -1, Name = "Windows Default Recording Device" }
		};
		try
		{
			for (int i = 0; i < WaveIn.DeviceCount; i++)
			{
				WaveInCapabilities caps = WaveIn.GetCapabilities(i);
				devices.Add(new AudioDeviceInfo { DeviceNumber = i, Name = caps.ProductName });
			}
		}
		catch (Exception ex)
		{
			LogService.Warn("AudioDevices", $"WaveIn enumeration warning: {ex.Message}");
		}
		return devices;
	}

	public void ApplyAudioSettings(AppSettings settings, TransitionMode? playsetModeOverride = null)
	{
		_latestSettings = settings;
		_pflDeviceNumber = settings.PflOutputDeviceNumber;
		_pflDeviceName = settings.PflOutputDeviceName;
		_autoFallbackToHeadless = settings.AutoFallbackToHeadlessClock;
		bool modeChanged = _cloudUnattendedMode != settings.CloudUnattendedModeEnabled;
		_cloudUnattendedMode = settings.CloudUnattendedModeEnabled;

		_autoMix.UpdateSettings(TransitionSettings.FromAppSettings(settings), playsetModeOverride);
		_masterDsp.Configure(
			settings.BroadcastMasterGainDb,
			settings.AudioLimiterEnabled,
			settings.TruePeakCeilingDb,
			settings.SilenceWatchdogThresholdDb);
		_monitorStage.SetMonitorState(settings.LocalMonitorVolume, settings.LocalMonitorMuted);

		if (_micActive)
		{
			_mixerBus.SetMicDucking(true, settings.MicDuckDb);
		}

		// Live hot-swap output device (including switching to/from Headless Cloud Clock!)
		if (_outputDeviceNumber != settings.OutputDeviceNumber ||
			!string.Equals(_outputDeviceName, settings.OutputDeviceName, StringComparison.OrdinalIgnoreCase))
		{
			_outputDeviceNumber = settings.OutputDeviceNumber;
			_outputDeviceName = settings.OutputDeviceName;
			if (_masterOutput != null && !BroadcastIsIndependent) modeChanged = true;
		}
		bool monitor = BroadcastIsIndependent && _outputDeviceNumber != AppVersionInfo.HeadlessCloudClockDeviceNumber;
		_localMonitor.Configure(monitor, _outputDeviceNumber, _outputDeviceName);
		if (modeChanged && _masterOutput != null) SwapOutput(failoverReason: null);
	}

	public void SetMonitorState(double volume, bool muted) => _monitorStage.SetMonitorState(volume, muted);

	public void ForceHeadlessFailover(string reason)
	{
		SwapOutput(failoverReason: reason);
	}

	/// <summary>Closes and reopens the configured device, for when a driver stops pulling audio without an error.</summary>
	public void RestartOutput() => SwapOutput(failoverReason: null);

	public bool LoadTrack(LibraryItem item, bool smoothCrossfadeIfPlaying = false)
	{
		try
		{
			if (!MediaReachability.Shared.IsReachable(item.FilePath))
			{
				throw new FileNotFoundException("Audio file is missing or cannot be read.", item.FilePath);
			}

			ManagedTrackStream stream = CreateManagedTrackStream(item);
			item.RetryAfterUtc = default;
			EnsureMasterOutputInitialized();

			if (smoothCrossfadeIfPlaying && _state == DeckPlaybackState.Playing && _autoMix.CurrentTrack != null)
			{
				if (_autoMix.TriggerManualCrossfade(stream))
				{
					_masterDsp.ResetSilenceCounter();
					PlaybackUpdated?.Invoke(_state, Position, Duration);
					return true;
				}
			}

			lock (_outputGate)
			{
				_mixerBus.ProgramActive = false;
				_autoMix.SetCurrent(stream, seekToEffectiveStart: true);
				_masterDsp.ResetSilenceCounter();
				_state = DeckPlaybackState.Stopped;
			}
			PlaybackUpdated?.Invoke(_state, Position, Duration);
			return true;
		}
		catch (Exception ex)
		{
			item.RetryAfterUtc = DateTime.UtcNow + (ex is FileNotFoundException ? MissingRest : DamagedRest);
			LogService.Warn("Playback", $"Failed to load '{item.FilePath}': {ex.Message}");
			PlaybackFailed?.Invoke(ex.Message);
			return false;
		}
	}

	// How long Auto-DJ avoids a file that would not load, unless nothing else is left. A missing file
	// may just be a drive that comes back.
	private static readonly TimeSpan MissingRest = TimeSpan.FromMinutes(1);
	private static readonly TimeSpan DamagedRest = TimeSpan.FromMinutes(10);

	public bool PreloadNext(LibraryItem item)
	{
		try
		{
			if (!MediaReachability.Shared.IsReachable(item.FilePath))
			{
				item.RetryAfterUtc = DateTime.UtcNow + MissingRest;
				return false;
			}
			ManagedTrackStream nextStream = CreateManagedTrackStream(item);
			item.RetryAfterUtc = default;
			_autoMix.SetNext(nextStream);
			return true;
		}
		catch (Exception ex)
		{
			item.RetryAfterUtc = DateTime.UtcNow + DamagedRest;
			LogService.Warn("Playback", $"Could not preload '{item.Title}': {ex.Message}");
			return false;
		}
	}

	public void ClearPreloadedNext() => _autoMix.ClearNext();

	public bool TriggerSmoothSkipToPreloaded()
	{
		if (_state != DeckPlaybackState.Playing) return false;
		bool ok = _autoMix.TriggerManualCrossfade();
		if (ok) _masterDsp.ResetSilenceCounter();
		return ok;
	}

	public void Play()
	{
		if (_autoMix.CurrentTrack == null)
		{
			PlaybackFailed?.Invoke("Load a playable audio file first.");
			return;
		}
		WantsPlayback = true;
		lock (_outputGate)
		{
			_masterDsp.ResetSilenceCounter();
			_mixerBus.ProgramActive = true;
			StartOutputLocked();
			_state = DeckPlaybackState.Playing;
		}
		PlaybackUpdated?.Invoke(_state, Position, Duration);
	}

	public void Pause()
	{
		WantsPlayback = false;
		lock (_outputGate)
		{
			if (_state == DeckPlaybackState.Playing)
			{
				_mixerBus.ProgramActive = false;
				_state = DeckPlaybackState.Paused;
			}
		}
		PlaybackUpdated?.Invoke(_state, Position, Duration);
	}

	public void Stop()
	{
		WantsPlayback = false;
		lock (_outputGate)
		{
			_mixerBus.ProgramActive = false;
			_state = DeckPlaybackState.Stopped;
		}
		_autoMix.SeekCurrent(_autoMix.CurrentTrack?.Cue.EffectiveStart ?? TimeSpan.Zero);
		PlaybackUpdated?.Invoke(_state, Position, Duration);
	}

	/// <summary>Stops and unloads the deck.</summary>
	public void Eject()
	{
		Stop();
		_autoMix.Reset();
	}

	public void Seek(TimeSpan position)
	{
		_autoMix.SeekCurrent(position);
		PlaybackUpdated?.Invoke(_state, Position, Duration);
	}

	public void SetManualTempo(double tempo) => _autoMix.SetManualTempo(tempo);

	public bool TriggerCartPad(CartPadConfig pad)
	{
		try
		{
			if (!MediaReachability.Shared.IsReachable(pad.FilePath)) return false;
			EnsureMasterOutputInitialized();
			WaveStream reader = AudioFileProbeCore.CreateReader(pad.FilePath);
			ISampleProvider stereo = AudioFileProbeCore.NormalizeToStereo44100(reader);
			var overlay = new OverlayChannel(
				$"cart:{pad.SlotIndex}",
				stereo,
				(float)Math.Clamp(pad.Volume, 0.0, 2.0),
				pad.DuckMusic,
				pad.DuckDb,
				reader);
			_mixerBus.AddOverlay(overlay);

			lock (_outputGate) { StartOutputLocked(); }
			return true;
		}
		catch (Exception ex)
		{
			LogService.Warn("Cartwall", $"Failed to trigger pad '{pad.Label}': {ex.Message}");
			PlaybackFailed?.Invoke($"Cart pad error: {ex.Message}");
			return false;
		}
	}

	public bool TriggerOverlay(string filePath, bool duckMusic, double duckDb, double volume = 1.0, string? channelId = null)
	{
		try
		{
			if (!MediaReachability.Shared.IsReachable(filePath)) return false;
			EnsureMasterOutputInitialized();
			WaveStream reader = AudioFileProbeCore.CreateReader(filePath);
			ISampleProvider stereo = AudioFileProbeCore.NormalizeToStereo44100(reader);
			var overlay = new OverlayChannel(
				string.IsNullOrWhiteSpace(channelId) ? "imaging:overlay" : channelId,
				stereo,
				(float)Math.Clamp(volume, 0.0, 2.0),
				duckMusic,
				duckDb,
				reader);
			_mixerBus.AddOverlay(overlay);

			lock (_outputGate) { StartOutputLocked(); }
			return true;
		}
		catch (Exception ex)
		{
			LogService.Warn("ImagingOverlay", $"Failed to trigger overlay '{Path.GetFileName(filePath)}': {ex.Message}");
			PlaybackFailed?.Invoke($"Imaging overlay error: {ex.Message}");
			return false;
		}
	}

	public void StopCartPad(int slotIndex) => _mixerBus.StopOverlay($"cart:{slotIndex}");

	public void StopAllOverlays() => _mixerBus.ClearAllOverlays();

	public bool SetMicTalkOver(bool enable, int inputDeviceNumber, double duckDb)
	{
		if (!enable)
		{
			StopMicTalkOver();
			return true;
		}
		try
		{
			StopMicTalkOver();
			EnsureMasterOutputInitialized();
			var waveFormat = new WaveFormat(44100, 16, 1);
			_micBuffer = new BufferedWaveProvider(waveFormat)
			{
				DiscardOnBufferOverflow = true,
				BufferDuration = TimeSpan.FromMilliseconds(250)
			};
			_micInput = new WaveInEvent
			{
				DeviceNumber = AudioDeviceResolver.Resolve(inputDeviceNumber, _latestSettings?.InputDeviceName, GetInputDevices()),
				WaveFormat = waveFormat,
				BufferMilliseconds = 40
			};
			_micInput.DataAvailable += (_, e) => _micBuffer?.AddSamples(e.Buffer, 0, e.BytesRecorded);
			WaveInEvent mic = _micInput;
			mic.RecordingStopped += (_, e) => DispatchUi(() =>
			{
				// Ignore our own StopMicTalkOver; only an unplugged or failed microphone gets past this.
				if (_disposed || !ReferenceEquals(_micInput, mic)) return;
				LogService.Warn("MicTalkOver", $"Microphone stopped unexpectedly: {e.Exception?.Message ?? "device lost"}");
				StopMicTalkOver();
				MicTalkOverLost?.Invoke();
			});

			ISampleProvider micStereo = new MonoToStereoSampleProvider(_micBuffer.ToSampleProvider());
			_mixerBus.AddOverlay(new OverlayChannel("mic:talkover", micStereo, 1.0f, true, duckDb));
			_mixerBus.SetMicDucking(true, duckDb);
			_micInput.StartRecording();
			_micActive = true;

			lock (_outputGate) { StartOutputLocked(); }
			return true;
		}
		catch (Exception ex)
		{
			LogService.Error("MicTalkOver", "Failed to open microphone input", ex);
			StopMicTalkOver();
			PlaybackFailed?.Invoke($"Mic Talk-Over failed: {ex.Message}");
			return false;
		}
	}

	public void StopMicTalkOver()
	{
		_micActive = false;
		_mixerBus.SetMicDucking(false, -12.0);
		_mixerBus.StopOverlay("mic:talkover");
		WaveInEvent? mic = _micInput;
		_micInput = null;
		_micBuffer = null;
		try { mic?.StopRecording(); } catch { }
		mic?.Dispose();
	}

	public bool PlayPfl(string filePath, TimeSpan? startAt = null)
	{
		StopPfl();
		if (_pflDeviceNumber == AppVersionInfo.HeadlessCloudClockDeviceNumber)
		{
			return false;
		}
		try
		{
			if (!MediaReachability.Shared.IsReachable(filePath)) return false;
			_pflReader = AudioFileProbeCore.CreateReader(filePath);
			if (startAt.HasValue && startAt.Value > TimeSpan.Zero && startAt.Value < _pflReader.TotalTime)
			{
				_pflReader.CurrentTime = startAt.Value;
			}
			ISampleProvider stereo = AudioFileProbeCore.NormalizeToStereo44100(_pflReader);
			_pflOutput = new WaveOutEvent { DeviceNumber = AudioDeviceResolver.Resolve(_pflDeviceNumber, _pflDeviceName, GetOutputDevices()), DesiredLatency = 100 };
			_pflOutput.Init(new SampleToWaveProvider16(stereo));
			_pflOutput.Play();
			return true;
		}
		catch (Exception ex)
		{
			LogService.Warn("PFL", $"Audition playback failed: {ex.Message}");
			StopPfl();
			return false;
		}
	}

	public void StopPfl()
	{
		try { _pflOutput?.Stop(); } catch { }
		_pflOutput?.Dispose();
		_pflOutput = null;
		_pflReader?.Dispose();
		_pflReader = null;
	}

	public static void PlayTestTone(int outputDeviceNumber)
	{
		if (outputDeviceNumber == AppVersionInfo.HeadlessCloudClockDeviceNumber)
		{
			return;
		}
		try
		{
			var gen = new SignalGenerator(44100, 2) { Gain = 0.18, Frequency = 523.25, Type = SignalGeneratorType.Sin };
			ISampleProvider shortTone = gen.Take(TimeSpan.FromMilliseconds(550));
			var output = new WaveOutEvent { DeviceNumber = outputDeviceNumber, DesiredLatency = 80 };
			output.PlaybackStopped += (_, _) => output.Dispose();
			output.Init(shortTone);
			output.Play();
		}
		catch (Exception ex)
		{
			LogService.Warn("AudioTest", $"Test tone failed: {ex.Message}");
		}
	}

	private void OnWindowsSessionSwitch(object sender, SessionSwitchEventArgs e)
	{
		if (_disposed) return;
		if (e.Reason is SessionSwitchReason.RemoteDisconnect or SessionSwitchReason.ConsoleDisconnect) _sessionDisconnected = true;
		else if (e.Reason is SessionSwitchReason.RemoteConnect or SessionSwitchReason.ConsoleConnect) _sessionDisconnected = false;
		else return;

		LogService.Info("CloudPC", $"Windows session event: {e.Reason}");
		_localMonitor.SetSuspended(_sessionDisconnected);
	}

	/// <summary>
	/// After a failover, quietly tries to get back to the operator's sound card. The device is opened
	/// first and only then swapped in, so a failed attempt is not audible.
	/// </summary>
	private void TryRestoreConfiguredDevice()
	{
		bool lost = _isUsingHeadlessClock && _failedOver && !_sessionDisconnected;
		if (_disposed || !(lost || _usingSubstituteDevice) || DateTime.UtcNow < _nextRestoreUtc) return;
		if (System.Threading.Interlocked.Exchange(ref _restoreCheckRunning, 1) != 0) return;
		Task.Run(() =>
		{
			try
			{
				IReadOnlyList<AudioDeviceInfo> devices = GetOutputDevices();
				if (devices.Count <= 2) return; // only the two virtual entries: no sound card present
				int resolved = AudioDeviceResolver.Resolve(_outputDeviceNumber, _outputDeviceName, devices);
				if (_usingSubstituteDevice && !_isUsingHeadlessClock && resolved < 0) return;
				// Set first, so a device that opens but will not start counts as failing again.
				_restoredAtUtc = DateTime.UtcNow;
				if (SwapOutput(failoverReason: null, keepCurrentOnFailure: true) && !_isUsingHeadlessClock)
				{
					LogService.Info("AudioOutput", $"Sound device is back: {ActiveClockStatusText}");
				}
			}
			catch (Exception ex)
			{
				LogService.Warn("AudioOutput", $"Device restore attempt failed: {ex.Message}");
			}
			finally
			{
				System.Threading.Interlocked.Exchange(ref _restoreCheckRunning, 0);
			}
		});
	}

	private ManagedTrackStream CreateManagedTrackStream(LibraryItem item)
	{
		WaveStream reader = AudioFileProbeCore.CreateReader(item.FilePath);
		ISampleProvider stereo = AudioFileProbeCore.NormalizeToStereo44100(reader);
		if (item.Duration <= TimeSpan.Zero && reader.TotalTime > TimeSpan.Zero)
		{
			item.Duration = reader.TotalTime;
		}
		string effectiveCategory = ImagingPolicyService.ResolveEffectiveCategory(item, _latestSettings);
		TrackCueSnapshot cue = TrackCueSnapshot.FromLibraryItem(item, effectiveCategory);
		return new ManagedTrackStream(
			cue,
			stereo,
			ownerDisposable: reader,
			seekAction: pos =>
			{
				TimeSpan clamped = pos < TimeSpan.Zero ? TimeSpan.Zero : (pos > reader.TotalTime ? reader.TotalTime : pos);
				reader.CurrentTime = clamped;
			});
	}

	private void EnsureMasterOutputInitialized()
	{
		lock (_outputGate)
		{
			if (_masterOutput == null) SwapOutputLocked(failoverReason: null, keepCurrentOnFailure: false);
		}
	}

	/// <summary>
	/// Starts the output if it is not already running. Once started it keeps running (silence when
	/// idle) until the app closes or the device is changed.
	/// </summary>
	private void StartOutputLocked()
	{
		EnsureMasterOutputInitialized();
		if (_masterOutput!.PlaybackState == PlaybackState.Playing) return;
		try
		{
			_masterOutput.Play();
		}
		catch (Exception ex) when (_autoFallbackToHeadless && !_isUsingHeadlessClock)
		{
			LogService.Warn("AudioOutput", $"Sound device would not start ({ex.Message}); using the software clock.");
			SwapOutputLocked(failoverReason: ex.Message, keepCurrentOnFailure: false);
			_masterOutput!.Play();
		}
	}

	private bool SwapOutput(string? failoverReason, bool keepCurrentOnFailure = false)
	{
		lock (_outputGate)
		{
			if (_disposed) return false;
			bool wasRunning = _masterOutput?.PlaybackState == PlaybackState.Playing || _state == DeckPlaybackState.Playing;
			if (!SwapOutputLocked(failoverReason, keepCurrentOnFailure)) return false;
			if (wasRunning) StartOutputLocked();
			return true;
		}
	}

	/// <param name="failoverReason">Set to force the software clock because the device failed.</param>
	/// <param name="keepCurrentOnFailure">When the device cannot be opened, leave the running output alone.</param>
	private bool SwapOutputLocked(string? failoverReason, bool keepCurrentOnFailure)
	{
		bool headlessChosen = BroadcastIsIndependent || _outputDeviceNumber == AppVersionInfo.HeadlessCloudClockDeviceNumber;
		IWaveProvider tap = _outputFeed.CreateTap();
		IWavePlayer? replacement = null;
		bool substitute = false;

		if (!headlessChosen && failoverReason == null)
		{
			WaveOutEvent? hw = null;
			try
			{
				IReadOnlyList<AudioDeviceInfo> devices = GetOutputDevices();
				if (devices.Count <= 2) throw new InvalidOperationException("No Windows audio playback devices are available.");
				int device = AudioDeviceResolver.Resolve(_outputDeviceNumber, _outputDeviceName, devices);
				substitute = device < 0 && _outputDeviceName.Length > 0;
				hw = new WaveOutEvent { DesiredLatency = 90, NumberOfBuffers = 3, DeviceNumber = device };
				hw.Init(tap);
				replacement = hw;
			}
			catch (Exception ex)
			{
				try { hw?.Dispose(); } catch { }
				if (keepCurrentOnFailure) return false;
				if (!_autoFallbackToHeadless) throw;
				LogService.Warn("AudioOutput", $"Sound device unavailable ({ex.Message}); using the software clock.");
				failoverReason = ex.Message;
				substitute = false;
			}
		}

		if (replacement == null)
		{
			replacement = new HeadlessBroadcastClockPlayer();
			replacement.Init(tap);
		}

		IWavePlayer? old = _masterOutput;
		replacement.PlaybackStopped += HandleMasterPlaybackStopped;
		_masterOutput = replacement;
		_outputFeed.Activate(tap);
		_isUsingHeadlessClock = replacement is HeadlessBroadcastClockPlayer;
		_failedOver = _isUsingHeadlessClock && !headlessChosen;
		_usingSubstituteDevice = substitute;
		if (_failedOver)
		{
			// A device that opens but fails again soon would interrupt the program on every retry, so retry it less and less.
			bool failedAgain = DateTime.UtcNow - _restoredAtUtc < TimeSpan.FromMinutes(2);
			_restoreBackoff = failedAgain ? TimeSpan.FromTicks(Math.Min(_restoreBackoff.Ticks * 4, MaxRestoreBackoff.Ticks)) : MinRestoreBackoff;
			_nextRestoreUtc = _sessionDisconnected ? DateTime.MinValue : DateTime.UtcNow + _restoreBackoff;
		}
		RetireOutput(old);

		ReportOutputStatus();
		return true;
	}

	private void ReportOutputStatus() =>
		DispatchUi(() => OutputEngineStatusChanged?.Invoke(ActiveClockStatusText, _isUsingHeadlessClock));

	/// <summary>Closes a replaced output in the background, because closing a dead driver can block.</summary>
	private void RetireOutput(IWavePlayer? old)
	{
		if (old == null) return;
		old.PlaybackStopped -= HandleMasterPlaybackStopped;
		Task.Run(async () =>
		{
			try { old.Stop(); } catch { }
			await Task.Delay(300).ConfigureAwait(false); // let its playback thread leave the driver first
			try { old.Dispose(); } catch { }
		});
	}

	/// <summary>The output runs continuously, so any stop reported by the current device is a failure.</summary>
	private void HandleMasterPlaybackStopped(object? sender, StoppedEventArgs e)
	{
		// Leave the device's own callback thread before touching the output.
		Task.Run(async () =>
		{
			if (_disposed || !ReferenceEquals(sender, _masterOutput)) return;
			string reason = e.Exception?.Message ?? "Audio device was removed";

			// Avoid spinning if the replacement fails straight away as well.
			if (DateTime.UtcNow - _lastOutputFailureUtc < TimeSpan.FromSeconds(2)) await Task.Delay(1000).ConfigureAwait(false);
			_lastOutputFailureUtc = DateTime.UtcNow;

			lock (_outputGate)
			{
				if (_disposed || !ReferenceEquals(sender, _masterOutput)) return;
				if (_autoFallbackToHeadless || _isUsingHeadlessClock)
				{
					LogService.Warn("AudioOutput", $"Audio output stopped: {reason}. Continuing on the software clock.");
					SwapOutputLocked(failoverReason: reason, keepCurrentOnFailure: false);
					StartOutputLocked();
					return;
				}
				_state = DeckPlaybackState.Stopped;
				_masterOutput = null; // the next Play opens the device afresh
				RetireOutput(sender as IWavePlayer);
			}
			LogService.Error("AudioOutput", $"Audio output stopped: {reason}. Automatic fallback is turned off.");
			DispatchUi(() => PlaybackFailed?.Invoke(reason));
		});
	}

	/// <summary>Raised on the audio thread when the current track ended and nothing was preloaded.</summary>
	private void OnAutoMixQueueExhausted()
	{
		DispatchUi(() =>
		{
			// Something else may have been loaded while this was waiting for the UI thread.
			if (_disposed || _autoMix.CurrentTrack != null) return;
			_state = DeckPlaybackState.Stopped;
			PlaybackUpdated?.Invoke(_state, TimeSpan.Zero, TimeSpan.Zero);
			if (WantsPlayback) TrackEnded?.Invoke();
		});
	}

	private void OnAutoMixPreloadedTrackStarted(string filePath, TransitionPlan? plan)
	{
		DispatchUi(() =>
		{
			PreloadedTrackStarted?.Invoke(filePath, plan);
			PlaybackUpdated?.Invoke(_state, Position, Duration);
		});
	}

	private static void DispatchUi(Action action)
	{
		Dispatcher? dispatcher = Application.Current?.Dispatcher;
		if (dispatcher != null && !dispatcher.CheckAccess())
		{
			dispatcher.BeginInvoke(action);
		}
		else
		{
			action();
		}
	}

	public void Dispose()
	{
		_disposed = true;
		_uiTimer.Stop();
		_localMonitor.Dispose();
		_deviceTimer.Stop();
		if (OperatingSystem.IsWindows())
		{
			try { SystemEvents.SessionSwitch -= OnWindowsSessionSwitch; } catch { }
		}
		StopMicTalkOver();
		StopPfl();
		_mixerBus.ClearAllOverlays();
		_outputFeed.Deactivate();
		lock (_outputGate)
		{
			if (_masterOutput != null)
			{
				_masterOutput.PlaybackStopped -= HandleMasterPlaybackStopped;
				try { _masterOutput.Stop(); } catch { }
				try { _masterOutput.Dispose(); } catch { }
				_masterOutput = null;
			}
		}
		_autoMix.Reset();
	}
}
