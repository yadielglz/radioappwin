using System;
using System.IO;

namespace RadioApp.Services;

/// <summary>
/// Single place that decides where settings, library, logs and play logs live.
/// Set RADIOAPP_DATA_DIR to run against a separate data folder (used by the automated smoke test).
/// </summary>
public static class AppPaths
{
	public const string DataDirVariable = "RADIOAPP_DATA_DIR";

	public static bool IsOverridden => !string.IsNullOrWhiteSpace(Environment.GetEnvironmentVariable(DataDirVariable));

	public static string DataFolder
	{
		get
		{
			string? custom = Environment.GetEnvironmentVariable(DataDirVariable);
			string folder = string.IsNullOrWhiteSpace(custom)
				? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "RadioApp")
				: Path.GetFullPath(custom);
			Directory.CreateDirectory(folder);
			return folder;
		}
	}
}
