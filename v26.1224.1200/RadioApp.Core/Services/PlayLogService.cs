using System;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using RadioApp.Models;

namespace RadioApp.Services;

/// <summary>As-run log: one CSV per day of what aired, for royalty reporting and advertisers.</summary>
public sealed class PlayLogService
{
	private readonly object _gate = new object();
	private readonly string _folder;

	public PlayLogService(string? folder = null)
	{
		_folder = folder ?? Path.Combine(AppPaths.DataFolder, "playlogs");
	}

	public string Folder
	{
		get { Directory.CreateDirectory(_folder); return _folder; }
	}

	public void Record(LibraryItem item, string how, DateTime? localTime = null)
	{
		DateTime at = localTime ?? DateTime.Now;
		try
		{
			lock (_gate)
			{
				string path = Path.Combine(Folder, $"playlog-{at:yyyy-MM-dd}.csv");
				string row = string.Join(",", new[]
				{
					at.ToString("yyyy-MM-dd HH:mm:ss", CultureInfo.InvariantCulture),
					item.Artist, item.Title, item.Album, item.Category,
					((int)Math.Round(item.Duration.TotalSeconds)).ToString(CultureInfo.InvariantCulture),
					how, item.FilePath
				}.Select(Escape));
				// UTF-8 with BOM so Excel shows accented names correctly.
				if (!File.Exists(path)) File.WriteAllText(path, "Started,Artist,Title,Album,Category,LengthSeconds,Played,File\r\n", new UTF8Encoding(true));
				File.AppendAllText(path, row + "\r\n");
			}
		}
		catch (Exception ex)
		{
			// Typically the file is open in Excel. Never let logging affect playback.
			LogService.Warn("PlayLog", $"Could not log '{item.Title}': {ex.Message}");
		}
	}

	private static string Escape(string? value)
	{
		string v = value ?? string.Empty;
		// A leading formula character would be executed by spreadsheet programs.
		if (v.Length > 0 && "=+-@".Contains(v[0])) v = "'" + v;
		return v.IndexOfAny(new[] { ',', '"', '\r', '\n' }) >= 0 ? "\"" + v.Replace("\"", "\"\"") + "\"" : v;
	}
}
