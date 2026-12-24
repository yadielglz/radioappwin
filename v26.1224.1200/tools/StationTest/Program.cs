using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Automation;
using System.Windows.Forms;
using NAudio.Lame;
using NAudio.Wave;
using RadioApp.Data;
using RadioApp.Models;
using RadioApp.Services;

namespace StationTest;

/// <summary>
/// Runs the published RadioApp.exe as an unattended station in a throwaway data folder, breaks things
/// around it, and checks from the outside (play log, received stream, library) that it recovers.
/// Usage: StationTest RadioApp.exe outputFolder [soakMinutes]
/// </summary>
public static class Program
{
	private const int Port = 18473;
	internal static string _data = "", _music = "", _drive = "", _out = "";
	internal static readonly List<string> Failures = new List<string>();
	private static readonly Stopwatch Clock = Stopwatch.StartNew();
	internal static readonly FakeIcecast Server = new FakeIcecast(Port);

	[STAThread]
	public static int Main(string[] args)
	{
		if (args[0] == "rdp") return RdpTest.Run(args[1..]);
		string exe = Path.GetFullPath(args[0]);
		_out = Directory.CreateDirectory(args[1]).FullName;
		double soakMinutes = args.Length > 2 ? double.Parse(args[2]) : 5;

		string work = Path.GetFullPath(Directory.CreateTempSubdirectory("radioapp-station-").FullName);
		_data = Directory.CreateDirectory(Path.Combine(work, "data")).FullName;
		// A junction stands in for a network drive: it can be taken away while files on it are open.
		_drive = Directory.CreateDirectory(Path.Combine(work, "drive")).FullName;
		_music = Path.Combine(work, "music");
		ConnectDrive();
		string extras = Directory.CreateDirectory(Path.Combine(work, "extras")).FullName;
		Environment.SetEnvironmentVariable("RADIOAPP_DATA_DIR", _data);
		Environment.SetEnvironmentVariable("RADIOAPP_HANG_SECONDS", "15");

		try
		{
			Prepare(extras);
			Server.Up();
			Process.Start(exe).Dispose();
			Scenarios(exe, soakMinutes);
		}
		catch (Exception ex)
		{
			Failures.Add("Test stopped: " + ex);
		}
		finally
		{
			if (Failures.Count > 0) TryShot("at-failure");
			foreach (Process p in OurProcesses(exe)) { try { p.Kill(); } catch (Exception) { } }
			Thread.Sleep(1000);
			CopyEvidence();
		}

		Say(Failures.Count == 0 ? "ALL CHECKS PASSED" : $"{Failures.Count} CHECK(S) FAILED");
		foreach (string f in Failures) Say("FAILED: " + f);
		return Failures.Count == 0 ? 0 : 1;
	}

	private static void Scenarios(string exe, double soakMinutes)
	{
		Section("The silence detector itself");
		string gapFile = Path.Combine(_out, "detector-check.wav");
		using (var w = new WaveFileWriter(gapFile, new WaveFormat(44100, 16, 2)))
		{
			for (int i = 0; i < 44100 * 9; i++)
			{
				short v = i / 44100 is >= 3 and < 5 ? (short)0 : (short)(9000 * Math.Sin(i * 0.05));
				w.WriteSample(v / 32768f);
				w.WriteSample(v / 32768f);
			}
		}
		Expect("a 2 s gap is found", Math.Abs(StreamAudit.Measure(gapFile).LongestSilenceSeconds - 2) < 0.25);
		File.Delete(gapFile);

		Section("Start with an empty library, no sound card and a fresh install");
		Check("stream connects", 60, () => Server.SourceConnections >= 1);
		Check("three songs air without help", 120, () => Plays().Count(IsSong) >= 3);
		Check("song title reaches the stream", 20, () => Server.LastTitle.Length > 0);
		Shot("1-console");

		Section("Operator controls");
		Keys("{F1}");
		Check("cart F1 airs", 10, () => Plays().Any(p => p.Category == "Cart"));
		int before = Songs();
		Keys("^{RIGHT}");
		Check("skip to next song", 6, () => Songs() > before);
		Keys(" ");
		Thread.Sleep(2000);
		before = Songs();
		Thread.Sleep(20000);
		Expect("the watchdog leaves a paused station alone", Songs() == before);
		Keys(" ");
		Check("play resumes", 40, () => Songs() > before);
		foreach (var (key, name) in new[] { ("^2", "2-library"), ("^3", "3-schedule"), ("^4", "4-settings") })
		{
			Keys(key);
			Thread.Sleep(1500);
			Shot(name);
		}
		Expect("every settings page opens", VisitSettingsPages() >= 8);
		Keys("^1");

		Section("Schedule");
		Check("scheduled announcement airs", 150, () => Plays().Any(p => p.File.EndsWith("announcement.wav")));

		Section("Stream server goes away for 15 seconds");
		int connections = Server.SourceConnections;
		Server.Down();
		Thread.Sleep(15000);
		Server.Up();
		Check("stream reconnects by itself", 60, () => Server.SourceConnections > connections);
		long bytes = Server.Bytes;
		Check("audio flows again", 15, () => Server.Bytes > bytes + 50000);

		Section("Several songs are damaged or deleted while on air");
		string[] files = Directory.GetFiles(_music).OrderBy(f => f).ToArray();
		var damaged = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
		foreach (string f in files.Take(8))
		{
			try
			{
				if (damaged.Count % 2 == 0) File.WriteAllBytes(f, new byte[4000]); else File.Delete(f);
				damaged.Add(f);
			}
			catch (IOException) { } // on air right now
		}
		int mark = Plays().Count;
		Server.StartRecording(Path.Combine(_out, "stream-damaged-files.mp3"));
		before = Songs();
		Check("six more songs air", 150, () => Songs() >= before + 6);
		Expect("no damaged file is logged as played", !Plays().Skip(mark + 1).Any(p => damaged.Contains(p.File)));
		AuditStream("stream-damaged-files.mp3", 3.0);

		CheckRotation("so far", Plays());

		Section("Music drive disappears for 45 seconds");
		int library = LibraryCount();
		int emergencyBefore = Plays().Count(p => p.File.Contains("emergency"));
		Server.StartRecording(Path.Combine(_out, "stream-drive-gone.mp3"));
		Directory.Delete(_music); // removes the junction only
		Thread.Sleep(45000);
		Expect("the emergency playset takes over", Plays().Count(p => p.File.Contains("emergency")) > emergencyBefore);
		Expect($"library keeps its {library} songs", LibraryCount() == library);
		before = Songs();
		ConnectDrive();
		Check("music resumes when the drive is back", 120, () => Songs() > before);
		AuditStream("stream-drive-gone.mp3", 3.0);

		Section("App crashes");
		connections = Server.SourceConnections;
		before = Songs();
		App(exe).Kill();
		Check("app is running again", 30, () => TryApp(exe) != null);
		Check("back on air without help", 60, () => Songs() > before && Server.SourceConnections > connections);

		Section("App freezes");
		Thread.Sleep(20000); // let the restarted app settle
		connections = Server.SourceConnections;
		before = Songs();
		Process frozen = App(exe);
		int frozenId = frozen.Id;
		NtSuspendProcess(frozen.Handle);
		Check("frozen app is replaced", 60, () => TryApp(exe) is Process p && p.Id != frozenId);
		Check("back on air without help", 60, () => Songs() > before && Server.SourceConnections > connections);

		Section($"Unattended for {soakMinutes:0} minutes");
		Thread.Sleep(5000);
		connections = Server.SourceConnections;
		Process app = App(exe);
		int appId = app.Id;
		Server.StartRecording(Path.Combine(_out, "stream-soak.mp3"));
		var soak = Stopwatch.StartNew();
		mark = Plays().Count;
		long startMemory = 0, lastMemory = 0;
		TimeSpan nextReport = TimeSpan.Zero;
		while (soak.Elapsed.TotalMinutes < soakMinutes)
		{
			Thread.Sleep(1000);
			app.Refresh();
			if (app.HasExited) { Failures.Add($"App stopped during the soak after {soak.Elapsed}"); break; }
			if (soak.Elapsed < nextReport) continue;
			nextReport += TimeSpan.FromMinutes(Math.Max(1, soakMinutes / 24));
			lastMemory = app.PrivateMemorySize64 / 1048576;
			if (startMemory == 0 && soak.Elapsed.TotalMinutes >= Math.Min(10, soakMinutes / 3)) startMemory = lastMemory;
			Say($"  {soak.Elapsed:hh\\:mm}: {Plays().Count - mark} plays, {lastMemory} MB, {app.HandleCount} handles, {app.Threads.Count} threads, cpu {app.TotalProcessorTime.TotalSeconds:0} s");
		}
		TimeSpan ran = soak.Elapsed;
		Server.StopRecording();
		Shot("5-after-soak");
		List<Play> soakPlays = Plays().Skip(mark).ToList();
		Expect("no restart and no stream drop", TryApp(exe)?.Id == appId && Server.SourceConnections == connections);
		Expect($"memory stays flat ({startMemory} to {lastMemory} MB)", lastMemory < startMemory + 80);
		CheckRotation("during the soak", soakPlays);
		AuditResult audit = AuditStream("stream-soak.mp3", 3.0);
		Expect($"stream has all {ran:hh\\:mm\\:ss} of audio ({audit.Length:hh\\:mm\\:ss})", Math.Abs((audit.Length - ran).TotalSeconds) < 5 + ran.TotalSeconds * 0.01);
		Expect($"sweepers air ({soakPlays.Count(p => p.File.Contains("sweeper"))})", Plays().Any(p => p.File.Contains("sweeper")));

		var ids = Plays().Where(p => p.File.Contains("station-id")).ToList();
		foreach (var hour in ids.GroupBy(p => p.At.AddMinutes(5).ToString("HH"))) Say($"  station IDs around {hour.Key}:00 = {hour.Count()}");
		Expect("never more than one station ID per hour", ids.GroupBy(p => p.At.AddMinutes(5).ToString("MMdd-HH")).All(g => g.Count() == 1));
		int hoursCrossed = (int)((DateTime.Now.Date.AddHours(DateTime.Now.Hour) - (DateTime.Now - ran).Date.AddHours((DateTime.Now - ran).Hour)).TotalHours);
		if (hoursCrossed > 0 && DateTime.Now.Minute > 6)
		{
			Expect($"a station ID aired at each of {hoursCrossed} hour change(s)", soakPlays.Count(p => p.File.Contains("station-id")) >= hoursCrossed);
		}

		Section("Clean exit");
		app.CloseMainWindow();
		Check("app and its guard both exit", 40, () => !OurProcesses(exe).Any());
		Expect("library database is intact", DatabaseGuard.IsHealthy(Path.Combine(_data, "radioapp.db")));
		Expect("a library backup exists", Directory.Exists(Path.Combine(_data, "backups")) && Directory.GetFiles(Path.Combine(_data, "backups"), "auto-*.db").Length > 0);
		string[] fatal = LogLines().Where(l => l.Contains("[Fatal]")).ToArray();
		Expect($"no unhandled errors in the log ({fatal.Length})", fatal.Length == 0);
	}

	// ---- set-up ----

	internal static void Prepare(string extras)
	{
		string[] names = { "Canción de Año Nuevo", "Señal", "Über Alles Gut", "Plain Song" };
		for (int i = 1; i <= 24; i++)
		{
			string name = $"Artist {i:00} - {names[i % names.Length]} {i:00}";
			Tone(Path.Combine(_music, name + (i % 2 == 0 ? ".mp3" : ".wav")), 180 + 25 * i, 11 + i % 4);
		}
		string sweepers = Directory.CreateDirectory(Path.Combine(extras, "sweepers")).FullName;
		string ids = Directory.CreateDirectory(Path.Combine(extras, "ids")).FullName;
		for (int i = 1; i <= 3; i++) Tone(Path.Combine(sweepers, $"sweeper {i}.wav"), 900 + 50 * i, 2.5);
		for (int i = 1; i <= 2; i++) Tone(Path.Combine(ids, $"station-id {i}.wav"), 1300 + 50 * i, 3);
		string emergency = Directory.CreateDirectory(Path.Combine(extras, "emergency")).FullName;
		string cart = Path.Combine(extras, "cart.wav");
		Tone(cart, 1500, 2);
		string announcement = Path.Combine(extras, "announcement.wav");
		Tone(announcement, 1700, 4);

		var settings = new AppSettings
		{
			OutputDeviceNumber = -1, AutoStartPlaybackOnStartup = true, AutoConnectStreamOnStartup = true, AutoDjEnabled = true,
			WatchedLibraryFolders = new List<string> { _music }, StreamHost = "127.0.0.1", StreamPort = Port, StreamPassword = "test",
			AutoCheckForUpdatesOnStartup = false, CloseToTray = false, SettingsSchemaVersion = 3,
			SweepersEnabled = true, SweeperFolder = sweepers, SweeperMinSongs = 2, SweeperMaxSongs = 3, SweeperMinCooldownMinutes = 0,
			RadioIdsEnabled = true, RadioIdFolder = ids, CartPads = CartPadConfig.CreateDefaults()
		};
		settings.CartPads[0].FilePath = cart;
		var store = new AppSettingsService(Path.Combine(_data, "settings.json"));

		using RadioLibraryContext db = new RadioDbContextFactory(Path.Combine(_data, "radioapp.db")).CreateContext();
		db.ScheduleItems.Add(new ScheduleItem
		{
			Title = "Announcement", EventType = ScheduleEventType.VoiceTrack, FilePath = announcement, Enabled = true,
			ScheduledAt = DateTime.Now.AddMinutes(2), ToleranceAfterMinutes = 3
		});
		var playset = new Playset { Name = "Emergency (local disk)" };
		for (int i = 1; i <= 3; i++)
		{
			string file = Path.Combine(emergency, $"emergency {i}.wav");
			Tone(file, 2100 + 100 * i, 12);
			var item = new LibraryItem { FilePath = file, Title = $"Emergency {i}", Artist = $"Backup {i}", Category = "Emergency", Duration = TimeSpan.FromSeconds(12), DateAdded = DateTime.UtcNow };
			playset.Entries.Add(new PlaysetEntry { LibraryItem = item, SortOrder = i });
		}
		db.Playsets.Add(playset);
		db.SaveChanges();
		settings.EmergencyFallbackPlaysetId = playset.Id;
		store.Save(settings);
		Say($"prepared {Directory.GetFiles(_music).Length} songs in {_music}");
	}

	private static void Tone(string path, double hz, double seconds)
	{
		var format = new WaveFormat(44100, 16, 2);
		byte[] pcm = new byte[(int)(44100 * seconds) * 4];
		for (int i = 0; i < pcm.Length / 4; i++)
		{
			short v = (short)(9000 * Math.Sin(2 * Math.PI * hz * i / 44100));
			pcm[i * 4] = pcm[i * 4 + 2] = (byte)v;
			pcm[i * 4 + 1] = pcm[i * 4 + 3] = (byte)(v >> 8);
		}
		using Stream w = path.EndsWith(".mp3") ? new LameMP3FileWriter(path, format, 128) : new WaveFileWriter(path, format);
		w.Write(pcm, 0, pcm.Length);
	}

	// ---- what the outside world can see ----

	internal sealed record Play(DateTime At, string Category, string How, string File);

	private static bool IsSong(Play p) => p.File.StartsWith(_music, StringComparison.OrdinalIgnoreCase);
	internal static int Songs() => Plays().Count(IsSong);

	internal static List<Play> Plays()
	{
		string dir = Path.Combine(_data, "playlogs");
		if (!Directory.Exists(dir)) return new List<Play>();
		var list = new List<Play>();
		foreach (string file in Directory.GetFiles(dir, "*.csv").OrderBy(f => f))
		{
			foreach (string line in ReadShared(file).Skip(1).Where(l => l.Length > 0))
			{
				string[] c = line.Split(',');
				list.Add(new Play(DateTime.Parse(c[0]), c[4], c[^2], c[^1]));
			}
		}
		return list;
	}

	internal static IEnumerable<string> LogLines() =>
		Directory.GetFiles(Path.Combine(_data, "logs"), "*.log").OrderBy(f => f).SelectMany(ReadShared);

	private static string[] ReadShared(string file)
	{
		using var fs = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
		return new StreamReader(fs).ReadToEnd().Split("\r\n");
	}

	private static int LibraryCount()
	{
		using RadioLibraryContext db = new RadioDbContextFactory(Path.Combine(_data, "radioapp.db")).CreateContext();
		return db.LibraryItems.Count();
	}

	internal static void CheckRotation(string when, List<Play> plays)
	{
		List<Play> deck = plays.Where(p => p.How == "Deck").ToList();
		int repeats = deck.Zip(deck.Skip(1)).Count(p => p.First.File == p.Second.File);
		foreach (var (a, b) in deck.Zip(deck.Skip(1)).Where(p => p.First.File == p.Second.File || (p.First.File.Contains("sweeper") && p.Second.File.Contains("sweeper"))))
		{
			Say($"  back to back at {b.At:HH:mm:ss}: {Path.GetFileName(a.File)}, then {Path.GetFileName(b.File)}");
		}
		int doubled = deck.Zip(deck.Skip(1)).Count(p => p.First.File.Contains("sweeper") && p.Second.File.Contains("sweeper"));
		Expect($"no song or sweeper back to back {when} ({deck.Count} plays, {repeats} repeats, {doubled} double sweepers)", deck.Count > 0 && repeats == 0 && doubled == 0);
	}

	internal static AuditResult AuditStream(string name, double maxSilence)
	{
		Server.StopRecording();
		AuditResult r = StreamAudit.Measure(Path.Combine(_out, name));
		foreach (string gap in r.Gaps.Take(20)) Say("  " + gap);
		Expect($"listeners never hear more than {maxSilence:0} s of silence (longest {r.LongestSilenceSeconds:0.0} s in {r.Length:hh\\:mm\\:ss})", r.LongestSilenceSeconds <= maxSilence);
		return r;
	}

	// ---- processes and window ----

	private static Process[] OurProcesses(string exe) =>
		Process.GetProcessesByName("RadioApp").Where(p =>
		{
			try { return string.Equals(p.MainModule?.FileName, exe, StringComparison.OrdinalIgnoreCase); }
			catch (Exception) { return false; }
		}).ToArray();

	/// <summary>The station itself has a window; the guard has none.</summary>
	private static Process? TryApp(string exe) => OurProcesses(exe).FirstOrDefault(p => p.MainWindowHandle != IntPtr.Zero);

	private static Process App(string exe) => TryApp(exe) ?? throw new InvalidOperationException("The app is not running.");

	private static AutomationElement? Window()
	{
		foreach (Process p in Process.GetProcessesByName("RadioApp"))
		{
			if (p.MainWindowHandle != IntPtr.Zero) return AutomationElement.FromHandle(p.MainWindowHandle);
		}
		return null;
	}

	private static void Keys(string keys)
	{
		AutomationElement w = Window() ?? throw new InvalidOperationException("no window");
		SetForegroundWindow(new IntPtr(w.Current.NativeWindowHandle));
		Thread.Sleep(300);
		SendKeys.SendWait(keys);
		Thread.Sleep(300);
	}

	private static int VisitSettingsPages()
	{
		AutomationElement? list = Window()?.FindFirst(TreeScope.Descendants, new PropertyCondition(AutomationElement.AutomationIdProperty, "SectionNavList"));
		if (list == null) return 0;
		AutomationElementCollection items = list.FindAll(TreeScope.Children, new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.ListItem));
		for (int i = 0; i < items.Count; i++)
		{
			((SelectionItemPattern)items[i].GetCurrentPattern(SelectionItemPattern.Pattern)).Select();
			Thread.Sleep(700);
			Shot($"4-settings-{i + 1}");
		}
		return items.Count;
	}

	private static void TryShot(string name) { try { Shot(name); } catch (Exception) { } }

	private static void Shot(string name)
	{
		if (Window() is not AutomationElement w) return;
		var hwnd = new IntPtr(w.Current.NativeWindowHandle);
		if (!GetWindowRect(hwnd, out Rect r) || r.Right <= r.Left) return;
		using var bmp = new Bitmap(r.Right - r.Left, r.Bottom - r.Top);
		using (Graphics g = Graphics.FromImage(bmp))
		{
			IntPtr dc = g.GetHdc();
			PrintWindow(hwnd, dc, 2);
			g.ReleaseHdc(dc);
		}
		bmp.Save(Path.Combine(_out, name + ".png"));
	}

	internal static void CopyEvidence()
	{
		foreach (string sub in new[] { "logs", "playlogs" })
		{
			string from = Path.Combine(_data, sub);
			if (!Directory.Exists(from)) continue;
			foreach (string f in Directory.GetFiles(from)) File.Copy(f, Path.Combine(_out, Path.GetFileName(f)), true);
		}
		Say("--- app log (without stack traces) ---");
		string[] lines = LogLines().Where(l => l.StartsWith('[') || l.Contains("RadioApp.ViewModels")).ToArray();
		foreach (string l in lines.Take(120)) Say(l);
		if (lines.Length > 120) Say($"... {Math.Max(0, lines.Length - 200)} lines left out ...");
		foreach (string l in lines.Skip(Math.Max(120, lines.Length - 80))) Say(l);
	}

	// ---- reporting ----

	internal static void Section(string name) => Say($"=== {name}");
	internal static void Say(string s) => Console.WriteLine($"{Clock.Elapsed:hh\\:mm\\:ss} {s}");

	internal static void Expect(string what, bool ok)
	{
		Say($"  {(ok ? "ok  " : "FAIL")} {what}");
		if (!ok) Failures.Add(what);
	}

	internal static void Check(string what, int seconds, Func<bool> test)
	{
		var sw = Stopwatch.StartNew();
		bool ok = false;
		while (!ok && sw.Elapsed.TotalSeconds < seconds)
		{
			try { ok = test(); } catch (IOException) { }
			if (!ok) Thread.Sleep(500);
		}
		Expect($"{what} ({sw.Elapsed.TotalSeconds:0} s)", ok);
	}

	internal static void ConnectDrive()
	{
		using Process p = Process.Start(new ProcessStartInfo("cmd.exe", $"/c mklink /J \"{_music}\" \"{_drive}\"") { UseShellExecute = false })!;
		p.WaitForExit();
		if (!Directory.Exists(_music)) throw new InvalidOperationException("Could not create the music junction.");
	}

	private struct Rect { public int Left, Top, Right, Bottom; }
	[DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr h, out Rect r);
	[DllImport("user32.dll")] private static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
	[DllImport("user32.dll")] private static extern bool SetForegroundWindow(IntPtr h);
	[DllImport("ntdll.dll")] private static extern int NtSuspendProcess(IntPtr h);
}
