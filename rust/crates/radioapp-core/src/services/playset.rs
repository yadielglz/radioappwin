use chrono::{Duration as ChronoDuration, Utc};
use rand::seq::SliceRandom;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::data::RadioDatabase;
use crate::models::{LibraryItem, PersistedQueueItem, Playset, PlaysetKind, SmartPlaysetRule};
use crate::services::log::log_warn;

#[derive(Debug, Clone)]
pub struct PlaysetService {
    db: RadioDatabase,
}

impl PlaysetService {
    pub fn new(db: RadioDatabase) -> Self {
        Self { db }
    }

    pub fn get_all_playsets(&self, all_library_items: &[LibraryItem]) -> Result<Vec<Playset>, String> {
        let rows = self.db.load_all_playsets()?;
        let lookup: HashMap<i32, &LibraryItem> =
            all_library_items.iter().map(|i| (i.id, i)).collect();

        let mut out = Vec::with_capacity(rows.len());
        for (mut ps, entries) in rows {
            if ps.kind == PlaysetKind::SmartRule {
                let matched = Self::evaluate_smart_playset(&ps.parse_rule(), all_library_items);
                ps.track_count = matched.len();
                ps.total_duration = matched
                    .iter()
                    .fold(Duration::ZERO, |acc, i| acc + i.duration());
            } else {
                let valid: Vec<&LibraryItem> = entries
                    .iter()
                    .filter_map(|e| lookup.get(&e.library_item_id).copied())
                    .collect();
                ps.track_count = valid.len();
                ps.total_duration = valid
                    .iter()
                    .fold(Duration::ZERO, |acc, i| acc + i.duration());
            }
            out.push(ps);
        }
        Ok(out)
    }

    pub fn resolve_playset_tracks(
        &self,
        playset: &Playset,
        all_library_items: &[LibraryItem],
        shuffle: bool,
    ) -> Vec<LibraryItem> {
        let mut result = if playset.kind == PlaysetKind::SmartRule {
            Self::evaluate_smart_playset(&playset.parse_rule(), all_library_items)
        } else {
            let ids = self.db.load_playset_entry_ids(playset.id).unwrap_or_default();
            let lookup: HashMap<i32, &LibraryItem> =
                all_library_items.iter().map(|i| (i.id, i)).collect();
            ids.into_iter()
                .filter_map(|id| lookup.get(&id).map(|i| (*i).clone()))
                .collect()
        };

        if shuffle && result.len() > 1 {
            let mut rng = rand::thread_rng();
            result.shuffle(&mut rng);
        }
        result
    }

    pub fn evaluate_smart_playset(
        rule: &SmartPlaysetRule,
        all_items: &[LibraryItem],
    ) -> Vec<LibraryItem> {
        let now_utc = Utc::now();
        let mut list: Vec<LibraryItem> = all_items
            .iter()
            .filter(|i| {
                if !rule.category_filter.trim().is_empty()
                    && !rule.category_filter.trim().eq_ignore_ascii_case("All")
                    && !rule
                        .category_filter
                        .trim()
                        .eq_ignore_ascii_case("All categories")
                {
                    let cats = split_tokens(&rule.category_filter);
                    if !cats
                        .iter()
                        .any(|c| c.eq_ignore_ascii_case(i.category.trim()))
                    {
                        return false;
                    }
                }

                if !rule.required_tags.trim().is_empty() {
                    let req = split_tokens(&rule.required_tags);
                    let item_tags = split_tokens(&i.tags);
                    if !req
                        .iter()
                        .all(|r| item_tags.iter().any(|t| t.eq_ignore_ascii_case(r)))
                    {
                        return false;
                    }
                }

                if !rule.any_tags.trim().is_empty() {
                    let any = split_tokens(&rule.any_tags);
                    let item_tags = split_tokens(&i.tags);
                    if !any
                        .iter()
                        .any(|r| item_tags.iter().any(|t| t.eq_ignore_ascii_case(r)))
                    {
                        return false;
                    }
                }

                if !rule.excluded_tags.trim().is_empty() {
                    let excl = split_tokens(&rule.excluded_tags);
                    let item_tags = split_tokens(&i.tags);
                    if excl
                        .iter()
                        .any(|e| item_tags.iter().any(|t| t.eq_ignore_ascii_case(e)))
                    {
                        return false;
                    }
                }

                if let Some(min_bpm) = rule.min_bpm {
                    if i.bpm.map(|b| b < min_bpm).unwrap_or(true) {
                        return false;
                    }
                }
                if let Some(max_bpm) = rule.max_bpm {
                    if i.bpm.map(|b| b > max_bpm).unwrap_or(true) {
                        return false;
                    }
                }
                if let Some(min_dur) = rule.min_duration_seconds {
                    if i.duration_seconds() < min_dur as f64 {
                        return false;
                    }
                }
                if let Some(max_dur) = rule.max_duration_seconds {
                    if i.duration_seconds() > max_dur as f64 {
                        return false;
                    }
                }
                if !rule.folder_contains.trim().is_empty() {
                    let needle = rule.folder_contains.trim().to_ascii_lowercase();
                    if !i.file_path.to_ascii_lowercase().contains(&needle) {
                        return false;
                    }
                }
                if rule.only_never_played && (i.play_count != 0 || i.last_played_at_utc.is_some()) {
                    return false;
                }
                if let Some(hours) = rule.not_played_within_hours {
                    if hours > 0 {
                        let min_age = ChronoDuration::hours(hours as i64);
                        if let Some(lp) = i.last_played_at_utc {
                            if now_utc - lp < min_age {
                                return false;
                            }
                        }
                    }
                }
                true
            })
            .cloned()
            .collect();

        match rule.sort_by.as_str() {
            "Artist" => list.sort_by(|a, b| {
                a.artist
                    .to_ascii_lowercase()
                    .cmp(&b.artist.to_ascii_lowercase())
                    .then_with(|| {
                        a.title
                            .to_ascii_lowercase()
                            .cmp(&b.title.to_ascii_lowercase())
                    })
            }),
            "Bpm" => list.sort_by(|a, b| {
                a.bpm
                    .unwrap_or(999.0)
                    .partial_cmp(&b.bpm.unwrap_or(999.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.title.cmp(&b.title))
            }),
            "DateAddedDesc" => list.sort_by(|a, b| b.date_added.cmp(&a.date_added)),
            "LeastPlayed" => list.sort_by(|a, b| {
                a.play_count
                    .cmp(&b.play_count)
                    .then_with(|| a.last_played_at_utc.cmp(&b.last_played_at_utc))
            }),
            "Random" => {
                let mut rng = rand::thread_rng();
                list.shuffle(&mut rng);
            }
            _ => list.sort_by(|a, b| {
                a.title
                    .to_ascii_lowercase()
                    .cmp(&b.title.to_ascii_lowercase())
            }),
        }

        if rule.max_tracks > 0 && list.len() > rule.max_tracks as usize {
            list.truncate(rule.max_tracks as usize);
        }
        list
    }

    pub fn save_playset(&self, playset: &mut Playset) -> Result<(), String> {
        self.db.save_playset(playset)
    }

    pub fn delete_playset(&self, playset_id: i32) -> Result<(), String> {
        self.db.delete_playset(playset_id)
    }

    pub fn add_tracks_to_playset(&self, playset_id: i32, item_ids: &[i32]) -> Result<(), String> {
        self.db.add_tracks_to_playset(playset_id, item_ids)
    }

    pub fn replace_playset_tracks(&self, playset_id: i32, item_ids: &[i32]) -> Result<(), String> {
        self.db.replace_playset_tracks(playset_id, item_ids)
    }

    pub fn save_persisted_queue(
        &self,
        queue: &[LibraryItem],
        auto_dj_indices: &HashSet<usize>,
    ) {
        let rows: Vec<PersistedQueueItem> = queue
            .iter()
            .enumerate()
            .map(|(idx, item)| PersistedQueueItem {
                id: 0,
                sort_order: idx as i32,
                library_item_id: if item.id > 0 { Some(item.id) } else { None },
                file_path: item.file_path.clone(),
                title: item.title.clone(),
                artist: item.artist.clone(),
                album: item.album.clone(),
                category: item.category.clone(),
                duration_ticks: (item.duration_ms as i64) * 10_000,
                is_auto_dj: auto_dj_indices.contains(&idx),
                source_playset_id: None,
            })
            .collect();
        if let Err(e) = self.db.save_persisted_queue(&rows) {
            log_warn("QueuePersistence", &format!("Failed to persist queue: {e}"));
        }
    }

    pub fn load_persisted_queue(&self, library_items: &[LibraryItem]) -> Vec<(LibraryItem, bool)> {
        let rows = match self.db.load_persisted_queue() {
            Ok(r) => r,
            Err(e) => {
                log_warn("QueuePersistence", &format!("Failed loading queue: {e}"));
                return Vec::new();
            }
        };

        let by_id: HashMap<i32, &LibraryItem> = library_items
            .iter()
            .filter(|i| i.id > 0)
            .map(|i| (i.id, i))
            .collect();
        let mut by_path: HashMap<String, &LibraryItem> = HashMap::new();
        for item in library_items {
            if !item.file_path.trim().is_empty() {
                by_path
                    .entry(item.file_path.to_ascii_lowercase())
                    .or_insert(item);
            }
        }

        let mut results = Vec::new();
        for row in rows {
            let resolved = row
                .library_item_id
                .and_then(|id| by_id.get(&id).map(|i| (*i).clone()))
                .or_else(|| {
                    by_path
                        .get(&row.file_path.to_ascii_lowercase())
                        .map(|i| (*i).clone())
                })
                .or_else(|| {
                    if !row.file_path.trim().is_empty() && Path::new(&row.file_path).exists() {
                        Some(LibraryItem {
                            file_path: row.file_path,
                            title: row.title,
                            artist: row.artist,
                            album: row.album,
                            category: row.category,
                            duration_ms: (row.duration_ticks.max(0) / 10_000) as u64,
                            ..Default::default()
                        })
                    } else {
                        None
                    }
                });
            if let Some(item) = resolved {
                results.push((item, row.is_auto_dj));
            }
        }
        results
    }

    pub fn export_m3u8(
        target_path: &Path,
        playset_name: &str,
        tracks: &[LibraryItem],
    ) -> Result<(), String> {
        let mut out = String::new();
        out.push_str("#EXTM3U\n");
        out.push_str(&format!("#PLAYLIST:{playset_name}\n"));
        for item in tracks {
            let secs = item.duration_seconds().round().max(0.0) as u64;
            let display = if item.artist.trim().is_empty() {
                item.title.clone()
            } else {
                format!("{} - {}", item.artist, item.title)
            };
            out.push_str(&format!("#EXTINF:{secs},{display}\n"));
            out.push_str(&format!("{}\n", item.file_path));
        }
        fs::write(target_path, out).map_err(|e| format!("Failed writing M3U8: {e}"))
    }

    pub fn parse_playlist_file(playlist_path: &Path) -> Vec<String> {
        let Ok(content) = fs::read_to_string(playlist_path) else {
            return Vec::new();
        };
        let base_dir = playlist_path.parent().unwrap_or_else(|| Path::new(""));
        let ext = playlist_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let mut paths = Vec::new();
        if ext == "pls" {
            for raw in content.lines() {
                let line = raw.trim();
                if line.len() > 4 && line[..4].eq_ignore_ascii_case("File") {
                    if let Some((_, rhs)) = line.split_once('=') {
                        let cand = resolve_relative(base_dir, rhs.trim());
                        if !cand.is_empty() {
                            paths.push(cand);
                        }
                    }
                }
            }
        } else if ext == "json" {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) {
                if let Some(arr) = val.get("tracks").and_then(|v| v.as_array()) {
                    for el in arr {
                        let p = el
                            .as_str()
                            .or_else(|| el.get("filePath").and_then(|fp| fp.as_str()));
                        if let Some(s) = p.filter(|s| !s.trim().is_empty()) {
                            paths.push(resolve_relative(base_dir, s));
                        }
                    }
                }
            }
        } else {
            for raw in content.lines() {
                let line = raw.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                paths.push(resolve_relative(base_dir, line));
            }
        }
        paths
    }
}

fn resolve_relative(base_dir: &Path, candidate: &str) -> String {
    let p = Path::new(candidate);
    let full: PathBuf = if p.is_absolute() {
        p.to_path_buf()
    } else {
        base_dir.join(p)
    };
    full.to_string_lossy().to_string()
}

fn split_tokens(raw: &str) -> Vec<String> {
    raw.split([',', ';', '|'])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}
