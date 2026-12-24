using System;
using System.Diagnostics;
using System.Linq;
using System.Threading;

namespace RadioApp.Services;

/// <summary>
/// A second, windowless copy of RadioApp.exe that watches the first. If the app crashes or its UI
/// thread stops responding, the guard starts it again and it resumes playing and streaming.
/// A normal exit ends the guard too.
/// </summary>
public static class StationGuard
{
	private const string GuardArg = "--guard";
	private const string GuardedArg = "--guarded";

	private static EventWaitHandle? _heartbeat;

	/// <summary>True when this process was restarted by the guard after a crash or hang.</summary>
	public static bool IsResuming { get; private set; }

	private static string HeartbeatName(int pid) => $@"Local\RadioApp.Heartbeat.{pid}";

	private static int HangSeconds =>
		int.TryParse(Environment.GetEnvironmentVariable("RADIOAPP_HANG_SECONDS"), out int s) && s > 0 ? s : 90;

	/// <returns>True when this process is the guard; it has finished its job and must exit.</returns>
	public static bool RunIfGuard(string[] args)
	{
		IsResuming = args.Contains(GuardedArg);
		int i = Array.IndexOf(args, GuardArg);
		if (i < 0) return false;
		if (i + 1 < args.Length && int.TryParse(args[i + 1], out int pid)) Watch(pid);
		return true;
	}

	/// <summary>Called by the app once its window is up.</summary>
	public static void StartFor(bool enabled)
	{
		_heartbeat = new EventWaitHandle(false, EventResetMode.AutoReset, HeartbeatName(Environment.ProcessId));
		if (!enabled || IsResuming || Debugger.IsAttached) return; // a resumed app is already being watched
		try
		{
			Start($"{GuardArg} {Environment.ProcessId}")?.Dispose();
		}
		catch (Exception ex)
		{
			LogService.Warn("Guard", $"Crash guard could not start: {ex.Message}");
		}
	}

	/// <summary>Called from the UI thread every second; its absence means the app hangs.</summary>
	public static void Beat() => _heartbeat?.Set();

	private static Process? Start(string arguments) =>
		Process.Start(new ProcessStartInfo(Environment.ProcessPath!, arguments) { UseShellExecute = false });

	private static void Watch(int pid)
	{
		var policy = new RestartPolicy();
		Process? app;
		try { app = Process.GetProcessById(pid); }
		catch (ArgumentException) { return; }

		while (app != null)
		{
			string reason;
			using (app)
			{
				string? failure = WaitForFailure(app);
				if (failure == null) return;
				reason = failure;
			}

			TimeSpan delay = policy.NextDelay(DateTime.UtcNow);
			LogService.Error("Guard", $"RadioApp {reason}. Restarting in {delay.TotalSeconds:0} s.");
			Thread.Sleep(delay);
			app = Start(GuardedArg);
		}
	}

	/// <returns>What went wrong, or null after a normal exit.</returns>
	private static string? WaitForFailure(Process app)
	{
		_ = app.Handle; // keep the handle so the exit code stays readable
		using var beat = new EventWaitHandle(false, EventResetMode.AutoReset, HeartbeatName(app.Id));
		int limit = 300; // generous until the first heartbeat, for a slow start
		int quiet = 0;
		while (!app.WaitForExit(1000))
		{
			// Counting checks rather than clock time means a sleeping PC is not taken for a hang.
			if (beat.WaitOne(0))
			{
				quiet = 0;
				limit = HangSeconds;
			}
			else if (++quiet >= limit)
			{
				try { app.Kill(); app.WaitForExit(10000); } catch (Exception) { }
				return $"stopped responding for {quiet} s";
			}
		}
		return app.ExitCode == 0 ? null : $"ended unexpectedly (code 0x{app.ExitCode:X})";
	}
}
