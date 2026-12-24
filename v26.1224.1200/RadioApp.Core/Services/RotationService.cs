using System;
using System.Collections.Generic;
using System.Linq;
using RadioApp.Models;

namespace RadioApp.Services;

public sealed record ActiveRotationInfo(
	string Tag,
	string Description,
	RotationSourceKind SourceKind = RotationSourceKind.AllMusic,
	string SourceValue = "",
	int? PlaysetId = null,
	string ColorHex = "#0284C7",
	RotationBlock? ActiveBlock = null,
	int? ArtistSeparationOverrideMinutes = null,
	int? SweeperMinSongsOverride = null,
	int? SweeperMaxSongsOverride = null);

/// <summary>
/// Broadcast anti-repeat rotation engine, rich daypart RotationBlock resolver,
/// 24-hour coverage/gap analyzer, preset generator, and Top-of-Hour sync helper.
/// </summary>
public sealed class RotationService
{
	private readonly Random _random;
	private readonly Dictionary<string, List<int>> _rotationDecks = new Dictionary<string, List<int>>(StringComparer.OrdinalIgnoreCase);
	private readonly Queue<int> _recentPlayedItemIds = new Queue<int>();
	private readonly Queue<(string Artist, DateTime PlayedAtUtc)> _recentArtists = new Queue<(string Artist, DateTime PlayedAtUtc)>();
	private readonly Queue<(string Title, DateTime PlayedAtUtc)> _recentTitles = new Queue<(string Title, DateTime PlayedAtUtc)>();

	public RotationService(int? seed = null)
	{
		_random = seed.HasValue ? new Random(seed.Value) : new Random();
	}

	public void ResetDecks()
	{
		_rotationDecks.Clear();
	}

	public void RecordPlayed(LibraryItem item, DateTime? utcNow = null)
	{
		DateTime now = utcNow ?? DateTime.UtcNow;
		if (item.Id > 0)
		{
			_recentPlayedItemIds.Enqueue(item.Id);
			while (_recentPlayedItemIds.Count > 250) _recentPlayedItemIds.Dequeue();
		}
		if (!string.IsNullOrWhiteSpace(item.Artist))
		{
			_recentArtists.Enqueue((item.Artist.Trim(), now));
			while (_recentArtists.Count > 60) _recentArtists.Dequeue();
		}
		if (!string.IsNullOrWhiteSpace(item.Title))
		{
			_recentTitles.Enqueue((item.Title.Trim(), now));
			while (_recentTitles.Count > 60) _recentTitles.Dequeue();
		}
	}

	/// <summary>
	/// Picks the next track matching an ActiveRotationInfo (Playset, Tag, Category, or AllMusic)
	/// while respecting per-block artist separation overrides, anti-repeat decks, and optional
	/// broadcast hour back-timing (fills cleanly up to XX:59:59 without spilling old-rotation songs past a rotation change).
	/// </summary>
	public LibraryItem? PickTrackForRotation(
		IReadOnlyList<LibraryItem> library,
		AppSettings settings,
		ActiveRotationInfo rotation,
		IReadOnlyList<LibraryItem>? resolvedPlaysetTracks = null,
		IEnumerable<LibraryItem>? currentlyQueued = null,
		DateTime? utcNow = null,
		TimeSpan? remainingToHourEnd = null,
		bool strictNoHourSpillover = false)
	{
		AppSettings effectiveSettings = settings;
		if (rotation.ArtistSeparationOverrideMinutes.HasValue &&
			rotation.ArtistSeparationOverrideMinutes.Value != settings.AutoDjArtistSeparationMinutes)
		{
			effectiveSettings = settings.DeepClone();
			effectiveSettings.AutoDjArtistSeparationMinutes = rotation.ArtistSeparationOverrideMinutes.Value;
		}

		switch (rotation.SourceKind)
		{
			case RotationSourceKind.Playset:
				if (resolvedPlaysetTracks != null && resolvedPlaysetTracks.Count > 0)
				{
					string poolKey = $"playset:{rotation.PlaysetId ?? 0}";
					List<LibraryItem> nonImaging = resolvedPlaysetTracks
						.Where(item => !ImagingPolicyService.IsImagingOrCommercial(item, effectiveSettings))
						.ToList();
					List<LibraryItem> pool = nonImaging.Count > 0 ? nonImaging : resolvedPlaysetTracks.ToList();
					return PickFromCandidatePool(pool, poolKey, effectiveSettings, currentlyQueued, utcNow, remainingToHourEnd, strictNoHourSpillover);
				}
				// Graceful fallback to all music if playset is empty or deleted
				return PickNextTrack(library, effectiveSettings, null, null, currentlyQueued, utcNow, remainingToHourEnd, strictNoHourSpillover);

			case RotationSourceKind.Category:
				if (!string.IsNullOrWhiteSpace(rotation.SourceValue))
				{
					string[] cats = rotation.SourceValue.Split(new[] { ',', ';', '|' }, StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
					LibraryItem? picked = PickNextTrack(library, effectiveSettings, cats, null, currentlyQueued, utcNow, remainingToHourEnd, strictNoHourSpillover);
					if (picked != null || strictNoHourSpillover) return picked;
				}
				return PickNextTrack(library, effectiveSettings, null, null, currentlyQueued, utcNow, remainingToHourEnd, strictNoHourSpillover);

			case RotationSourceKind.Tag:
				if (!string.IsNullOrWhiteSpace(rotation.SourceValue))
				{
					return PickNextTrack(library, effectiveSettings, null, rotation.SourceValue, currentlyQueued, utcNow, remainingToHourEnd, strictNoHourSpillover);
				}
				return PickNextTrack(library, effectiveSettings, null, null, currentlyQueued, utcNow, remainingToHourEnd, strictNoHourSpillover);

			case RotationSourceKind.AllMusic:
			default:
				return PickNextTrack(library, effectiveSettings, null, null, currentlyQueued, utcNow, remainingToHourEnd, strictNoHourSpillover);
		}
	}

	public LibraryItem? PickNextTrack(
		IReadOnlyList<LibraryItem> library,
		AppSettings settings,
		IEnumerable<string>? preferredCategories = null,
		string? tag = null,
		IEnumerable<LibraryItem>? currentlyQueued = null,
		DateTime? utcNow = null,
		TimeSpan? remainingToHourEnd = null,
		bool strictNoHourSpillover = false)
	{
		List<LibraryItem> candidates;
		string poolKey;

		if (!string.IsNullOrWhiteSpace(tag))
		{
			string[] targetTags = tag.Split(new[] { ',', ';', '|' }, StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries)
				.Select(t => t.ToLowerInvariant())
				.ToArray();
			poolKey = "tag:" + string.Join(",", targetTags.OrderBy(t => t));
			candidates = library.Where(item =>
				IsMusicCandidate(item, settings) &&
				item.Tags.Split(new[] { ',', ';', '|' }, StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries)
					.Any(t => targetTags.Contains(t.ToLowerInvariant()))).ToList();

			if (candidates.Count == 0)
			{
				poolKey = "cat:music_fallback";
				candidates = library.Where(item => IsMusicCandidate(item, settings)).ToList();
			}
		}
		else if (preferredCategories != null && preferredCategories.Any())
		{
			string[] normalized = preferredCategories
				.Where(c => !string.IsNullOrWhiteSpace(c))
				.Select(c => c.Trim().ToLowerInvariant())
				.ToArray();
			poolKey = "cat:" + string.Join(",", normalized.OrderBy(c => c));

			bool explicitlyRequestedImaging = normalized.Any(c =>
				c is "commercial" or "commercials" or "ad" or "ads" or "promo" or
				"sweeper" or "sweep" or "jingle" or "stationid" or "station id" or "id");

			candidates = library.Where(item =>
				normalized.Contains((item.Category ?? string.Empty).Trim().ToLowerInvariant()) &&
				(explicitlyRequestedImaging || !ImagingPolicyService.IsImagingOrCommercial(item, settings))).ToList();
		}
		else
		{
			poolKey = "cat:music_default";
			candidates = library.Where(item => IsMusicCandidate(item, settings)).ToList();
		}

		return PickFromCandidatePool(candidates, poolKey, settings, currentlyQueued, utcNow, remainingToHourEnd, strictNoHourSpillover);
	}

	private LibraryItem? PickFromCandidatePool(
		List<LibraryItem> candidates,
		string poolKey,
		AppSettings settings,
		IEnumerable<LibraryItem>? currentlyQueued,
		DateTime? utcNow,
		TimeSpan? remainingToHourEnd = null,
		bool strictNoHourSpillover = false)
	{
		if (candidates.Count == 0) return null;

		// Prefer cached-available files without blocking the UI thread on File.Exists!
		DateTime now = utcNow ?? DateTime.UtcNow;
		List<LibraryItem> available = candidates.Where(c => c.FileExistsCached && c.RetryAfterUtc <= now).ToList();
		if (available.Count > 0) candidates = available;

		var queuedIds = new HashSet<int>();
		var queuedArtists = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
		var queuedTitles = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

		if (currentlyQueued != null)
		{
			foreach (LibraryItem q in currentlyQueued)
			{
				if (q.Id > 0) queuedIds.Add(q.Id);
				if (!string.IsNullOrWhiteSpace(q.Artist)) queuedArtists.Add(q.Artist.Trim());
				if (!string.IsNullOrWhiteSpace(q.Title)) queuedTitles.Add(q.Title.Trim());
			}
		}

		int trackSepCount = Math.Max(1, (int)(candidates.Count * 0.75));
		TimeSpan trackSepTime = TimeSpan.FromHours(Math.Max(0, settings.AutoDjTrackSeparationHours));
		TimeSpan artistSepTime = TimeSpan.FromMinutes(Math.Max(0, settings.AutoDjArtistSeparationMinutes));

		int distinctArtists = candidates
			.Select(c => c.Artist)
			.Where(a => !string.IsNullOrWhiteSpace(a))
			.Distinct(StringComparer.OrdinalIgnoreCase)
			.Count();
		bool enforceArtistSep = settings.AutoDjArtistSeparationMinutes > 0 && distinctArtists > 2;

		if (!_rotationDecks.TryGetValue(poolKey, out List<int>? deck))
		{
			deck = new List<int>();
			_rotationDecks[poolKey] = deck;
		}

		var candidateIds = new HashSet<int>(candidates.Select(c => c.Id));
		deck.RemoveAll(id => !candidateIds.Contains(id));
		if (deck.Count == 0)
		{
			deck.AddRange(candidates.Select(c => c.Id));
			Shuffle(deck);
		}

		var map = new Dictionary<int, LibraryItem>(candidates.Count);
		foreach (LibraryItem c in candidates)
		{
			if (!map.ContainsKey(c.Id)) map[c.Id] = c;
		}

		// Broadcast Hour Back-Timing: when approaching XX:59:59 (<= 9.5 min left in the hour),
		// intelligently select track durations so the hour playset lands right at XX:59:59
		// and NEVER spills old-rotation songs past a top-of-hour rotation change!
		if (remainingToHourEnd.HasValue && remainingToHourEnd.Value <= TimeSpan.FromMinutes(9.5))
		{
			double remSec = Math.Max(0.0, remainingToHourEnd.Value.TotalSeconds);
			double minDurSec = candidates
				.Select(c => c.Duration.TotalSeconds)
				.Where(d => d >= 30.0)
				.DefaultIfEmpty(180.0)
				.Min();

			// Final-slot best-fit zone (<= 5.5 minutes remaining to XX:59:59)
			if (remSec <= 330.0)
			{
				double maxAllowedSec = strictNoHourSpillover ? remSec + 15.0 : remSec + 45.0;
				LibraryItem? bestFit = FindBestFitCandidate(
					candidates, queuedIds, queuedTitles, queuedArtists, enforceArtistSep,
					trackSepCount, trackSepTime, artistSepTime, now, remSec, maxAllowedSec);

				if (bestFit != null)
				{
					deck.Remove(bestFit.Id);
					return bestFit;
				}

				// When rotation changes at top of hour and NO song fits before XX:59:59,
				// stop adding old-rotation songs so ZERO old-rotation tracks spill past the boundary!
				if (strictNoHourSpillover)
				{
					return null;
				}
			}
			// 2-track lookahead zone (5.5 - 9.5 min left): pick a track that leaves a fillable final slot (>= minDurSec)
			// or finishes right at XX:59:59, avoiding stranding an awkward 1-2 min gap before the hour ends!
			else
			{
				LibraryItem? lookahead = FindLookaheadCandidate(
					deck, map, queuedIds, queuedTitles, queuedArtists, enforceArtistSep,
					trackSepCount, trackSepTime, artistSepTime, now, remSec, minDurSec);
				if (lookahead != null)
				{
					deck.Remove(lookahead.Id);
					return lookahead;
				}
			}
		}

		if (candidates.Count == 1) return candidates[0];

		// Pass 1: Strict separation (track + title + artist)
		for (int i = 0; i < deck.Count; i++)
		{
			if (!map.TryGetValue(deck[i], out LibraryItem? item)) continue;
			if (queuedIds.Contains(item.Id)) continue;
			if (queuedTitles.Contains(item.Title.Trim())) continue;
			if (enforceArtistSep && !string.IsNullOrWhiteSpace(item.Artist) && queuedArtists.Contains(item.Artist.Trim())) continue;
			if (IsTrackRecent(item, trackSepCount, trackSepTime, now)) continue;
			if (enforceArtistSep && IsArtistRecent(item.Artist, artistSepTime, now)) continue;

			deck.RemoveAt(i);
			return item;
		}

		// Pass 2: Relax artist separation & halve track cooldown
		for (int i = 0; i < deck.Count; i++)
		{
			if (!map.TryGetValue(deck[i], out LibraryItem? item)) continue;
			if (queuedIds.Contains(item.Id) || queuedTitles.Contains(item.Title.Trim())) continue;
			if (IsTrackRecent(item, Math.Max(1, trackSepCount / 2), TimeSpan.FromMinutes(trackSepTime.TotalMinutes / 2.0), now)) continue;

			deck.RemoveAt(i);
			return item;
		}

		// Pass 3: Exhaustion reset — pick least-recently-played not in queue
		deck.Clear();
		deck.AddRange(candidates.Select(c => c.Id));
		Shuffle(deck);

		LibraryItem? fallback = candidates
			.Where(c => !queuedIds.Contains(c.Id))
			.OrderBy(c => c.LastPlayedAtUtc ?? DateTime.MinValue)
			.ThenBy(c => c.PlayCount)
			.FirstOrDefault();
		if (fallback == null)
		{
			// Everything is queued already: repeat the song whose last slot is furthest away.
			var lastSlot = new Dictionary<int, int>();
			int slot = 0;
			foreach (LibraryItem q in currentlyQueued!) lastSlot[q.Id] = slot++;
			fallback = candidates.MinBy(c => lastSlot[c.Id])!;
		}

		deck.Remove(fallback.Id);
		return fallback;
	}

	private LibraryItem? FindBestFitCandidate(
		List<LibraryItem> candidates,
		HashSet<int> queuedIds,
		HashSet<string> queuedTitles,
		HashSet<string> queuedArtists,
		bool enforceArtistSep,
		int trackSepCount,
		TimeSpan trackSepTime,
		TimeSpan artistSepTime,
		DateTime now,
		double targetSec,
		double maxAllowedSec)
	{
		// Tier 1: strict separation + fits within maxAllowedSec
		LibraryItem? best = null;
		double bestError = double.MaxValue;
		foreach (LibraryItem item in candidates)
		{
			double dur = item.Duration.TotalSeconds;
			if (dur < 20.0 || dur > maxAllowedSec) continue;
			if (queuedIds.Contains(item.Id) || queuedTitles.Contains(item.Title.Trim())) continue;
			if (enforceArtistSep && !string.IsNullOrWhiteSpace(item.Artist) && queuedArtists.Contains(item.Artist.Trim())) continue;
			if (IsTrackRecent(item, trackSepCount, trackSepTime, now)) continue;
			if (enforceArtistSep && IsArtistRecent(item.Artist, artistSepTime, now)) continue;

			double err = Math.Abs(targetSec - dur);
			if (err < bestError)
			{
				bestError = err;
				best = item;
			}
		}
		if (best != null) return best;

		// Tier 2: relaxed cooldown (still never duplicates queued tracks or spills over maxAllowedSec)
		foreach (LibraryItem item in candidates)
		{
			double dur = item.Duration.TotalSeconds;
			if (dur < 20.0 || dur > maxAllowedSec) continue;
			if (queuedIds.Contains(item.Id) || queuedTitles.Contains(item.Title.Trim())) continue;

			double err = Math.Abs(targetSec - dur);
			if (err < bestError)
			{
				bestError = err;
				best = item;
			}
		}
		return best;
	}

	private LibraryItem? FindLookaheadCandidate(
		List<int> deck,
		Dictionary<int, LibraryItem> map,
		HashSet<int> queuedIds,
		HashSet<string> queuedTitles,
		HashSet<string> queuedArtists,
		bool enforceArtistSep,
		int trackSepCount,
		TimeSpan trackSepTime,
		TimeSpan artistSepTime,
		DateTime now,
		double remSec,
		double minDurSec)
	{
		for (int i = 0; i < deck.Count; i++)
		{
			if (!map.TryGetValue(deck[i], out LibraryItem? item)) continue;
			double dur = item.Duration.TotalSeconds;
			if (dur < 20.0) continue;
			double remAfter = remSec - dur;
			bool landsCleanly = remAfter >= minDurSec || (remAfter <= 25.0 && remAfter >= -15.0);
			if (!landsCleanly) continue;

			if (queuedIds.Contains(item.Id) || queuedTitles.Contains(item.Title.Trim())) continue;
			if (enforceArtistSep && !string.IsNullOrWhiteSpace(item.Artist) && queuedArtists.Contains(item.Artist.Trim())) continue;
			if (IsTrackRecent(item, trackSepCount, trackSepTime, now)) continue;
			if (enforceArtistSep && IsArtistRecent(item.Artist, artistSepTime, now)) continue;

			return item;
		}
		return null;
	}

	public static bool IsMusicCandidate(LibraryItem item, AppSettings? settings = null)
	{
		if (settings != null && ImagingPolicyService.IsImagingOrCommercial(item, settings))
		{
			return false;
		}
		if (item.IsSweeperCue || item.IsStationIdCue || item.IsCommercialCue)
		{
			return false;
		}
		return string.Equals(item.Category, "Music", StringComparison.OrdinalIgnoreCase) ||
			   string.Equals(item.Category, "Song", StringComparison.OrdinalIgnoreCase) ||
			   string.Equals(item.Category, "Uncategorized", StringComparison.OrdinalIgnoreCase) ||
			   string.IsNullOrWhiteSpace(item.Category);
	}

	/// <summary>
	/// Resolves the active rotation for the exact local date/time, honoring rich RotationBlocks
	/// (days of week, overnight wrap-around, priority) with seamless fallback to legacy hourly rules and defaults.
	/// </summary>
	public static ActiveRotationInfo ResolveActiveRotation(
		AppSettings settings,
		DateTime localNow,
		IReadOnlyList<Playset>? playsets = null)
	{
		IReadOnlyList<RotationBlock> blocks = GetEffectiveBlocks(settings);
		RotationBlock? winner = FindWinningBlock(blocks, localNow);

		if (winner != null)
		{
			string srcDesc = winner.SourceKind switch
			{
				RotationSourceKind.Playset => ResolvePlaysetLabel(winner.PlaysetId, playsets),
				RotationSourceKind.Category => $"Cat:{winner.SourceValue}",
				RotationSourceKind.Tag => $"#{winner.SourceValue}",
				_ => "All Music"
			};
			string title = string.IsNullOrWhiteSpace(winner.Name) ? srcDesc : $"{winner.Name} ({srcDesc})";
			return new ActiveRotationInfo(
				Tag: winner.SourceKind == RotationSourceKind.Tag ? winner.SourceValue.Trim() : string.Empty,
				Description: $"Rotation: {title} [{winner.StartTime}–{winner.EndTime}]",
				SourceKind: winner.SourceKind,
				SourceValue: winner.SourceValue.Trim(),
				PlaysetId: winner.PlaysetId,
				ColorHex: winner.ColorHex,
				ActiveBlock: winner,
				ArtistSeparationOverrideMinutes: winner.ArtistSeparationOverrideMinutes,
				SweeperMinSongsOverride: winner.SweeperMinSongsOverride,
				SweeperMaxSongsOverride: winner.SweeperMaxSongsOverride);
		}

		// Fallback to default rotation setting
		if (settings.RotationDefaultSourceKind == RotationSourceKind.Playset && settings.RotationDefaultPlaysetId.HasValue)
		{
			string label = ResolvePlaysetLabel(settings.RotationDefaultPlaysetId, playsets);
			return new ActiveRotationInfo(
				Tag: string.Empty,
				Description: $"Rotation: {label} (default)",
				SourceKind: RotationSourceKind.Playset,
				PlaysetId: settings.RotationDefaultPlaysetId);
		}

		string cleanDefault = (settings.AutoDjDefaultTag ?? string.Empty).Trim();
		if (!string.IsNullOrWhiteSpace(cleanDefault))
		{
			RotationSourceKind kind = settings.RotationDefaultSourceKind == RotationSourceKind.Category
				? RotationSourceKind.Category
				: RotationSourceKind.Tag;
			string prefix = kind == RotationSourceKind.Category ? "Cat:" : "#";
			return new ActiveRotationInfo(
				Tag: kind == RotationSourceKind.Tag ? cleanDefault : string.Empty,
				Description: $"Rotation: {prefix}{cleanDefault} (default)",
				SourceKind: kind,
				SourceValue: cleanDefault);
		}

		return new ActiveRotationInfo(string.Empty, "Rotation: All Music (unrestricted)", RotationSourceKind.AllMusic);
	}

	public static List<RotationBlock> GetEffectiveBlocks(AppSettings settings)
	{
		if (settings.RotationBlocks != null && settings.RotationBlocks.Count > 0)
		{
			return settings.RotationBlocks;
		}
		// Auto-migrate legacy semicolon hourly rules if present
		if (!string.IsNullOrWhiteSpace(settings.AutoDjHourlyTagRules))
		{
			return MigrateLegacyHourlyRules(settings.AutoDjHourlyTagRules);
		}
		return new List<RotationBlock>();
	}

	public static List<RotationBlock> MigrateLegacyHourlyRules(string? raw)
	{
		string[] palette = { "#0284C7", "#10B981", "#F59E0B", "#8B5CF6", "#EC4899", "#06B6D4" };
		List<HourlyTagRuleItem> legacy = ParseHourlyTagRules(raw);
		var result = new List<RotationBlock>(legacy.Count);
		for (int i = 0; i < legacy.Count; i++)
		{
			HourlyTagRuleItem r = legacy[i];
			result.Add(new RotationBlock
			{
				Name = string.IsNullOrWhiteSpace(r.Tag) ? $"Block {i + 1}" : r.Tag,
				StartTime = r.StartTime,
				EndTime = r.EndTime,
				DaysMask = RotationDayMask.All,
				SourceKind = RotationSourceKind.Tag,
				SourceValue = r.Tag,
				ColorHex = palette[i % palette.Length],
				Priority = 10,
				Enabled = true
			});
		}
		return result;
	}

	public static RotationBlock? FindWinningBlock(IEnumerable<RotationBlock> blocks, DateTime localNow)
	{
		TimeSpan tod = localNow.TimeOfDay;
		DayOfWeek today = localNow.DayOfWeek;
		DayOfWeek yesterday = localNow.AddDays(-1).DayOfWeek;

		RotationBlock? winner = null;
		foreach (RotationBlock block in blocks)
		{
			if (!block.Enabled) continue;
			if (!IsBlockActiveAt(block, today, yesterday, tod)) continue;
			if (winner == null || block.Priority > winner.Priority)
			{
				winner = block;
			}
		}
		return winner;
	}

	public static bool IsBlockActiveAt(RotationBlock block, DayOfWeek today, DayOfWeek yesterday, TimeSpan localTimeOfDay)
	{
		if (!block.Enabled || block.DaysMask == RotationDayMask.None) return false;
		if (!TryParseRuleTime(block.StartTime, out TimeSpan start) || !TryParseRuleTime(block.EndTime, out TimeSpan end))
		{
			return false;
		}

		// Standard same-day block (e.g. 06:00 -> 12:00, or full-day 00:00 -> 00:00)
		if (end > start)
		{
			return block.DaysMask.HasFlag(RotationBlock.FromDayOfWeek(today)) &&
				   localTimeOfDay >= start && localTimeOfDay < end;
		}
		if (end == start)
		{
			return block.DaysMask.HasFlag(RotationBlock.FromDayOfWeek(today));
		}

		// Overnight block (e.g. 22:00 -> 02:00):
		// - Between 22:00 and 23:59:59, check TODAY's day flag.
		// - Between 00:00 and 01:59:59, check YESTERDAY's day flag!
		if (localTimeOfDay >= start)
		{
			return block.DaysMask.HasFlag(RotationBlock.FromDayOfWeek(today));
		}
		if (localTimeOfDay < end)
		{
			return block.DaysMask.HasFlag(RotationBlock.FromDayOfWeek(yesterday));
		}
		return false;
	}

	/// <summary>
	/// Analyzes 24-hour coverage in 15-minute slots for a given DayOfWeek so the UI can flag gaps &amp; overlaps.
	/// </summary>
	public static RotationCoverageReport AnalyzeCoverage(IEnumerable<RotationBlock> blocks, DayOfWeek day)
	{
		List<RotationBlock> list = blocks.Where(b => b.Enabled).ToList();
		DayOfWeek prevDay = day == DayOfWeek.Sunday ? DayOfWeek.Saturday : day - 1;

		const int slots = 96; // 15-minute resolution
		int coveredSlots = 0;
		var gaps = new List<string>();
		var overlaps = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

		int? gapStartSlot = null;
		for (int s = 0; s < slots; s++)
		{
			TimeSpan probe = TimeSpan.FromMinutes(s * 15 + 1);
			List<RotationBlock> matching = list.Where(b => IsBlockActiveAt(b, day, prevDay, probe)).ToList();

			if (matching.Count > 0)
			{
				coveredSlots++;
				if (gapStartSlot.HasValue)
				{
					gaps.Add($"{FormatSlot(gapStartSlot.Value)}–{FormatSlot(s)}");
					gapStartSlot = null;
				}
				if (matching.Count > 1)
				{
					string names = string.Join(" / ", matching.OrderByDescending(m => m.Priority).Select(m => $"{m.Name}(P{m.Priority})"));
					overlaps.Add(names);
				}
			}
			else if (!gapStartSlot.HasValue)
			{
				gapStartSlot = s;
			}
		}

		if (gapStartSlot.HasValue)
		{
			gaps.Add($"{FormatSlot(gapStartSlot.Value)}–24:00");
		}

		double pct = coveredSlots * 100.0 / slots;
		int activeBlocksForDay = list.Count(b =>
			b.DaysMask.HasFlag(RotationBlock.FromDayOfWeek(day)) ||
			(TryParseRuleTime(b.StartTime, out TimeSpan st) && TryParseRuleTime(b.EndTime, out TimeSpan en) && en < st && b.DaysMask.HasFlag(RotationBlock.FromDayOfWeek(prevDay))));

		string summary = pct >= 99.9
			? $"{day}: 100% 24h covered ({activeBlocksForDay} block(s))" + (overlaps.Count > 0 ? $" • {overlaps.Count} priority overlap(s)" : " • zero gaps")
			: $"{day}: {pct:0}% covered • Default fallback fills: {string.Join(", ", gaps.Take(3))}" + (gaps.Count > 3 ? "..." : "");

		return new RotationCoverageReport(day, pct, activeBlocksForDay, gaps, overlaps.ToList(), summary);
	}

	public static int CountMatchingTracks(
		RotationBlock block,
		IReadOnlyList<LibraryItem> library,
		Func<int, int>? playsetTrackCountLookup = null)
	{
		switch (block.SourceKind)
		{
			case RotationSourceKind.AllMusic:
				return library.Count(i => IsMusicCandidate(i) && i.FileExistsCached);

			case RotationSourceKind.Playset:
				if (block.PlaysetId.HasValue && playsetTrackCountLookup != null)
				{
					return playsetTrackCountLookup(block.PlaysetId.Value);
				}
				return 0;

			case RotationSourceKind.Category:
				if (string.IsNullOrWhiteSpace(block.SourceValue)) return 0;
				string[] cats = block.SourceValue.Split(new[] { ',', ';', '|' }, StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
				return library.Count(i => i.FileExistsCached && cats.Any(c => string.Equals(c, i.Category?.Trim(), StringComparison.OrdinalIgnoreCase)));

			case RotationSourceKind.Tag:
				if (string.IsNullOrWhiteSpace(block.SourceValue)) return 0;
				string[] tags = block.SourceValue.Split(new[] { ',', ';', '|' }, StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries)
					.Select(t => t.ToLowerInvariant()).ToArray();
				return library.Count(i =>
					IsMusicCandidate(i) &&
					i.FileExistsCached &&
					i.Tags.Split(new[] { ',', ';', '|' }, StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries)
						.Any(t => tags.Contains(t.ToLowerInvariant())));

			default:
				return 0;
		}
	}

	public static List<RotationBlock> CreatePresetBlocks(string presetKey)
	{
		return presetKey.ToLowerInvariant() switch
		{
			"broadcast_dayparts" => new List<RotationBlock>
			{
				new RotationBlock { Name = "Morning Drive", StartTime = "06:00", EndTime = "10:00", DaysMask = RotationDayMask.All, SourceKind = RotationSourceKind.Tag, SourceValue = "morning", ColorHex = "#F59E0B", Priority = 10 },
				new RotationBlock { Name = "Midday Workday", StartTime = "10:00", EndTime = "15:00", DaysMask = RotationDayMask.All, SourceKind = RotationSourceKind.Tag, SourceValue = "daytime", ColorHex = "#0284C7", Priority = 10 },
				new RotationBlock { Name = "Afternoon Drive", StartTime = "15:00", EndTime = "19:00", DaysMask = RotationDayMask.All, SourceKind = RotationSourceKind.Tag, SourceValue = "upbeat", ColorHex = "#10B981", Priority = 10 },
				new RotationBlock { Name = "Evening Mix", StartTime = "19:00", EndTime = "23:00", DaysMask = RotationDayMask.All, SourceKind = RotationSourceKind.Tag, SourceValue = "evening", ColorHex = "#8B5CF6", Priority = 10 },
				new RotationBlock { Name = "Overnight Chill", StartTime = "23:00", EndTime = "06:00", DaysMask = RotationDayMask.All, SourceKind = RotationSourceKind.Tag, SourceValue = "chill", ColorHex = "#06B6D4", Priority = 10 }
			},
			"weekday_weekend" => new List<RotationBlock>
			{
				new RotationBlock { Name = "Weekday Workday", StartTime = "06:00", EndTime = "18:00", DaysMask = RotationDayMask.Weekdays, SourceKind = RotationSourceKind.Tag, SourceValue = "daytime", ColorHex = "#0284C7", Priority = 10 },
				new RotationBlock { Name = "Weekday Nights", StartTime = "18:00", EndTime = "06:00", DaysMask = RotationDayMask.Weekdays, SourceKind = RotationSourceKind.Tag, SourceValue = "night", ColorHex = "#8B5CF6", Priority = 10 },
				new RotationBlock { Name = "Friday Night Party", StartTime = "20:00", EndTime = "02:00", DaysMask = RotationDayMask.Friday | RotationDayMask.Saturday, SourceKind = RotationSourceKind.Tag, SourceValue = "party", ColorHex = "#EC4899", Priority = 25 },
				new RotationBlock { Name = "Weekend Vibes", StartTime = "06:00", EndTime = "20:00", DaysMask = RotationDayMask.Weekends, SourceKind = RotationSourceKind.Tag, SourceValue = "weekend", ColorHex = "#10B981", Priority = 15 },
				new RotationBlock { Name = "Sunday Late Chill", StartTime = "20:00", EndTime = "06:00", DaysMask = RotationDayMask.Sunday, SourceKind = RotationSourceKind.Tag, SourceValue = "chill", ColorHex = "#06B6D4", Priority = 15 }
			},
			"all_music_24h" => new List<RotationBlock>
			{
				new RotationBlock { Name = "24/7 Main Music Rotation", StartTime = "00:00", EndTime = "00:00", DaysMask = RotationDayMask.All, SourceKind = RotationSourceKind.AllMusic, SourceValue = string.Empty, ColorHex = "#0284C7", Priority = 10 }
			},
			_ => new List<RotationBlock>()
		};
	}

	// Legacy HourlyTagRule helpers preserved for backward compatibility
	public static List<HourlyTagRuleItem> ParseHourlyTagRules(string? raw)
	{
		var list = new List<HourlyTagRuleItem>();
		if (string.IsNullOrWhiteSpace(raw)) return list;

		string[] lines = raw.Split(new[] { "\r\n", "\n", ";" }, StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
		foreach (string line in lines)
		{
			string[] parts = line.Split('=', 2, StringSplitOptions.TrimEntries);
			if (parts.Length != 2 || string.IsNullOrWhiteSpace(parts[1])) continue;
			string[] range = parts[0].Split('-', 2, StringSplitOptions.TrimEntries);
			if (range.Length != 2) continue;
			if (TryParseRuleTime(range[0], out TimeSpan s) && TryParseRuleTime(range[1], out TimeSpan e))
			{
				list.Add(new HourlyTagRuleItem
				{
					StartTime = $"{(int)s.TotalHours:00}:{s.Minutes:00}",
					EndTime = $"{(int)e.TotalHours:00}:{e.Minutes:00}",
					Tag = parts[1].Trim()
				});
			}
		}
		return list;
	}

	public static string SerializeHourlyTagRules(IEnumerable<HourlyTagRuleItem> rules)
	{
		return string.Join("; ", rules
			.Where(r => !string.IsNullOrWhiteSpace(r.Tag))
			.Select(r => $"{r.StartTime.Trim()}-{r.EndTime.Trim()}={r.Tag.Trim()}"));
	}

	public static ActiveRotationInfo GetActiveRotation(string? hourlyRulesRaw, string? defaultTag, TimeSpan localTimeOfDay)
	{
		foreach (HourlyTagRuleItem rule in ParseHourlyTagRules(hourlyRulesRaw))
		{
			if (TryParseRuleTime(rule.StartTime, out TimeSpan start) &&
				TryParseRuleTime(rule.EndTime, out TimeSpan end) &&
				IsTimeInRule(localTimeOfDay, start, end))
			{
				return new ActiveRotationInfo(rule.Tag, $"Rotation: {rule.Tag} ({rule.StartTime}-{rule.EndTime})", RotationSourceKind.Tag, rule.Tag);
			}
		}

		string cleanDefault = (defaultTag ?? string.Empty).Trim();
		if (!string.IsNullOrWhiteSpace(cleanDefault))
		{
			return new ActiveRotationInfo(cleanDefault, $"Rotation: {cleanDefault} (default)", RotationSourceKind.Tag, cleanDefault);
		}
		return new ActiveRotationInfo(string.Empty, "Rotation: unrestricted", RotationSourceKind.AllMusic);
	}

	public static DateTime GetNextTopOfHourTarget(DateTime localNow, int targetMinute)
	{
		int min = Math.Clamp(targetMinute, 0, 59);
		DateTime candidate = new DateTime(localNow.Year, localNow.Month, localNow.Day, localNow.Hour, min, 0);
		if (candidate <= localNow)
		{
			candidate = candidate.AddHours(1);
		}
		return candidate;
	}

	public static bool TryParseRuleTime(string? text, out TimeSpan value)
	{
		value = TimeSpan.Zero;
		if (string.IsNullOrWhiteSpace(text)) return false;
		text = text.Trim();
		if (text == "24:00")
		{
			value = TimeSpan.Zero;
			return true;
		}
		if (int.TryParse(text, out int hour) && hour >= 0 && hour <= 24)
		{
			value = TimeSpan.FromHours(hour == 24 ? 0 : hour);
			return true;
		}
		if (TimeSpan.TryParse(text, out TimeSpan parsed) && parsed >= TimeSpan.Zero && parsed < TimeSpan.FromHours(24))
		{
			value = parsed;
			return true;
		}
		return false;
	}

	private static string ResolvePlaysetLabel(int? playsetId, IReadOnlyList<Playset>? playsets)
	{
		if (playsetId.HasValue && playsets != null)
		{
			Playset? ps = playsets.FirstOrDefault(p => p.Id == playsetId.Value);
			if (ps != null) return $"Playset '{ps.Name}'";
		}
		return playsetId.HasValue ? $"Playset #{playsetId.Value}" : "Playset";
	}

	private static string FormatSlot(int slot)
	{
		int totalMin = slot * 15;
		return $"{totalMin / 60:00}:{totalMin % 60:00}";
	}

	private static bool IsTimeInRule(TimeSpan now, TimeSpan start, TimeSpan end)
	{
		if (end > start) return now >= start && now < end;
		return now >= start || now < end;
	}

	private bool IsTrackRecent(LibraryItem item, int maxRecentCount, TimeSpan minTime, DateTime now)
	{
		if (item.Id > 0 && _recentPlayedItemIds.Reverse().Take(maxRecentCount).Contains(item.Id)) return true;
		if (minTime > TimeSpan.Zero && item.LastPlayedAtUtc.HasValue && (now - item.LastPlayedAtUtc.Value) < minTime) return true;
		if (minTime > TimeSpan.Zero && !string.IsNullOrWhiteSpace(item.Title))
		{
			string t = item.Title.Trim();
			if (_recentTitles.Any(x => string.Equals(x.Title, t, StringComparison.OrdinalIgnoreCase) && (now - x.PlayedAtUtc) < minTime))
			{
				return true;
			}
		}
		return false;
	}

	private bool IsArtistRecent(string? artist, TimeSpan minTime, DateTime now)
	{
		if (string.IsNullOrWhiteSpace(artist) || minTime <= TimeSpan.Zero) return false;
		string a = artist.Trim();
		return _recentArtists.Any(x => string.Equals(x.Artist, a, StringComparison.OrdinalIgnoreCase) && (now - x.PlayedAtUtc) < minTime);
	}

	private void Shuffle<T>(IList<T> list)
	{
		for (int i = list.Count - 1; i > 0; i--)
		{
			int j = _random.Next(i + 1);
			(list[i], list[j]) = (list[j], list[i]);
		}
	}
}
