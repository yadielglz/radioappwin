using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Threading;
using Microsoft.Win32;
using static StationTest.Program;

namespace StationTest;

/// <summary>
/// Signs in to this machine over Remote Desktop as a separate user, lets RadioApp start with that
/// session, then drops and reopens the connection while recording what listeners receive.
/// Creates a local user and changes Remote Desktop settings, so it only runs on a CI machine.
/// Usage: StationTest rdp RadioApp.exe outputFolder [minutesDisconnected]
/// </summary>
internal static class RdpTest
{
	private const string User = "rdpstation";
	private const string Host = "127.0.0.2";
	private static Process? _client;

	public static int Run(string[] args)
	{
		if (Environment.GetEnvironmentVariable("CI") == null) throw new InvalidOperationException("Only for CI machines.");
		string exe = Path.GetFullPath(args[0]);
		_out = Directory.CreateDirectory(args[1]).FullName;
		double minutes = args.Length > 2 ? double.Parse(args[2]) : 5;
		string work = @"C:\radioapp-rdp";
		_data = Directory.CreateDirectory(Path.Combine(work, "data")).FullName;
		_drive = Directory.CreateDirectory(Path.Combine(work, "drive")).FullName;
		_music = Path.Combine(work, "music");
		ConnectDrive();
		try
		{
			Prepare(Directory.CreateDirectory(Path.Combine(work, "extras")).FullName);
			string password = "Aa1!" + Convert.ToHexString(RandomNumberGenerator.GetBytes(12));
			SetUpMachine(work, exe, password);
			Server.Up();
			Scenarios(minutes);
		}
		catch (Exception ex)
		{
			Failures.Add("Test stopped: " + ex);
		}
		finally
		{
			Shell("query", "session", show: true);
			Disconnect();
			foreach (Process p in Process.GetProcessesByName("RadioApp")) { try { p.Kill(); } catch (Exception) { } }
			Thread.Sleep(1000);
			CopyEvidence();
		}
		Say(Failures.Count == 0 ? "ALL RDP CHECKS PASSED" : $"{Failures.Count} RDP CHECK(S) FAILED");
		foreach (string f in Failures) Say("FAILED: " + f);
		return Failures.Count == 0 ? 0 : 1;
	}

	private static void Scenarios(double minutes)
	{
		Section("Sign in over Remote Desktop; RadioApp starts with the session");
		Connect();
		Check("on air and streaming", 240, () => Server.SourceConnections >= 1 && Songs() >= 2);
		Shell("query", "session", show: true);
		Expect("the station runs in a Remote Desktop session", RadioApps().Length > 0 && RadioApps().All(p => p.SessionId != Process.GetCurrentProcess().SessionId));
		Thread.Sleep(15000);
		foreach (string l in LogLines().Where(l => l.Contains("[Monitor]"))) Say("  " + l);

		int[] ids = RadioApps().Select(p => p.Id).Order().ToArray();
		int connections = Server.SourceConnections;
		int mark = Plays().Count;
		var clock = Stopwatch.StartNew();
		Server.StartRecording(Path.Combine(_out, "stream-rdp.mp3"));

		for (int round = 1; round <= 5; round++)
		{
			Section($"Round {round}: disconnect, wait, connect again");
			int events = SessionEvents("Disconnect");
			int before = Songs();
			Disconnect();
			Check("the app saw the disconnect", 30, () => SessionEvents("Disconnect") > events);
			Thread.Sleep(20000);
			Expect("songs keep changing while disconnected", Songs() > before);
			events = SessionEvents("RemoteConnect");
			Connect();
			Check("the app saw the new connection", 60, () => SessionEvents("RemoteConnect") > events);
			Thread.Sleep(10000);
		}

		Section($"Left disconnected for {minutes:0} minutes");
		Disconnect();
		int start = Songs();
		Thread.Sleep(TimeSpan.FromMinutes(minutes));
		Expect($"songs aired ({Songs() - start})", Songs() - start >= minutes * 3);

		TimeSpan ran = clock.Elapsed;
		AuditResult audit = AuditStream("stream-rdp.mp3", 1.0);
		Expect($"stream has all {ran:hh\\:mm\\:ss} of audio ({audit.Length:hh\\:mm\\:ss})", Math.Abs((audit.Length - ran).TotalSeconds) < 5 + ran.TotalSeconds * 0.01);
		Expect("no stream drop", Server.SourceConnections == connections);
		Expect("no restart of the app", RadioApps().Select(p => p.Id).Order().SequenceEqual(ids));
		CheckRotation("over Remote Desktop", Plays().Skip(mark).ToList());
		Expect("no watchdog action or unhandled error", !LogLines().Any(l => l.Contains("[Fatal]") || (l.Contains("[Watchdog]") && !l.Contains("track 'none'"))));
	}

	private static Process[] RadioApps() => Process.GetProcessesByName("RadioApp");

	private static int SessionEvents(string name) => LogLines().Count(l => l.Contains("Windows session event") && l.Contains(name));

	private static void Connect()
	{
		_client = Process.Start(new ProcessStartInfo("mstsc.exe", $"/v:{Host} /w:1280 /h:800") { UseShellExecute = false });
	}

	private static void Disconnect()
	{
		// Killing the client is what a dropped network connection looks like.
		foreach (Process p in Process.GetProcessesByName("mstsc")) { try { p.Kill(); } catch (Exception) { } }
		_client = null;
	}

	private static void SetUpMachine(string work, string exe, string password)
	{
		Shell("net", $"user {User} {password} /add /y");
		Shell("net", $"localgroup \"Remote Desktop Users\" {User} /add");
		Shell("icacls", $"{work} /grant *S-1-1-0:(OI)(CI)F /T /Q");
		Shell("icacls", $"\"{Path.GetDirectoryName(exe)}\" /grant *S-1-1-0:(OI)(CI)RX /T /Q");
		Shell("cmdkey", $"/generic:TERMSRV/{Host} /user:{Environment.MachineName}\\{User} /pass:{password}");

		const string policies = @"SOFTWARE\Policies\Microsoft\Windows NT\Terminal Services";
		Set(Registry.LocalMachine, @"SYSTEM\CurrentControlSet\Control\Terminal Server", "fDenyTSConnections", 0);
		Set(Registry.LocalMachine, policies, "fDisableCam", 0); // servers block audio playback by default
		Set(Registry.LocalMachine, @"SOFTWARE\Policies\Microsoft\Windows\OOBE", "DisablePrivacyExperience", 1);
		Set(Registry.CurrentUser, @"Software\Microsoft\Terminal Server Client", "AuthenticationLevelOverride", 0);
		foreach (string service in new[] { "TermService", "AudioEndpointBuilder", "Audiosrv" })
		{
			Shell("sc", $"config {service} start= demand");
			Shell("net", $"start {service}");
		}

		// Runs at every sign-in, like the app's own "launch when Windows signs in", but with the test's data folder.
		string cmd = Path.Combine(work, "start.cmd");
		File.WriteAllText(cmd, $"@if /i not \"%USERNAME%\"==\"{User}\" exit /b\r\n@set RADIOAPP_DATA_DIR={_data}\r\n@start \"\" \"{exe}\"\r\n");
		Set(Registry.LocalMachine, @"SOFTWARE\Microsoft\Windows\CurrentVersion\Run", "RadioAppRdpTest", $"cmd.exe /c {cmd}");
	}

	private static void Set(RegistryKey root, string path, string name, object value)
	{
		using RegistryKey key = root.CreateSubKey(path);
		key.SetValue(name, value);
	}

	private static void Shell(string file, string arguments, bool show = false)
	{
		using Process p = Process.Start(new ProcessStartInfo(file, arguments) { UseShellExecute = false, RedirectStandardOutput = true, RedirectStandardError = true })!;
		string text = p.StandardOutput.ReadToEnd() + p.StandardError.ReadToEnd();
		p.WaitForExit();
		// Never print the command line: it can hold the throwaway password.
		if (show) Say(text.TrimEnd());
		else if (p.ExitCode != 0) Say($"  {file} returned {p.ExitCode}: {text.Trim()}");
	}
}
