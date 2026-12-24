using System;
using System.Collections.Generic;
using System.IO;
using System.Text.Json;

namespace RadioApp.Services;

/// <summary>What the station was doing, so it can be put back on air after a crash.</summary>
public sealed record StationSession(bool Playing, bool Streaming)
{
	private static string FilePath => Path.Combine(AppPaths.DataFolder, "session.json");

	public static StationSession Load(string? path = null)
	{
		try
		{
			return JsonSerializer.Deserialize<StationSession>(File.ReadAllText(path ?? FilePath)) ?? new StationSession(false, false);
		}
		catch (Exception)
		{
			return new StationSession(false, false);
		}
	}

	public void Save(string? path = null)
	{
		try { File.WriteAllText(path ?? FilePath, JsonSerializer.Serialize(this)); }
		catch (Exception ex) { LogService.Warn("Session", $"Could not save session state: {ex.Message}"); }
	}
}

/// <summary>Restarts quickly after an isolated crash and slows down if the app keeps crashing.</summary>
public sealed class RestartPolicy
{
	private readonly Queue<DateTime> _recent = new Queue<DateTime>();

	public TimeSpan NextDelay(DateTime nowUtc)
	{
		while (_recent.Count > 0 && nowUtc - _recent.Peek() > TimeSpan.FromMinutes(30)) _recent.Dequeue();
		_recent.Enqueue(nowUtc);
		return _recent.Count switch
		{
			<= 3 => TimeSpan.FromSeconds(2),
			<= 6 => TimeSpan.FromSeconds(30),
			_ => TimeSpan.FromMinutes(5)
		};
	}
}
