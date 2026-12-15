use chrono::{DateTime, Datelike, Duration as ChronoDuration, NaiveDateTime, Timelike, Utc, Weekday};
use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::SeedableRng;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use crate::models::{
    AppSettings, HourlyTagRuleItem, LibraryItem, Playset, RotationBlock, RotationCoverageReport,
    RotationDayMask, RotationSourceKind,
};
use crate::services::imaging_policy::ImagingPolicyService;

#[derive(Debug, Clone)]
pub struct ActiveRotationInfo {
    pub tag: String,
    pub description: String,
    pub source_kind: RotationSourceKind,
    pub source_value: String,
    pub playset_id: Option<i32>,
    pub color_hex: String,
    pub active_block: Option<RotationBlock>,
    pub artist_separation_override_minutes: Option<i32>,
    pub sweeper_min_songs_override: Option<i32>,
    pub sweeper_max_songs_override: Option<i32>,
}

impl ActiveRotationInfo {
    pub fn identity_key(&self) -> String {
        if let Some(b) = &self.active_block {
            return format!("block:{}", b.id);
        }
        format!(
            "{:?}:{}:{}",
            self.source_kind,
            self.source_value.to_ascii_lowercase(),
            self.playset_id.unwrap_or(0)
        )
    }
}

/// Broadcast anti-repeat rotation engine, rich daypart RotationBlock resolver,
/// 24-hour coverage/gap analyzer, presets, and 59:59 hour back-timing engine.
pub struct RotationService {
    rng: StdRng,
    rotation_decks: HashMap<String, Vec<i32>>,
    recent_played_item_ids: VecDeque<i32>,
    recent_artists: VecDeque<(String, DateTime<Utc>)>,
    recent_titles: VecDeque<(String, DateTime<Utc>)>,
}

impl Default for RotationService {
    fn default() -> Self {
        Self::new(None)
    }
}

impl RotationService {
    pub fn new(seed: Option<u64>) -> Self {
        let rng = match seed {
            Some(s) => StdRng::seed_from_u64(s),
            None => StdRng::from_entropy(),
        };
        Self {
            rng,
            rotation_decks: HashMap::new(),
            recent_played_item_ids: VecDeque::new(),
            recent_artists: VecDeque::new(),
            recent_titles: VecDeque::new(),
        }
    }

    pub fn reset_decks(&mut self) {
        self.rotation_decks.clear();
    }

    pub fn record_played(&mut self, item: &LibraryItem, utc_now: Option<DateTime<Utc>>) {
        let now = utc_now.unwrap_or_else(Utc::now);
        if item.id > 0 {
            self.recent_played_item_ids.push_back(item.id);
            while self.recent_played_item_ids.len() > 250 {
                self.recent_played_item_ids.pop_front();
            }
        }
        if !item.artist.trim().is_empty() {
            self.recent_artists
                .push_back((item.artist.trim().to_string(), now));
            while self.recent_artists.len() > 60 {
                self.recent_artists.pop_front();
            }
        }
        if !item.title.trim().is_empty() {
            self.recent_titles
                .push_back((item.title.trim().to_string(), now));
            while self.recent_titles.len() > 60 {
                self.recent_titles.pop_front();
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pick_track_for_rotation(
        &mut self,
        library: &[LibraryItem],
        settings: &AppSettings,
        rotation: &ActiveRotationInfo,
        resolved_playset_tracks: Option<&[LibraryItem]>,
        currently_queued: Option<&[LibraryItem]>,
        utc_now: Option<DateTime<Utc>>,
        remaining_to_hour_end: Option<Duration>,
        strict_no_hour_spillover: bool,
    ) -> Option<LibraryItem> {
        let mut effective_settings = settings.clone();
        if let Some(ov) = rotation.artist_separation_override_minutes {
            effective_settings.auto_dj_artist_separation_minutes = ov;
        }

        match rotation.source_kind {
            RotationSourceKind::Playset => {
                if let Some(tracks) = resolved_playset_tracks {
                    if !tracks.is_empty() {
                        let pool_key = format!("playset:{}", rotation.playset_id.unwrap_or(0));
                        let non_imaging: Vec<LibraryItem> = tracks
                            .iter()
                            .filter(|i| {
                                !ImagingPolicyService::is_imaging_or_commercial(
                                    Some(*i),
                                    &effective_settings,
                                )
                            })
                            .cloned()
                            .collect();
                        let pool = if !non_imaging.is_empty() {
                            non_imaging
                        } else {
                            tracks.to_vec()
                        };
                        return self.pick_from_candidate_pool(
                            pool,
                            &pool_key,
                            &effective_settings,
                            currently_queued,
                            utc_now,
                            remaining_to_hour_end,
                            strict_no_hour_spillover,
                        );
                    }
                }
                self.pick_next_track(
                    library,
                    &effective_settings,
                    None,
                    None,
                    currently_queued,
                    utc_now,
                    remaining_to_hour_end,
                    strict_no_hour_spillover,
                )
            }
            RotationSourceKind::Category => {
                if !rotation.source_value.trim().is_empty() {
                    let cats: Vec<String> = rotation
                        .source_value
                        .split([',', ';', '|'])
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let picked = self.pick_next_track(
                        library,
                        &effective_settings,
                        Some(&cats),
                        None,
                        currently_queued,
                        utc_now,
                        remaining_to_hour_end,
                        strict_no_hour_spillover,
                    );
                    if picked.is_some() || strict_no_hour_spillover {
                        return picked;
                    }
                }
                self.pick_next_track(
                    library,
                    &effective_settings,
                    None,
                    None,
                    currently_queued,
                    utc_now,
                    remaining_to_hour_end,
                    strict_no_hour_spillover,
                )
            }
            RotationSourceKind::Tag => {
                let tag = if rotation.source_value.trim().is_empty() {
                    None
                } else {
                    Some(rotation.source_value.as_str())
                };
                self.pick_next_track(
                    library,
                    &effective_settings,
                    None,
                    tag,
                    currently_queued,
                    utc_now,
                    remaining_to_hour_end,
                    strict_no_hour_spillover,
                )
            }
            RotationSourceKind::AllMusic => self.pick_next_track(
                library,
                &effective_settings,
                None,
                None,
                currently_queued,
                utc_now,
                remaining_to_hour_end,
                strict_no_hour_spillover,
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pick_next_track(
        &mut self,
        library: &[LibraryItem],
        settings: &AppSettings,
        preferred_categories: Option<&[String]>,
        tag: Option<&str>,
        currently_queued: Option<&[LibraryItem]>,
        utc_now: Option<DateTime<Utc>>,
        remaining_to_hour_end: Option<Duration>,
        strict_no_hour_spillover: bool,
    ) -> Option<LibraryItem> {
        let (candidates, pool_key): (Vec<LibraryItem>, String) =
            if let Some(tag_str) = tag.filter(|t| !t.trim().is_empty()) {
                let mut target_tags: Vec<String> = tag_str
                    .split([',', ';', '|'])
                    .map(|t| t.trim().to_ascii_lowercase())
                    .filter(|t| !t.is_empty())
                    .collect();
                target_tags.sort();
                let mut key = format!("tag:{}", target_tags.join(","));
                let mut cands: Vec<LibraryItem> = library
                    .iter()
                    .filter(|item| {
                        Self::is_music_candidate(item, Some(settings))
                            && item
                                .tags
                                .split([',', ';', '|'])
                                .map(|t| t.trim().to_ascii_lowercase())
                                .any(|t| target_tags.contains(&t))
                    })
                    .cloned()
                    .collect();
                if cands.is_empty() {
                    key = "cat:music_fallback".to_string();
                    cands = library
                        .iter()
                        .filter(|item| Self::is_music_candidate(item, Some(settings)))
                        .cloned()
                        .collect();
                }
                (cands, key)
            } else if let Some(cats) = preferred_categories.filter(|c| !c.is_empty()) {
                let mut normalized: Vec<String> = cats
                    .iter()
                    .map(|c| c.trim().to_ascii_lowercase())
                    .filter(|c| !c.is_empty())
                    .collect();
                normalized.sort();
                let key = format!("cat:{}", normalized.join(","));
                let explicitly_requested_imaging = normalized.iter().any(|c| {
                    matches!(
                        c.as_str(),
                        "commercial"
                            | "commercials"
                            | "ad"
                            | "ads"
                            | "promo"
                            | "sweeper"
                            | "sweep"
                            | "jingle"
                            | "stationid"
                            | "station id"
                            | "id"
                    )
                });
                let cands: Vec<LibraryItem> = library
                    .iter()
                    .filter(|item| {
                        let cat = item.category.trim().to_ascii_lowercase();
                        normalized.contains(&cat)
                            && (explicitly_requested_imaging
                                || !ImagingPolicyService::is_imaging_or_commercial(
                                    Some(*item),
                                    settings,
                                ))
                    })
                    .cloned()
                    .collect();
                (cands, key)
            } else {
                let cands: Vec<LibraryItem> = library
                    .iter()
                    .filter(|item| Self::is_music_candidate(item, Some(settings)))
                    .cloned()
                    .collect();
                (cands, "cat:music_default".to_string())
            };

        self.pick_from_candidate_pool(
            candidates,
            &pool_key,
            settings,
            currently_queued,
            utc_now,
            remaining_to_hour_end,
            strict_no_hour_spillover,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn pick_from_candidate_pool(
        &mut self,
        mut candidates: Vec<LibraryItem>,
        pool_key: &str,
        settings: &AppSettings,
        currently_queued: Option<&[LibraryItem]>,
        utc_now: Option<DateTime<Utc>>,
        remaining_to_hour_end: Option<Duration>,
        strict_no_hour_spillover: bool,
    ) -> Option<LibraryItem> {
        if candidates.is_empty() {
            return None;
        }

        let available: Vec<LibraryItem> = candidates
            .iter()
            .filter(|c| c.file_exists_cached)
            .cloned()
            .collect();
        if !available.is_empty() {
            candidates = available;
        }

        let mut queued_ids = HashSet::new();
        let mut queued_artists = HashSet::new();
        let mut queued_titles = HashSet::new();
        if let Some(q_list) = currently_queued {
            for q in q_list {
                if q.id > 0 {
                    queued_ids.insert(q.id);
                }
                if !q.artist.trim().is_empty() {
                    queued_artists.insert(q.artist.trim().to_ascii_lowercase());
                }
                if !q.title.trim().is_empty() {
                    queued_titles.insert(q.title.trim().to_ascii_lowercase());
                }
            }
        }

        let now = utc_now.unwrap_or_else(Utc::now);
        let track_sep_count = ((candidates.len() as f64 * 0.75) as usize).max(1);
        let track_sep_time = ChronoDuration::hours(settings.auto_dj_track_separation_hours.max(0) as i64);
        let artist_sep_time =
            ChronoDuration::minutes(settings.auto_dj_artist_separation_minutes.max(0) as i64);

        let distinct_artists: HashSet<String> = candidates
            .iter()
            .filter(|c| !c.artist.trim().is_empty())
            .map(|c| c.artist.trim().to_ascii_lowercase())
            .collect();
        let enforce_artist_sep =
            settings.auto_dj_artist_separation_minutes > 0 && distinct_artists.len() > 2;

        let candidate_ids: HashSet<i32> = candidates.iter().map(|c| c.id).collect();
        let pool_key_lower = pool_key.to_ascii_lowercase();
        let mut deck = self.rotation_decks.remove(&pool_key_lower).unwrap_or_default();
        deck.retain(|id| candidate_ids.contains(id));
        if deck.is_empty() {
            deck.extend(candidates.iter().map(|c| c.id));
            deck.shuffle(&mut self.rng);
        }

        let mut map: HashMap<i32, LibraryItem> = HashMap::with_capacity(candidates.len());
        for c in &candidates {
            map.entry(c.id).or_insert_with(|| c.clone());
        }

        // Broadcast Hour Back-Timing (<= 9.5 min left to XX:59:59)
        if let Some(rem) = remaining_to_hour_end {
            let rem_sec = rem.as_secs_f64().max(0.0);
            if rem_sec <= 9.5 * 60.0 {
                let min_dur_sec = candidates
                    .iter()
                    .map(|c| c.duration_seconds())
                    .filter(|&d| d >= 30.0)
                    .fold(f64::INFINITY, f64::min);
                let min_dur_sec = if min_dur_sec.is_finite() {
                    min_dur_sec
                } else {
                    180.0
                };

                if rem_sec <= 330.0 {
                    let max_allowed_sec = if strict_no_hour_spillover {
                        rem_sec + 15.0
                    } else {
                        rem_sec + 45.0
                    };
                    if let Some(best_fit) = self.find_best_fit_candidate(
                        &candidates,
                        &queued_ids,
                        &queued_titles,
                        &queued_artists,
                        enforce_artist_sep,
                        track_sep_count,
                        track_sep_time,
                        artist_sep_time,
                        now,
                        rem_sec,
                        max_allowed_sec,
                    ) {
                        if let Some(pos) = deck.iter().position(|&id| id == best_fit.id) {
                            deck.remove(pos);
                        }
                        self.rotation_decks.insert(pool_key_lower, deck);
                        return Some(best_fit);
                    }
                    if strict_no_hour_spillover {
                        self.rotation_decks.insert(pool_key_lower, deck);
                        return None;
                    }
                } else if let Some(lookahead) = self.find_lookahead_candidate(
                    &deck,
                    &map,
                    &queued_ids,
                    &queued_titles,
                    &queued_artists,
                    enforce_artist_sep,
                    track_sep_count,
                    track_sep_time,
                    artist_sep_time,
                    now,
                    rem_sec,
                    min_dur_sec,
                ) {
                    if let Some(pos) = deck.iter().position(|&id| id == lookahead.id) {
                        deck.remove(pos);
                    }
                    self.rotation_decks.insert(pool_key_lower, deck);
                    return Some(lookahead);
                }
            }
        }

        if candidates.len() == 1 {
            self.rotation_decks.insert(pool_key_lower, deck);
            return Some(candidates[0].clone());
        }

        // Pass 1: Strict separation
        for i in 0..deck.len() {
            if let Some(item) = map.get(&deck[i]) {
                if queued_ids.contains(&item.id) {
                    continue;
                }
                if queued_titles.contains(&item.title.trim().to_ascii_lowercase()) {
                    continue;
                }
                if enforce_artist_sep
                    && !item.artist.trim().is_empty()
                    && queued_artists.contains(&item.artist.trim().to_ascii_lowercase())
                {
                    continue;
                }
                if self.is_track_recent(item, track_sep_count, track_sep_time, now) {
                    continue;
                }
                if enforce_artist_sep && self.is_artist_recent(&item.artist, artist_sep_time, now) {
                    continue;
                }
                let picked = item.clone();
                deck.remove(i);
                self.rotation_decks.insert(pool_key_lower, deck);
                return Some(picked);
            }
        }

        // Pass 2: Relax artist separation & halve track cooldown
        let half_count = (track_sep_count / 2).max(1);
        let half_time = ChronoDuration::seconds(track_sep_time.num_seconds() / 2);
        for i in 0..deck.len() {
            if let Some(item) = map.get(&deck[i]) {
                if queued_ids.contains(&item.id)
                    || queued_titles.contains(&item.title.trim().to_ascii_lowercase())
                {
                    continue;
                }
                if self.is_track_recent(item, half_count, half_time, now) {
                    continue;
                }
                let picked = item.clone();
                deck.remove(i);
                self.rotation_decks.insert(pool_key_lower, deck);
                return Some(picked);
            }
        }

        // Pass 3: Exhaustion reset
        deck.clear();
        deck.extend(candidates.iter().map(|c| c.id));
        deck.shuffle(&mut self.rng);

        let mut non_queued: Vec<&LibraryItem> = candidates
            .iter()
            .filter(|c| !queued_ids.contains(&c.id))
            .collect();
        non_queued.sort_by(|a, b| {
            a.last_played_at_utc
                .cmp(&b.last_played_at_utc)
                .then_with(|| a.play_count.cmp(&b.play_count))
        });

        let fallback = non_queued
            .first()
            .map(|i| (*i).clone())
            .unwrap_or_else(|| candidates[0].clone());
        if let Some(pos) = deck.iter().position(|&id| id == fallback.id) {
            deck.remove(pos);
        }
        self.rotation_decks.insert(pool_key_lower, deck);
        Some(fallback)
    }

    #[allow(clippy::too_many_arguments)]
    fn find_best_fit_candidate(
        &self,
        candidates: &[LibraryItem],
        queued_ids: &HashSet<i32>,
        queued_titles: &HashSet<String>,
        queued_artists: &HashSet<String>,
        enforce_artist_sep: bool,
        track_sep_count: usize,
        track_sep_time: ChronoDuration,
        artist_sep_time: ChronoDuration,
        now: DateTime<Utc>,
        target_sec: f64,
        max_allowed_sec: f64,
    ) -> Option<LibraryItem> {
        let mut best: Option<LibraryItem> = None;
        let mut best_err = f64::MAX;

        for item in candidates {
            let dur = item.duration_seconds();
            if dur < 20.0 || dur > max_allowed_sec {
                continue;
            }
            if queued_ids.contains(&item.id)
                || queued_titles.contains(&item.title.trim().to_ascii_lowercase())
            {
                continue;
            }
            if enforce_artist_sep
                && !item.artist.trim().is_empty()
                && queued_artists.contains(&item.artist.trim().to_ascii_lowercase())
            {
                continue;
            }
            if self.is_track_recent(item, track_sep_count, track_sep_time, now) {
                continue;
            }
            if enforce_artist_sep && self.is_artist_recent(&item.artist, artist_sep_time, now) {
                continue;
            }
            let err = (target_sec - dur).abs();
            if err < best_err {
                best_err = err;
                best = Some(item.clone());
            }
        }
        if best.is_some() {
            return best;
        }

        for item in candidates {
            let dur = item.duration_seconds();
            if dur < 20.0 || dur > max_allowed_sec {
                continue;
            }
            if queued_ids.contains(&item.id)
                || queued_titles.contains(&item.title.trim().to_ascii_lowercase())
            {
                continue;
            }
            let err = (target_sec - dur).abs();
            if err < best_err {
                best_err = err;
                best = Some(item.clone());
            }
        }
        best
    }

    #[allow(clippy::too_many_arguments)]
    fn find_lookahead_candidate(
        &self,
        deck: &[i32],
        map: &HashMap<i32, LibraryItem>,
        queued_ids: &HashSet<i32>,
        queued_titles: &HashSet<String>,
        queued_artists: &HashSet<String>,
        enforce_artist_sep: bool,
        track_sep_count: usize,
        track_sep_time: ChronoDuration,
        artist_sep_time: ChronoDuration,
        now: DateTime<Utc>,
        rem_sec: f64,
        min_dur_sec: f64,
    ) -> Option<LibraryItem> {
        for id in deck {
            let Some(item) = map.get(id) else { continue };
            let dur = item.duration_seconds();
            if dur < 20.0 {
                continue;
            }
            let rem_after = rem_sec - dur;
            let lands_cleanly = rem_after >= min_dur_sec || (-15.0..=25.0).contains(&rem_after);
            if !lands_cleanly {
                continue;
            }
            if queued_ids.contains(&item.id)
                || queued_titles.contains(&item.title.trim().to_ascii_lowercase())
            {
                continue;
            }
            if enforce_artist_sep
                && !item.artist.trim().is_empty()
                && queued_artists.contains(&item.artist.trim().to_ascii_lowercase())
            {
                continue;
            }
            if self.is_track_recent(item, track_sep_count, track_sep_time, now) {
                continue;
            }
            if enforce_artist_sep && self.is_artist_recent(&item.artist, artist_sep_time, now) {
                continue;
            }
            return Some(item.clone());
        }
        None
    }

    fn is_track_recent(
        &self,
        item: &LibraryItem,
        sep_count: usize,
        sep_time: ChronoDuration,
        now: DateTime<Utc>,
    ) -> bool {
        if item.id > 0 {
            let tail_start = self.recent_played_item_ids.len().saturating_sub(sep_count);
            if self
                .recent_played_item_ids
                .iter()
                .skip(tail_start)
                .any(|&id| id == item.id)
            {
                return true;
            }
        }
        if sep_time > ChronoDuration::zero() {
            if let Some(lp) = item.last_played_at_utc {
                if now - lp < sep_time {
                    return true;
                }
            }
        }
        let title_lower = item.title.trim().to_ascii_lowercase();
        if !title_lower.is_empty() && sep_time > ChronoDuration::zero() {
            for (t, played_at) in &self.recent_titles {
                if t.eq_ignore_ascii_case(&title_lower) && (now - *played_at) < sep_time {
                    return true;
                }
            }
        }
        false
    }

    fn is_artist_recent(&self, artist: &str, sep_time: ChronoDuration, now: DateTime<Utc>) -> bool {
        let trimmed = artist.trim();
        if trimmed.is_empty() || sep_time <= ChronoDuration::zero() {
            return false;
        }
        self.recent_artists
            .iter()
            .any(|(a, played_at)| a.eq_ignore_ascii_case(trimmed) && (now - *played_at) < sep_time)
    }

    pub fn is_music_candidate(item: &LibraryItem, settings: Option<&AppSettings>) -> bool {
        if let Some(s) = settings {
            if ImagingPolicyService::is_imaging_or_commercial(Some(item), s) {
                return false;
            }
        }
        if item.is_sweeper_cue() || item.is_station_id_cue() || item.is_commercial_cue() {
            return false;
        }
        let c = item.category.trim();
        c.is_empty()
            || c.eq_ignore_ascii_case("Music")
            || c.eq_ignore_ascii_case("Song")
            || c.eq_ignore_ascii_case("Uncategorized")
    }

    pub fn resolve_active_rotation(
        settings: &AppSettings,
        local_now: NaiveDateTime,
        playsets: Option<&[Playset]>,
    ) -> ActiveRotationInfo {
        let blocks = Self::get_effective_blocks(settings);
        if let Some(winner) = Self::find_winning_block(&blocks, local_now) {
            let src_desc = match winner.source_kind {
                RotationSourceKind::Playset => resolve_playset_label(winner.playset_id, playsets),
                RotationSourceKind::Category => format!("Cat:{}", winner.source_value),
                RotationSourceKind::Tag => format!("#{}", winner.source_value),
                RotationSourceKind::AllMusic => "All Music".to_string(),
            };
            let title = if winner.name.trim().is_empty() {
                src_desc
            } else {
                format!("{} ({src_desc})", winner.name)
            };
            return ActiveRotationInfo {
                tag: if winner.source_kind == RotationSourceKind::Tag {
                    winner.source_value.trim().to_string()
                } else {
                    String::new()
                },
                description: format!("Rotation: {title} [{}–{}]", winner.start_time, winner.end_time),
                source_kind: winner.source_kind,
                source_value: winner.source_value.trim().to_string(),
                playset_id: winner.playset_id,
                color_hex: winner.color_hex.clone(),
                active_block: Some(winner.clone()),
                artist_separation_override_minutes: winner.artist_separation_override_minutes,
                sweeper_min_songs_override: winner.sweeper_min_songs_override,
                sweeper_max_songs_override: winner.sweeper_max_songs_override,
            };
        }

        if settings.rotation_default_source_kind == RotationSourceKind::Playset
            && settings.rotation_default_playset_id.is_some()
        {
            let label = resolve_playset_label(settings.rotation_default_playset_id, playsets);
            return ActiveRotationInfo {
                tag: String::new(),
                description: format!("Rotation: {label} (default)"),
                source_kind: RotationSourceKind::Playset,
                source_value: String::new(),
                playset_id: settings.rotation_default_playset_id,
                color_hex: "#0284C7".to_string(),
                active_block: None,
                artist_separation_override_minutes: None,
                sweeper_min_songs_override: None,
                sweeper_max_songs_override: None,
            };
        }

        let clean_default = settings.auto_dj_default_tag.trim();
        if !clean_default.is_empty() {
            let kind = if settings.rotation_default_source_kind == RotationSourceKind::Category {
                RotationSourceKind::Category
            } else {
                RotationSourceKind::Tag
            };
            let prefix = if kind == RotationSourceKind::Category {
                "Cat:"
            } else {
                "#"
            };
            return ActiveRotationInfo {
                tag: if kind == RotationSourceKind::Tag {
                    clean_default.to_string()
                } else {
                    String::new()
                },
                description: format!("Rotation: {prefix}{clean_default} (default)"),
                source_kind: kind,
                source_value: clean_default.to_string(),
                playset_id: None,
                color_hex: "#0284C7".to_string(),
                active_block: None,
                artist_separation_override_minutes: None,
                sweeper_min_songs_override: None,
                sweeper_max_songs_override: None,
            };
        }

        ActiveRotationInfo {
            tag: String::new(),
            description: "Rotation: All Music (unrestricted)".to_string(),
            source_kind: RotationSourceKind::AllMusic,
            source_value: String::new(),
            playset_id: None,
            color_hex: "#0284C7".to_string(),
            active_block: None,
            artist_separation_override_minutes: None,
            sweeper_min_songs_override: None,
            sweeper_max_songs_override: None,
        }
    }

    pub fn get_effective_blocks(settings: &AppSettings) -> Vec<RotationBlock> {
        if !settings.rotation_blocks.is_empty() {
            return settings.rotation_blocks.clone();
        }
        if !settings.auto_dj_hourly_tag_rules.trim().is_empty() {
            return Self::migrate_legacy_hourly_rules(&settings.auto_dj_hourly_tag_rules);
        }
        Vec::new()
    }

    pub fn migrate_legacy_hourly_rules(raw: &str) -> Vec<RotationBlock> {
        let palette = [
            "#0284C7", "#10B981", "#F59E0B", "#8B5CF6", "#EC4899", "#06B6D4",
        ];
        Self::parse_hourly_tag_rules(raw)
            .into_iter()
            .enumerate()
            .map(|(i, r)| RotationBlock {
                name: if r.tag.trim().is_empty() {
                    format!("Block {}", i + 1)
                } else {
                    r.tag.clone()
                },
                start_time: r.start_time,
                end_time: r.end_time,
                days_mask: RotationDayMask::ALL,
                source_kind: RotationSourceKind::Tag,
                source_value: r.tag,
                color_hex: palette[i % palette.len()].to_string(),
                priority: 10,
                enabled: true,
                ..Default::default()
            })
            .collect()
    }

    pub fn find_winning_block(
        blocks: &[RotationBlock],
        local_now: NaiveDateTime,
    ) -> Option<RotationBlock> {
        let tod_secs = (local_now.hour() * 3600 + local_now.minute() * 60 + local_now.second()) as i64;
        let today = local_now.weekday();
        let yesterday = (local_now - ChronoDuration::days(1)).weekday();

        let mut winner: Option<&RotationBlock> = None;
        for block in blocks {
            if !block.enabled {
                continue;
            }
            if !Self::is_block_active_at(block, today, yesterday, tod_secs) {
                continue;
            }
            if winner.map(|w| block.priority > w.priority).unwrap_or(true) {
                winner = Some(block);
            }
        }
        winner.cloned()
    }

    pub fn is_block_active_at(
        block: &RotationBlock,
        today: Weekday,
        yesterday: Weekday,
        local_tod_secs: i64,
    ) -> bool {
        if !block.enabled || block.days_mask == RotationDayMask::NONE {
            return false;
        }
        let (Some(start), Some(end)) = (
            Self::try_parse_rule_time_secs(&block.start_time),
            Self::try_parse_rule_time_secs(&block.end_time),
        ) else {
            return false;
        };

        if end > start {
            return block.days_mask.contains(RotationDayMask::from_weekday(today))
                && local_tod_secs >= start
                && local_tod_secs < end;
        }
        if end == start {
            return block.days_mask.contains(RotationDayMask::from_weekday(today));
        }

        // Overnight block (e.g., 22:00 -> 02:00)
        if local_tod_secs >= start {
            return block.days_mask.contains(RotationDayMask::from_weekday(today));
        }
        if local_tod_secs < end {
            return block
                .days_mask
                .contains(RotationDayMask::from_weekday(yesterday));
        }
        false
    }

    pub fn analyze_coverage(blocks: &[RotationBlock], day: Weekday) -> RotationCoverageReport {
        let list: Vec<&RotationBlock> = blocks.iter().filter(|b| b.enabled).collect();
        let prev_day = day.pred();

        const SLOTS: usize = 96; // 15-minute resolution
        let mut covered_slots = 0usize;
        let mut gaps = Vec::new();
        let mut overlaps_seen = HashSet::new();
        let mut overlaps = Vec::new();

        let mut gap_start_slot: Option<usize> = None;
        for s in 0..SLOTS {
            let probe_secs = (s * 15 + 1) as i64 * 60;
            let mut matching: Vec<&RotationBlock> = list
                .iter()
                .copied()
                .filter(|b| Self::is_block_active_at(b, day, prev_day, probe_secs))
                .collect();

            if !matching.is_empty() {
                covered_slots += 1;
                if let Some(gs) = gap_start_slot.take() {
                    gaps.push(format!("{}–{}", format_slot(gs), format_slot(s)));
                }
                if matching.len() > 1 {
                    matching.sort_by(|a, b| b.priority.cmp(&a.priority));
                    let names = matching
                        .iter()
                        .map(|m| format!("{}(P{})", m.name, m.priority))
                        .collect::<Vec<_>>()
                        .join(" / ");
                    if overlaps_seen.insert(names.to_ascii_lowercase()) {
                        overlaps.push(names);
                    }
                }
            } else if gap_start_slot.is_none() {
                gap_start_slot = Some(s);
            }
        }

        if let Some(gs) = gap_start_slot {
            gaps.push(format!("{}–24:00", format_slot(gs)));
        }

        let pct = covered_slots as f64 * 100.0 / SLOTS as f64;
        let active_blocks_for_day = list
            .iter()
            .filter(|b| {
                b.days_mask.contains(RotationDayMask::from_weekday(day))
                    || (Self::try_parse_rule_time_secs(&b.start_time)
                        .zip(Self::try_parse_rule_time_secs(&b.end_time))
                        .map(|(st, en)| {
                            en < st && b.days_mask.contains(RotationDayMask::from_weekday(prev_day))
                        })
                        .unwrap_or(false))
            })
            .count();

        let summary_text = if pct >= 99.9 {
            let ov = if !overlaps.is_empty() {
                format!(" • {} priority overlap(s)", overlaps.len())
            } else {
                " • zero gaps".to_string()
            };
            format!("{day:?}: 100% 24h covered ({active_blocks_for_day} block(s)){ov}")
        } else {
            let preview: Vec<&str> = gaps.iter().take(3).map(|s| s.as_str()).collect();
            let suffix = if gaps.len() > 3 { "..." } else { "" };
            format!(
                "{day:?}: {pct:.0}% covered • Default fallback fills: {}{suffix}",
                preview.join(", ")
            )
        };

        RotationCoverageReport {
            day,
            coverage_percent: pct,
            active_block_count: active_blocks_for_day,
            gap_ranges: gaps,
            overlap_summaries: overlaps,
            summary_text,
        }
    }

    pub fn count_matching_tracks(
        block: &RotationBlock,
        library: &[LibraryItem],
        playset_counts: Option<&HashMap<i32, usize>>,
    ) -> usize {
        match block.source_kind {
            RotationSourceKind::AllMusic => library
                .iter()
                .filter(|i| Self::is_music_candidate(i, None) && i.file_exists_cached)
                .count(),
            RotationSourceKind::Playset => block
                .playset_id
                .and_then(|id| playset_counts.and_then(|m| m.get(&id).copied()))
                .unwrap_or(0),
            RotationSourceKind::Category => {
                if block.source_value.trim().is_empty() {
                    return 0;
                }
                let cats: Vec<String> = block
                    .source_value
                    .split([',', ';', '|'])
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
                library
                    .iter()
                    .filter(|i| {
                        i.file_exists_cached
                            && cats.contains(&i.category.trim().to_ascii_lowercase())
                    })
                    .count()
            }
            RotationSourceKind::Tag => {
                if block.source_value.trim().is_empty() {
                    return 0;
                }
                let tags: Vec<String> = block
                    .source_value
                    .split([',', ';', '|'])
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
                library
                    .iter()
                    .filter(|i| {
                        Self::is_music_candidate(i, None)
                            && i.file_exists_cached
                            && i.tags
                                .split([',', ';', '|'])
                                .map(|t| t.trim().to_ascii_lowercase())
                                .any(|t| tags.contains(&t))
                    })
                    .count()
            }
        }
    }

    pub fn create_preset_blocks(preset_key: &str) -> Vec<RotationBlock> {
        match preset_key.to_ascii_lowercase().as_str() {
            "broadcast_dayparts" => vec![
                RotationBlock {
                    name: "Morning Drive".into(),
                    start_time: "06:00".into(),
                    end_time: "10:00".into(),
                    days_mask: RotationDayMask::ALL,
                    source_kind: RotationSourceKind::Tag,
                    source_value: "morning".into(),
                    color_hex: "#F59E0B".into(),
                    priority: 10,
                    ..Default::default()
                },
                RotationBlock {
                    name: "Midday Workday".into(),
                    start_time: "10:00".into(),
                    end_time: "15:00".into(),
                    days_mask: RotationDayMask::ALL,
                    source_kind: RotationSourceKind::Tag,
                    source_value: "daytime".into(),
                    color_hex: "#0284C7".into(),
                    priority: 10,
                    ..Default::default()
                },
                RotationBlock {
                    name: "Afternoon Drive".into(),
                    start_time: "15:00".into(),
                    end_time: "19:00".into(),
                    days_mask: RotationDayMask::ALL,
                    source_kind: RotationSourceKind::Tag,
                    source_value: "upbeat".into(),
                    color_hex: "#10B981".into(),
                    priority: 10,
                    ..Default::default()
                },
                RotationBlock {
                    name: "Evening Mix".into(),
                    start_time: "19:00".into(),
                    end_time: "23:00".into(),
                    days_mask: RotationDayMask::ALL,
                    source_kind: RotationSourceKind::Tag,
                    source_value: "evening".into(),
                    color_hex: "#8B5CF6".into(),
                    priority: 10,
                    ..Default::default()
                },
                RotationBlock {
                    name: "Overnight Chill".into(),
                    start_time: "23:00".into(),
                    end_time: "06:00".into(),
                    days_mask: RotationDayMask::ALL,
                    source_kind: RotationSourceKind::Tag,
                    source_value: "chill".into(),
                    color_hex: "#06B6D4".into(),
                    priority: 10,
                    ..Default::default()
                },
            ],
            "weekday_weekend" => vec![
                RotationBlock {
                    name: "Weekday Workday".into(),
                    start_time: "06:00".into(),
                    end_time: "18:00".into(),
                    days_mask: RotationDayMask::WEEKDAYS,
                    source_kind: RotationSourceKind::Tag,
                    source_value: "daytime".into(),
                    color_hex: "#0284C7".into(),
                    priority: 10,
                    ..Default::default()
                },
                RotationBlock {
                    name: "Weekday Nights".into(),
                    start_time: "18:00".into(),
                    end_time: "06:00".into(),
                    days_mask: RotationDayMask::WEEKDAYS,
                    source_kind: RotationSourceKind::Tag,
                    source_value: "night".into(),
                    color_hex: "#8B5CF6".into(),
                    priority: 10,
                    ..Default::default()
                },
                RotationBlock {
                    name: "Friday Night Party".into(),
                    start_time: "20:00".into(),
                    end_time: "02:00".into(),
                    days_mask: RotationDayMask::FRIDAY.union(RotationDayMask::SATURDAY),
                    source_kind: RotationSourceKind::Tag,
                    source_value: "party".into(),
                    color_hex: "#EC4899".into(),
                    priority: 25,
                    ..Default::default()
                },
                RotationBlock {
                    name: "Weekend Vibes".into(),
                    start_time: "06:00".into(),
                    end_time: "20:00".into(),
                    days_mask: RotationDayMask::WEEKENDS,
                    source_kind: RotationSourceKind::Tag,
                    source_value: "weekend".into(),
                    color_hex: "#10B981".into(),
                    priority: 15,
                    ..Default::default()
                },
                RotationBlock {
                    name: "Sunday Late Chill".into(),
                    start_time: "20:00".into(),
                    end_time: "06:00".into(),
                    days_mask: RotationDayMask::SUNDAY,
                    source_kind: RotationSourceKind::Tag,
                    source_value: "chill".into(),
                    color_hex: "#06B6D4".into(),
                    priority: 15,
                    ..Default::default()
                },
            ],
            "all_music_24h" => vec![RotationBlock {
                name: "24/7 Main Music Rotation".into(),
                start_time: "00:00".into(),
                end_time: "00:00".into(),
                days_mask: RotationDayMask::ALL,
                source_kind: RotationSourceKind::AllMusic,
                source_value: String::new(),
                color_hex: "#0284C7".into(),
                priority: 10,
                ..Default::default()
            }],
            _ => Vec::new(),
        }
    }

    pub fn parse_hourly_tag_rules(raw: &str) -> Vec<HourlyTagRuleItem> {
        let mut list = Vec::new();
        for line in raw.split(['\r', '\n', ';']) {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Some((range_part, tag_part)) = line.split_once('=') else {
                continue;
            };
            let tag = tag_part.trim();
            if tag.is_empty() {
                continue;
            }
            let Some((s_str, e_str)) = range_part.split_once('-') else {
                continue;
            };
            if let (Some(s), Some(e)) = (
                Self::try_parse_rule_time_secs(s_str),
                Self::try_parse_rule_time_secs(e_str),
            ) {
                list.push(HourlyTagRuleItem {
                    start_time: format!("{:02}:{:02}", s / 3600, (s % 3600) / 60),
                    end_time: format!("{:02}:{:02}", e / 3600, (e % 3600) / 60),
                    tag: tag.to_string(),
                });
            }
        }
        list
    }

    pub fn serialize_hourly_tag_rules(rules: &[HourlyTagRuleItem]) -> String {
        rules
            .iter()
            .filter(|r| !r.tag.trim().is_empty())
            .map(|r| format!("{}-{}={}", r.start_time.trim(), r.end_time.trim(), r.tag.trim()))
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub fn get_active_rotation(
        hourly_rules_raw: &str,
        default_tag: &str,
        local_tod_secs: i64,
    ) -> ActiveRotationInfo {
        for rule in Self::parse_hourly_tag_rules(hourly_rules_raw) {
            if let (Some(start), Some(end)) = (
                Self::try_parse_rule_time_secs(&rule.start_time),
                Self::try_parse_rule_time_secs(&rule.end_time),
            ) {
                let in_rule = if end > start {
                    local_tod_secs >= start && local_tod_secs < end
                } else if end == start {
                    true
                } else {
                    local_tod_secs >= start || local_tod_secs < end
                };
                if in_rule {
                    return ActiveRotationInfo {
                        tag: rule.tag.clone(),
                        description: format!(
                            "Rotation: {} ({}-{})",
                            rule.tag, rule.start_time, rule.end_time
                        ),
                        source_kind: RotationSourceKind::Tag,
                        source_value: rule.tag,
                        playset_id: None,
                        color_hex: "#0284C7".to_string(),
                        active_block: None,
                        artist_separation_override_minutes: None,
                        sweeper_min_songs_override: None,
                        sweeper_max_songs_override: None,
                    };
                }
            }
        }

        let clean = default_tag.trim();
        if !clean.is_empty() {
            return ActiveRotationInfo {
                tag: clean.to_string(),
                description: format!("Rotation: {clean} (default)"),
                source_kind: RotationSourceKind::Tag,
                source_value: clean.to_string(),
                playset_id: None,
                color_hex: "#0284C7".to_string(),
                active_block: None,
                artist_separation_override_minutes: None,
                sweeper_min_songs_override: None,
                sweeper_max_songs_override: None,
            };
        }

        ActiveRotationInfo {
            tag: String::new(),
            description: "Rotation: unrestricted".to_string(),
            source_kind: RotationSourceKind::AllMusic,
            source_value: String::new(),
            playset_id: None,
            color_hex: "#0284C7".to_string(),
            active_block: None,
            artist_separation_override_minutes: None,
            sweeper_min_songs_override: None,
            sweeper_max_songs_override: None,
        }
    }

    pub fn get_next_top_of_hour_target(
        local_now: NaiveDateTime,
        target_minute: i32,
    ) -> NaiveDateTime {
        let min = target_minute.clamp(0, 59) as u32;
        let mut candidate = local_now
            .date()
            .and_hms_opt(local_now.hour(), min, 0)
            .unwrap();
        if candidate <= local_now {
            candidate += ChronoDuration::hours(1);
        }
        candidate
    }

    pub fn try_parse_rule_time_secs(text: &str) -> Option<i64> {
        let s = text.trim();
        if s.is_empty() {
            return None;
        }
        if s == "24:00" {
            return Some(0);
        }
        if let Ok(h) = s.parse::<i64>() {
            if (0..=24).contains(&h) {
                return Some(if h == 24 { 0 } else { h * 3600 });
            }
        }
        let parts: Vec<&str> = s.split(':').collect();
        if parts.len() == 2 || parts.len() == 3 {
            let h: i64 = parts[0].parse().ok()?;
            let m: i64 = parts[1].parse().ok()?;
            let sec: i64 = if parts.len() == 3 {
                parts[2].parse().ok()?
            } else {
                0
            };
            if (0..24).contains(&h) && (0..60).contains(&m) && (0..60).contains(&sec) {
                return Some(h * 3600 + m * 60 + sec);
            }
        }
        None
    }
}

fn resolve_playset_label(playset_id: Option<i32>, playsets: Option<&[Playset]>) -> String {
    if let (Some(id), Some(list)) = (playset_id, playsets) {
        if let Some(ps) = list.iter().find(|p| p.id == id) {
            return format!("Playset '{}'", ps.name);
        }
    }
    match playset_id {
        Some(id) => format!("Playset #{id}"),
        None => "Playset".to_string(),
    }
}

fn format_slot(slot: usize) -> String {
    let total_min = slot * 15;
    format!("{:02}:{:02}", total_min / 60, total_min % 60)
}
