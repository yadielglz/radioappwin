using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using NAudio.Wave;
using RadioApp.Audio;
using RadioApp.Data;
using RadioApp.Models;
using RadioApp.Services;
using Xunit;

namespace RadioApp.Tests;

public sealed class ReliabilityTests : IDisposable
{
	private readonly string _dir = Directory.CreateDirectory(Path.Combine(Path.GetTempPath(), "radioapp-rel-" + Guid.NewGuid().ToString("N"))).FullName;

	public void Dispose()
	{
		Microsoft.Data.Sqlite.SqliteConnection.ClearAllPools();
		try { Directory.Delete(_dir, true); } catch (IOException) { }
	}

	private sealed class ToneProvider : ISampleProvider
	{
		private readonly long _total;
		private readonly long _throwAt;
		private long _pos;
		public ManualResetEventSlim? BlockReads;
		public readonly ManualResetEventSlim Reading = new ManualResetEventSlim();
		public WaveFormat WaveFormat { get; } = WaveFormat.CreateIeeeFloatWaveFormat(44100, 2);

		public ToneProvider(double seconds, double throwAtSeconds = double.MaxValue)
		{
			_total = (long)(seconds * 44100) * 2;
			_throwAt = throwAtSeconds == double.MaxValue ? long.MaxValue : (long)(throwAtSeconds * 44100) * 2;
		}

		public int Read(float[] buffer, int offset, int count)
		{
			Reading.Set();
			BlockReads?.Wait(5000);
			if (_pos >= _throwAt) throw new InvalidDataException("bad frame");
			int n = (int)Math.Min(count, _total - _pos);
			Array.Fill(buffer, 0.25f, offset, Math.Max(0, n));
			_pos += Math.Max(0, n);
			return Math.Max(0, n);
		}
	}

	private sealed class Owner : IDisposable
	{
		public volatile bool Disposed;
		public void Dispose() => Disposed = true;
	}

	private static ManagedTrackStream Track(string path, ISampleProvider provider, double seconds, IDisposable? owner = null)
	{
		var item = new LibraryItem { FilePath = path, Title = path, Category = "Music", Duration = TimeSpan.FromSeconds(seconds) };
		return new ManagedTrackStream(TrackCueSnapshot.FromLibraryItem(item, "Music"), provider, owner);
	}

	private static int Pump(ISampleProvider source, double seconds)
	{
		var buf = new float[882];
		int total = 0;
		for (int i = 0; i < seconds * 100; i++) total += source.Read(buf, 0, buf.Length);
		return total;
	}

	// ---- audio engine ----

	[Fact]
	public void DecoderFailureMidTrack_MovesToNextTrack_InsteadOfKillingTheOutput()
	{
		var mix = new AutoMixSampleProvider();
		mix.SetCurrent(Track("bad.mp3", new ToneProvider(10, throwAtSeconds: 1), 10));
		mix.SetNext(Track("good.mp3", new ToneProvider(10), 10));
		string? started = null;
		mix.PreloadedTrackStarted += (p, _) => started = p;

		Pump(mix, 2);

		Assert.Equal("good.mp3", started);
		Assert.Equal("good.mp3", mix.CurrentTrack!.Cue.FilePath);
	}

	[Fact]
	public void DecoderFailureWithNothingQueued_ReportsEndOfTrackOnce()
	{
		var mix = new AutoMixSampleProvider();
		mix.SetCurrent(Track("bad.mp3", new ToneProvider(10, throwAtSeconds: 0.5), 10));
		int exhausted = 0;
		mix.TrackQueueExhausted += () => exhausted++;

		Pump(mix, 2);

		Assert.Equal(1, exhausted);
		Assert.Null(mix.CurrentTrack);
	}

	[Fact]
	public void ExplicitCrossfade_DoesNotClaimThePreloadedTrackStarted()
	{
		var mix = new AutoMixSampleProvider();
		mix.SetCurrent(Track("a.mp3", new ToneProvider(10), 10));
		mix.SetNext(Track("preloaded.mp3", new ToneProvider(10), 10));
		bool raised = false;
		mix.PreloadedTrackStarted += (_, _) => raised = true;

		Assert.True(mix.TriggerManualCrossfade(Track("picked.mp3", new ToneProvider(10), 10)));

		Assert.False(raised);
		Assert.Equal("picked.mp3", mix.CurrentTrack!.Cue.FilePath);
	}

	[Fact]
	public async Task ReplacingATrackWhileItIsBeingRead_KeepsTheNewTrack_AndClosesTheOldFileAfterTheRead()
	{
		var release = new ManualResetEventSlim();
		var slow = new ToneProvider(10) { BlockReads = release };
		var owner = new Owner();
		var mix = new AutoMixSampleProvider();
		mix.SetCurrent(Track("old.mp3", slow, 10, owner));

		Task reader = Task.Run(() => mix.Read(new float[882], 0, 882));
		Assert.True(slow.Reading.Wait(3000));

		var swap = Task.Run(() => mix.SetCurrent(Track("new.mp3", new ToneProvider(10), 10)));
		await swap.WaitAsync(TimeSpan.FromSeconds(1)); // must not wait for a stuck read
		Assert.False(owner.Disposed);

		release.Set();
		await reader.WaitAsync(TimeSpan.FromSeconds(3));
		Assert.True(SpinWait.SpinUntil(() => owner.Disposed, 2000));
		Assert.Equal("new.mp3", mix.CurrentTrack!.Cue.FilePath);
	}

	[Fact]
	public void ContinuousBus_KeepsRunningWhilePaused_AndCartsDoNotRestartTheProgram()
	{
		var program = new ToneProvider(10);
		var bus = new BroadcastMixerBus(program) { ContinuousOutput = true, ProgramActive = false };
		var buf = new float[882];

		Assert.Equal(882, bus.Read(buf, 0, 882));
		Assert.All(buf, s => Assert.Equal(0f, s));

		bus.AddOverlay(new OverlayChannel("cart:0", new ToneProvider(1), 1f, false, 0));
		Assert.Equal(882, bus.Read(buf, 0, 882));
		Assert.Equal(0.25f, buf[0], 3);
		Assert.False(program.Reading.IsSet, "The paused program deck must not be read.");
	}

	[Fact]
	public void BrokenOverlay_IsDropped_AndProgramContinues()
	{
		var bus = new BroadcastMixerBus(new ToneProvider(10)) { ContinuousOutput = true };
		bus.AddOverlay(new OverlayChannel("cart:0", new ToneProvider(5, throwAtSeconds: 0), 1f, false, 0));
		var buf = new float[882];
		Assert.Equal(882, bus.Read(buf, 0, 882));
		Assert.False(bus.HasActiveOverlays);
		Assert.True(buf[800] > 0.2f);
	}

	[Fact]
	public void ResetSilenceCounter_ClearsPublishedTelemetryImmediately()
	{
		var dsp = new MasterDspProcessor(new BroadcastMixerBus(new ToneProvider(0)) { ContinuousOutput = true });
		Pump(dsp, 1);
		Assert.True(dsp.LatestTelemetry.ConsecutiveSilenceSeconds > 0.9);
		Assert.Equal(44100, dsp.TotalFramesRendered);
		dsp.ResetSilenceCounter();
		Assert.Equal(0, dsp.LatestTelemetry.ConsecutiveSilenceSeconds);
	}

	// ---- dead-air decisions ----

	private static DeadAirAction Run(DeadAirMonitor m, int seconds, Func<int, DeadAirSample> sample, out int at)
	{
		for (at = 1; at <= seconds; at++)
		{
			DeadAirAction a = m.Tick(sample(at));
			if (a != DeadAirAction.None) return a;
		}
		return DeadAirAction.None;
	}

	private static DeadAirSample Playing(int t, double silence = 0, bool posMoves = true, bool framesMove = true) =>
		new DeadAirSample(true, true, true, TimeSpan.FromSeconds(posMoves ? t : 1), silence, framesMove ? t * 44100L : 5, 6);

	[Fact]
	public void Watchdog_StartsNext_WhenDeckDiedButOperatorWantsPlayback()
	{
		var a = Run(new DeadAirMonitor(), 60, _ => new DeadAirSample(true, true, false, TimeSpan.Zero, 0, 0, 6), out int at);
		Assert.Equal(DeadAirAction.StartNext, a);
		Assert.Equal(6, at);
	}

	[Fact]
	public void Watchdog_LeavesADeliberateStopAlone() =>
		Assert.Equal(DeadAirAction.None, Run(new DeadAirMonitor(), 600, _ => new DeadAirSample(true, false, false, TimeSpan.Zero, 900, 0, 6), out _));

	[Fact]
	public void Watchdog_IgnoresHealthyPlayback() =>
		Assert.Equal(DeadAirAction.None, Run(new DeadAirMonitor(), 600, t => Playing(t), out _));

	[Fact]
	public void Watchdog_SkipsSilentTrack() =>
		Assert.Equal(DeadAirAction.SkipTrack, Run(new DeadAirMonitor(), 60, t => Playing(t, silence: t), out _));

	[Fact]
	public void Watchdog_SkipsFrozenTrack() =>
		Assert.Equal(DeadAirAction.SkipTrack, Run(new DeadAirMonitor(), 60, t => Playing(t, posMoves: false), out _));

	[Fact]
	public void Watchdog_ReopensStalledDevice_ThenFallsBackToTheSoftwareClock()
	{
		var m = new DeadAirMonitor();
		Assert.Equal(DeadAirAction.RestartOutput, Run(m, 60, t => Playing(t, posMoves: false, framesMove: false), out _));
		Assert.Equal(DeadAirAction.ForceHeadless, Run(m, 60, t => Playing(t, posMoves: false, framesMove: false), out _));
	}

	// ---- devices ----

	[Theory]
	[InlineData(1, "USB Mixer", 2)]   // renumbered after a replug
	[InlineData(2, "USB Mixer", 2)]
	[InlineData(1, "Gone Card", -1)]  // chosen card missing: Windows default, not whichever card took its number
	[InlineData(1, "", 1)]            // settings from older versions have no name
	[InlineData(9, "", -1)]
	[InlineData(-2, "", -2)]          // software clock
	public void AudioDevice_IsMatchedByName(int saved, string name, int expected)
	{
		var devices = new List<AudioDeviceInfo>
		{
			new AudioDeviceInfo { DeviceNumber = -1, Name = "Default" },
			new AudioDeviceInfo { DeviceNumber = -2, Name = "Clock" },
			new AudioDeviceInfo { DeviceNumber = 0, Name = "Speakers" },
			new AudioDeviceInfo { DeviceNumber = 1, Name = "HDMI" },
			new AudioDeviceInfo { DeviceNumber = 2, Name = "USB Mixer" }
		};
		Assert.Equal(expected, AudioDeviceResolver.Resolve(saved, name, devices));
	}

	// ---- library & database ----

	[Fact]
	public void FolderScan_TellsUnreachableApartFromEmpty()
	{
		string empty = Directory.CreateDirectory(Path.Combine(_dir, "empty")).FullName;
		Assert.True(AudioFolderScanner.TryScan(empty, out var none, out _));
		Assert.Empty(none);
		Assert.False(AudioFolderScanner.TryScan(Path.Combine(_dir, "nope"), out _, out string error));
		Assert.NotEmpty(error);

		File.WriteAllText(Path.Combine(empty, "a.MP3"), "x");
		File.WriteAllText(Path.Combine(empty, "notes.txt"), "x");
		Assert.True(AudioFolderScanner.TryScan(empty, out var one, out _));
		Assert.Single(one);
	}

	private string NewDatabase(string title)
	{
		string db = Path.Combine(_dir, "radioapp.db");
		using RadioLibraryContext ctx = new RadioDbContextFactory(db).CreateContext();
		ctx.LibraryItems.Add(new LibraryItem { FilePath = "a.mp3", Title = title });
		ctx.SaveChanges();
		return db;
	}

	[Fact]
	public void DamagedDatabase_IsRestoredFromNewestGoodBackup()
	{
		string db = NewDatabase("Keep me");
		string backups = Path.Combine(_dir, "backups");
		Assert.Null(DatabaseGuard.EnsureHealthy(db, backups));
		Assert.True(DatabaseGuard.BackupDaily(db, backups));
		Assert.False(DatabaseGuard.BackupDaily(db, backups));

		Microsoft.Data.Sqlite.SqliteConnection.ClearAllPools();
		File.WriteAllText(db, new string('x', 9000));
		string broken = Path.Combine(backups, "newer-but-broken.db");
		File.WriteAllText(broken, new string('y', 9000));
		File.SetLastWriteTimeUtc(broken, DateTime.UtcNow.AddMinutes(5));

		Assert.Contains("restored", DatabaseGuard.EnsureHealthy(db, backups));
		using RadioLibraryContext ctx = new RadioDbContextFactory(db).CreateContext();
		Assert.Equal("Keep me", ctx.LibraryItems.Single().Title);
		Assert.NotEmpty(Directory.GetFiles(_dir, "radioapp.db.damaged-*"));
	}

	[Fact]
	public void DailyBackups_ArePruned_ButManualOnesAreKept()
	{
		string db = NewDatabase("x");
		string backups = Directory.CreateDirectory(Path.Combine(_dir, "b")).FullName;
		for (int d = 10; d < 20; d++) File.WriteAllText(Path.Combine(backups, $"auto-202001{d}.db"), "old");
		File.WriteAllText(Path.Combine(backups, "radioapp-20200101-000000.db"), "manual");
		DatabaseGuard.BackupDaily(db, backups, keep: 3);
		Assert.Equal(3, Directory.GetFiles(backups, "auto-*.db").Length);
		Assert.True(File.Exists(Path.Combine(backups, "radioapp-20200101-000000.db")));
	}

	[Fact]
	public void PlayLog_WritesSpreadsheetSafeRows()
	{
		var log = new PlayLogService(Path.Combine(_dir, "logs"));
		var item = new LibraryItem { Title = "Canción, \"Vol 1\"", Artist = "=SUM(A1)", FilePath = "c.mp3", Category = "Music", Duration = TimeSpan.FromSeconds(200) };
		log.Record(item, "Deck", new DateTime(2026, 12, 24, 8, 5, 0));
		log.Record(item, "Deck", new DateTime(2026, 12, 24, 8, 9, 0));
		string[] lines = File.ReadAllLines(Path.Combine(_dir, "logs", "playlog-2026-12-24.csv"));
		Assert.Equal(3, lines.Length);
		Assert.Equal("2026-12-24 08:05:00,'=SUM(A1),\"Canción, \"\"Vol 1\"\"\",,Music,200,Deck,c.mp3", lines[1]);
	}

	[Theory]
	[InlineData(500, 500, true)]
	[InlineData(500, 260, true)]
	[InlineData(500, 40, false)]
	[InlineData(6, 6, false)]
	public void LibrarySync_KeepsTracksWhenMostVanishAtOnce(int tracked, int missing, bool keep) =>
		Assert.Equal(keep, LibrarySyncPolicy.LooksLikeStorageFailure(tracked, missing));

	// ---- output switching ----

	private sealed class CountingSource : IWaveProvider
	{
		public readonly ManualResetEventSlim Entered = new ManualResetEventSlim();
		public ManualResetEventSlim? Block;
		public WaveFormat WaveFormat { get; } = new WaveFormat(44100, 16, 2);
		public int Read(byte[] buffer, int offset, int count)
		{
			Entered.Set();
			Block?.Wait(5000);
			Array.Fill(buffer, (byte)7, offset, count);
			return count;
		}
	}

	[Fact]
	public void OutputFeed_OnlyTheActiveDeviceGetsAudio()
	{
		var feed = new SwitchableOutputFeed(new CountingSource());
		IWaveProvider a = feed.CreateTap(), b = feed.CreateTap();
		var buf = new byte[100];
		feed.Activate(a);
		Assert.Equal(100, a.Read(buf, 0, 100));
		Assert.Equal(0, b.Read(buf, 0, 100));
		feed.Activate(b);
		Assert.Equal(0, a.Read(buf, 0, 100));
		Assert.Equal(100, b.Read(buf, 0, 100));
	}

	[Fact]
	public async Task OutputFeed_GivesSilenceWhileTheChainIsBlocked()
	{
		var source = new CountingSource { Block = new ManualResetEventSlim() };
		var feed = new SwitchableOutputFeed(source, waitMs: 20);
		IWaveProvider old = feed.CreateTap(), replacement = feed.CreateTap();
		feed.Activate(old);
		Task stuck = Task.Run(() => old.Read(new byte[100], 0, 100));
		Assert.True(source.Entered.Wait(3000));

		feed.Activate(replacement);
		var buf = new byte[100];
		Array.Fill(buf, (byte)9);
		Assert.Equal(100, replacement.Read(buf, 0, 100));
		Assert.All(buf, x => Assert.Equal(0, x));

		source.Block.Set();
		await stuck.WaitAsync(TimeSpan.FromSeconds(3));
		Assert.Equal(100, replacement.Read(buf, 0, 100));
		Assert.Equal(7, buf[0]);
	}

	// ---- listening copy ----

	private static readonly WaveFormat Pcm = new WaveFormat(44100, 16, 2);

	[Fact]
	public void MonitorBuffer_PassesAudioThrough_ThenSilenceWhenDry()
	{
		var m = new MonitorBuffer(Pcm, targetMs: 100);
		byte[] audio = Enumerable.Range(0, 20000).Select(i => (byte)(i % 251 + 1)).ToArray();
		var got = new byte[20000];
		Assert.Equal(1000, m.Read(got, 0, 1000));
		Assert.All(got.Take(1000), b => Assert.Equal(0, b));
		m.Write(audio, 0, audio.Length);
		Assert.Equal(got.Length, m.Read(got, 0, got.Length));
		Assert.Equal(audio, got);
		Assert.Equal(1000, m.Read(got, 0, 1000));
		Assert.All(got.Take(1000), b => Assert.Equal(0, b));
	}

	[Fact]
	public void MonitorBuffer_WithAStuckDevice_NeverBlocksOrGrows_AndKeepsFrames()
	{
		var m = new MonitorBuffer(Pcm, targetMs: 100);
		var block = new byte[3528];
		for (int i = 0; i < 1000; i++)
		{
			for (int f = 0; f < block.Length; f += 4) { block[f] = 1; block[f + 1] = 2; block[f + 2] = 3; block[f + 3] = 4; }
			m.Write(block, 0, block.Length);
		}
		var got = new byte[4000];
		m.Read(got, 0, got.Length);
		for (int f = 0; f < got.Length; f += 4) Assert.Equal(new byte[] { 1, 2, 3, 4 }, got[f..(f + 4)]);
	}

	// ---- unattended running ----

	private static List<LibraryItem> Songs(int count) => Enumerable.Range(1, count)
		.Select(i => new LibraryItem { Id = i, Title = $"Song {i}", Artist = $"Artist {i}", Category = "Music", FileExistsCached = true, Duration = TimeSpan.FromMinutes(3) })
		.ToList();

	[Theory]
	[InlineData(2)]
	[InlineData(5)]
	[InlineData(20)]
	public void AutoDj_NeverQueuesTheSameSongBackToBack_WhenTheQueueIsDeeperThanTheRotation(int songs)
	{
		var rotation = new RotationService();
		List<LibraryItem> library = Songs(songs);
		var queue = new List<LibraryItem>();
		for (int i = 0; i < 60; i++) queue.Add(rotation.PickNextTrack(library, new AppSettings(), currentlyQueued: queue)!);
		for (int i = 1; i < queue.Count; i++) Assert.NotEqual(queue[i - 1].Id, queue[i].Id);
		Assert.Equal(songs, queue.Select(q => q.Id).Distinct().Count());
	}

	[Fact]
	public void AdjacentAutomaticSweepers_AreReducedToOne_AnywhereInTheQueue()
	{
		var song = (false, false);
		var auto = (true, true);
		var byHand = (true, false);
		Assert.Equal(new[] { 4, 3 }, ImagingPolicyService.FindAdjacentAutoSweepers(false, new[] { song, song, auto, auto, auto, song, auto }));
		Assert.Equal(new[] { 0 }, ImagingPolicyService.FindAdjacentAutoSweepers(true, new[] { auto, song, auto }));
		Assert.Empty(ImagingPolicyService.FindAdjacentAutoSweepers(true, new[] { byHand, song, auto }));
	}

	[Fact]
	public void AutoDj_RestsAFileThatWouldNotLoad_ButStillTriesWhenNothingElseIsLeft()
	{
		var rotation = new RotationService();
		List<LibraryItem> library = Songs(4);
		library[0].RetryAfterUtc = DateTime.UtcNow.AddMinutes(10);
		var queue = new List<LibraryItem>();
		for (int i = 0; i < 20; i++) queue.Add(rotation.PickNextTrack(library, new AppSettings(), currentlyQueued: queue)!);
		Assert.DoesNotContain(queue, q => q.Id == 1);
		foreach (LibraryItem s in library) s.RetryAfterUtc = DateTime.UtcNow.AddMinutes(10);
		Assert.NotNull(rotation.PickNextTrack(library, new AppSettings()));
	}

	[Fact]
	public void MediaReachability_GivesUpOnADeadDrive_AndDoesNotAskAgainStraightAway()
	{
		int probes = 0;
		var hang = new ManualResetEventSlim();
		var media = new MediaReachability(_ => { Interlocked.Increment(ref probes); hang.Wait(5000); return true; },
			TimeSpan.FromMilliseconds(100), TimeSpan.FromMilliseconds(400));
		Assert.False(media.IsReachable("/music/a.mp3"));
		Assert.False(media.IsReachable("/music/b.mp3"));
		Assert.Equal(1, probes);
		hang.Set();
		Thread.Sleep(450);
		Assert.True(media.IsReachable("/music/b.mp3"));
	}

	[Fact]
	public void MediaReachability_ChecksRealFiles()
	{
		string f = Path.Combine(_dir, "x.mp3");
		Assert.False(new MediaReachability().IsReachable(f));
		File.WriteAllText(f, "data");
		Assert.True(new MediaReachability().IsReachable(f));
		Assert.False(new MediaReachability().IsReachable(""));
	}

	[Fact]
	public void RestartPolicy_IsQuickAtFirst_ThenBacksOff_ThenForgets()
	{
		var p = new RestartPolicy();
		DateTime t = DateTime.UtcNow;
		for (int i = 0; i < 3; i++) Assert.Equal(2, p.NextDelay(t).TotalSeconds);
		for (int i = 0; i < 3; i++) Assert.Equal(30, p.NextDelay(t).TotalSeconds);
		Assert.Equal(300, p.NextDelay(t).TotalSeconds);
		Assert.Equal(2, p.NextDelay(t.AddHours(1)).TotalSeconds);
	}

	[Fact]
	public void StationSession_RoundTrips_AndSurvivesGarbage()
	{
		string f = Path.Combine(_dir, "session.json");
		Assert.Equal(new StationSession(false, false), StationSession.Load(f));
		new StationSession(true, true).Save(f);
		Assert.Equal(new StationSession(true, true), StationSession.Load(f));
		File.WriteAllText(f, "{oops");
		Assert.Equal(new StationSession(false, false), StationSession.Load(f));
	}

	// ---- streaming, against a local fake server ----

	private static async Task<string> FakeServer(TcpListener listener, string reply, Func<TcpClient, Task>? then = null)
	{
		using TcpClient c = await listener.AcceptTcpClientAsync();
		var buf = new byte[4096];
		int n = await c.GetStream().ReadAsync(buf);
		await c.GetStream().WriteAsync(Encoding.ASCII.GetBytes(reply));
		if (then != null) await then(c);
		return Encoding.UTF8.GetString(buf, 0, n);
	}

	private static (TcpListener, StreamConfig) Listen()
	{
		var l = new TcpListener(IPAddress.Loopback, 0);
		l.Start();
		return (l, new StreamConfig { Host = "127.0.0.1", Port = ((IPEndPoint)l.LocalEndpoint).Port, Mount = "radio", Password = "pw", StationName = "Radio Ñandú" });
	}

	[Theory]
	[InlineData("HTTP/1.0 200 OK\r\n\r\n", true)]
	[InlineData("HTTP/1.0 401 Unauthorized\r\n\r\n", false)]
	public async Task ConnectionTest_ActuallyChecksTheLogin(string reply, bool ok)
	{
		var (listener, cfg) = Listen();
		Task<string> server = FakeServer(listener, reply);
		var result = await StreamingService.TestConnectionAsync(cfg);
		Assert.Equal(ok, result.Ok);
		Assert.Contains("Ice-Name: Radio Ñandú", await server);
		listener.Stop();
	}

	[Fact]
	public void SettingsWrittenByOlderVersions_StillLoad()
	{
		string path = Path.Combine(_dir, "settings.json");
		File.WriteAllText(path, "{\"OutputDeviceNumber\":3,\"TransitionMode\":4,\"SettingsSchemaVersion\":3}");
		AppSettings s = new AppSettingsService(path).Load();
		Assert.Equal(3, s.OutputDeviceNumber);
		Assert.Equal(string.Empty, s.OutputDeviceName);
		Assert.True(s.PlayLogEnabled);
	}
}
