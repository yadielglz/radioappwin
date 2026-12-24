using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace RadioApp.Services;

public static class AudioFolderScanner
{
	private static readonly EnumerationOptions Options = new EnumerationOptions
	{
		RecurseSubdirectories = true,
		IgnoreInaccessible = true,
		AttributesToSkip = FileAttributes.System
	};

	/// <summary>
	/// Lists supported audio files. Returns false when the folder could not be read to the end, so callers
	/// can tell "the drive went away" from "the folder is empty".
	/// </summary>
	public static bool TryScan(string folder, out List<string> files, out string error)
	{
		files = new List<string>();
		error = string.Empty;
		try
		{
			if (!Directory.Exists(folder))
			{
				error = "Folder is not reachable.";
				return false;
			}
			string[] extensions = AudioFileProbeCore.SupportedExtensions;
			foreach (string path in Directory.EnumerateFiles(folder, "*", Options))
			{
				if (extensions.Contains(Path.GetExtension(path).ToLowerInvariant())) files.Add(Path.GetFullPath(path));
			}
			// A share that drops mid-scan can end the enumeration early without an exception.
			if (Directory.Exists(folder)) return true;
			error = "Folder became unreachable during the scan.";
		}
		catch (Exception ex)
		{
			error = ex.Message;
		}
		files.Clear();
		return false;
	}
}

public static class LibrarySyncPolicy
{
	/// <summary>True when so much of the library vanished at once that it should not be deleted automatically.</summary>
	public static bool LooksLikeStorageFailure(int trackedCount, int missingCount) =>
		missingCount > 10 && missingCount * 2 > trackedCount;
}
