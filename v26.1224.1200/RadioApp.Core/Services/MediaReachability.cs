using System;
using System.Collections.Concurrent;
using System.IO;
using System.Threading.Tasks;

namespace RadioApp.Services;

/// <summary>
/// Checks that a media file can be opened, with a time limit. Windows can take a minute to give up on a
/// dead network share; the console must not freeze for that long at a song change. After a timeout,
/// everything on the same drive or share is treated as unavailable for a short while.
/// </summary>
public sealed class MediaReachability
{
	public static MediaReachability Shared { get; } = new MediaReachability();

	private readonly ConcurrentDictionary<string, DateTime> _unavailableUntil = new(StringComparer.OrdinalIgnoreCase);
	private readonly Func<string, bool> _probe;
	private readonly TimeSpan _timeout;
	private readonly TimeSpan _cooldown;

	public MediaReachability(Func<string, bool>? probe = null, TimeSpan? timeout = null, TimeSpan? cooldown = null)
	{
		_probe = probe ?? CanOpen;
		_timeout = timeout ?? TimeSpan.FromSeconds(3);
		_cooldown = cooldown ?? TimeSpan.FromSeconds(20);
	}

	public bool IsReachable(string? path)
	{
		if (string.IsNullOrWhiteSpace(path)) return false;
		string root;
		try { root = Path.GetPathRoot(Path.GetFullPath(path)) ?? string.Empty; }
		catch (Exception) { return false; }

		if (_unavailableUntil.TryGetValue(root, out DateTime until))
		{
			if (DateTime.UtcNow < until) return false;
			_unavailableUntil.TryRemove(root, out _);
		}

		Task<bool> check = Task.Run(() => _probe(path));
		if (check.Wait(_timeout)) return check.Result;

		_unavailableUntil[root] = DateTime.UtcNow + _cooldown;
		LogService.Warn("Media", $"'{root}' did not answer within {_timeout.TotalSeconds:0} s; skipping files there for {_cooldown.TotalSeconds:0} s.");
		return false;
	}

	private static bool CanOpen(string path)
	{
		try
		{
			using FileStream fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
			return fs.ReadByte() >= 0;
		}
		catch (Exception)
		{
			return false;
		}
	}
}
