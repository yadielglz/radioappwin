using System;
using System.Collections.Generic;
using NAudio.Wave;
using RadioApp.Services;

namespace StationTest;

public sealed record AuditResult(TimeSpan Length, double LongestSilenceSeconds, List<string> Gaps);

/// <summary>Decodes what listeners received and looks for silence.</summary>
public static class StreamAudit
{
	public static AuditResult Measure(string mp3Path, double reportGapsOver = 1.0)
	{
		using WaveStream reader = AudioFileProbeCore.CreateReader(mp3Path);
		ISampleProvider audio = AudioFileProbeCore.NormalizeToStereo44100(reader);
		var buf = new float[4410 * 2 / 5 * 5]; // 100 ms
		var gaps = new List<string>();
		long blocks = 0;
		int quiet = 0, longest = 0, read;
		while ((read = audio.Read(buf, 0, buf.Length)) > 0)
		{
			double sum = 0;
			for (int i = 0; i < read; i++) sum += buf[i] * buf[i];
			bool silent = 10 * Math.Log10(sum / read + 1e-12) < -50;
			if (silent) quiet++;
			else
			{
				if (quiet / 10.0 >= reportGapsOver) gaps.Add($"{quiet / 10.0:0.0}s of silence at {TimeSpan.FromSeconds((blocks - quiet) / 10.0):hh\\:mm\\:ss}");
				quiet = 0;
			}
			longest = Math.Max(longest, quiet);
			blocks++;
		}
		if (quiet / 10.0 >= reportGapsOver) gaps.Add($"{quiet / 10.0:0.0}s of silence at the end");
		return new AuditResult(TimeSpan.FromSeconds(blocks / 10.0), longest / 10.0, gaps);
	}
}
