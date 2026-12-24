using System;
using System.IO;
using System.Linq;
using Microsoft.Data.Sqlite;
using RadioApp.Services;

namespace RadioApp.Data;

/// <summary>Keeps rolling library backups and restores the newest good one if the database is damaged.</summary>
public static class DatabaseGuard
{
	private const string AutoPrefix = "auto-";

	/// <returns>Message for the operator when something had to be repaired; otherwise null.</returns>
	public static string? EnsureHealthy(string databasePath, string backupFolder)
	{
		if (!File.Exists(databasePath) || IsHealthy(databasePath)) return null;

		string stamp = DateTime.Now.ToString("yyyyMMdd-HHmmss");
		SqliteConnection.ClearAllPools();
		foreach (string suffix in new[] { string.Empty, "-wal", "-shm" })
		{
			string file = databasePath + suffix;
			if (File.Exists(file)) File.Move(file, $"{databasePath}.damaged-{stamp}{suffix}", overwrite: true);
		}

		string? good = Directory.Exists(backupFolder)
			? Directory.EnumerateFiles(backupFolder, "*.db").OrderByDescending(File.GetLastWriteTimeUtc).FirstOrDefault(IsHealthy)
			: null;
		if (good == null)
		{
			LogService.Error("Database", $"Library database was damaged and no usable backup exists. Damaged copy kept beside '{databasePath}'.");
			return "Library database was damaged and no backup was found. Started with an empty library; the damaged file was kept.";
		}
		File.Copy(good, databasePath);
		LogService.Error("Database", $"Library database was damaged; restored '{good}'.");
		return $"Library database was damaged; restored the backup from {File.GetLastWriteTime(good):g}.";
	}

	/// <summary>Makes at most one backup per day and keeps the newest few.</summary>
	public static bool BackupDaily(string databasePath, string backupFolder, int keep = 7)
	{
		if (!File.Exists(databasePath)) return false;
		Directory.CreateDirectory(backupFolder);
		string target = Path.Combine(backupFolder, $"{AutoPrefix}{DateTime.Now:yyyyMMdd}.db");
		if (File.Exists(target)) return false;

		SnapshotTo(databasePath, target);
		foreach (string old in Directory.EnumerateFiles(backupFolder, AutoPrefix + "*.db").OrderByDescending(f => f).Skip(Math.Max(1, keep)))
		{
			File.Delete(old);
		}
		return true;
	}

	/// <summary>Consistent copy of a live database, written beside the target and then swapped in.</summary>
	public static void SnapshotTo(string databasePath, string target)
	{
		string temp = target + ".tmp";
		if (File.Exists(temp)) File.Delete(temp);
		using (SqliteConnection conn = Open(databasePath, SqliteOpenMode.ReadWrite))
		using (SqliteCommand cmd = conn.CreateCommand())
		{
			cmd.CommandText = "VACUUM INTO $target";
			cmd.Parameters.AddWithValue("$target", temp);
			cmd.ExecuteNonQuery();
		}
		File.Move(temp, target, overwrite: true);
	}

	public static bool IsHealthy(string path)
	{
		try
		{
			using SqliteConnection conn = Open(path, SqliteOpenMode.ReadWrite);
			using SqliteCommand cmd = conn.CreateCommand();
			cmd.CommandText = "PRAGMA quick_check(1)";
			return string.Equals(cmd.ExecuteScalar() as string, "ok", StringComparison.OrdinalIgnoreCase);
		}
		catch (SqliteException ex) when (ex.SqliteErrorCode is 11 or 26) // CORRUPT, NOTADB
		{
			return false;
		}
	}

	private static SqliteConnection Open(string path, SqliteOpenMode mode)
	{
		var conn = new SqliteConnection(new SqliteConnectionStringBuilder { DataSource = path, Mode = mode, Pooling = false }.ToString());
		conn.Open();
		return conn;
	}
}
