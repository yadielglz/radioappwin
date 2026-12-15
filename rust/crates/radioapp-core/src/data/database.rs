use chrono::{DateTime, NaiveDateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use std::fs;
use std::path::{Path, PathBuf};

use crate::models::{
    DeckId, LibraryItem, PersistedQueueItem, Playset, PlaysetEntry, PlaysetKind, ScheduleEventType,
    ScheduleItem, ScheduleRepeatMode, TrackEdgeProfile, TransitionMode,
};

/// Returns the default RadioApp data folder:
/// - Windows: `%APPDATA%\RadioApp` (matches C# `Environment.SpecialFolder.ApplicationData` for seamless upgrade!)
/// - Linux/macOS: `~/.local/share/RadioApp` (XDG data dir)
pub fn default_app_data_folder() -> PathBuf {
    #[cfg(windows)]
    let base = dirs::config_dir()
        .or_else(dirs::data_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    #[cfg(not(windows))]
    let base = dirs::data_dir()
        .or_else(dirs::config_dir)
        .unwrap_or_else(|| PathBuf::from("."));

    let folder = base.join("RadioApp");
    let _ = fs::create_dir_all(&folder);
    folder
}

pub fn default_local_data_folder() -> PathBuf {
    let base = dirs::data_local_dir()
        .or_else(dirs::data_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    let folder = base.join("RadioApp");
    let _ = fs::create_dir_all(&folder);
    folder
}

pub fn default_database_path() -> PathBuf {
    default_app_data_folder().join("radioapp.db")
}

/// EF Core-compatible SQLite database manager for RadioApp Studio.
#[derive(Debug, Clone)]
pub struct RadioDatabase {
    db_path: PathBuf,
}

impl RadioDatabase {
    pub fn open_default() -> Result<Self, String> {
        Self::open(default_database_path())
    }

    pub fn open(db_path: impl AsRef<Path>) -> Result<Self, String> {
        let path = db_path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let db = Self { db_path: path };
        db.ensure_schema()?;
        Ok(db)
    }

    pub fn path(&self) -> &Path {
        &self.db_path
    }

    fn connect(&self) -> Result<Connection, String> {
        let conn = Connection::open(&self.db_path)
            .map_err(|e| format!("Failed to open SQLite '{}': {e}", self.db_path.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA busy_timeout=5000;
             PRAGMA foreign_keys=ON;",
        )
        .map_err(|e| format!("SQLite pragma error: {e}"))?;
        Ok(conn)
    }

    pub fn ensure_schema(&self) -> Result<(), String> {
        let conn = self.connect()?;

        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS LibraryItems (
                Id INTEGER NOT NULL CONSTRAINT PK_LibraryItems PRIMARY KEY AUTOINCREMENT,
                FilePath TEXT NOT NULL DEFAULT '',
                Title TEXT NOT NULL DEFAULT '',
                Artist TEXT NOT NULL DEFAULT '',
                Album TEXT NOT NULL DEFAULT '',
                Category TEXT NOT NULL DEFAULT 'Music',
                Tags TEXT NOT NULL DEFAULT '',
                Duration TEXT NOT NULL DEFAULT '00:00:00',
                DateAdded TEXT NOT NULL DEFAULT '',
                SourceModifiedAtUtc TEXT NULL,
                LastPlayedAtUtc TEXT NULL,
                PlayCount INTEGER NOT NULL DEFAULT 0,
                StartCueMs INTEGER NULL,
                IntroCueMs INTEGER NULL,
                OutroCueMs INTEGER NULL,
                EndCueMs INTEGER NULL,
                Bpm REAL NULL,
                BpmConfidence REAL NULL,
                FirstBeatMs INTEGER NULL,
                OutroBeatMs INTEGER NULL,
                LoudnessLufs REAL NULL,
                TruePeakDb REAL NULL,
                AutoCueInMs INTEGER NULL,
                AutoMixOutMs INTEGER NULL,
                AutoCueOutMs INTEGER NULL,
                IntroProfile INTEGER NOT NULL DEFAULT 0,
                OutroProfile INTEGER NOT NULL DEFAULT 0,
                EncoderDelaySamples INTEGER NULL,
                EncoderPaddingSamples INTEGER NULL,
                WaveformPeaksBase64 TEXT NULL,
                AnalysisVersion INTEGER NOT NULL DEFAULT 0,
                FileExistsCached INTEGER NOT NULL DEFAULT 1
            );

            CREATE TABLE IF NOT EXISTS ScheduleItems (
                Id INTEGER NOT NULL CONSTRAINT PK_ScheduleItems PRIMARY KEY AUTOINCREMENT,
                Title TEXT NOT NULL DEFAULT '',
                EventType INTEGER NOT NULL DEFAULT 0,
                FilePath TEXT NOT NULL DEFAULT '',
                ScheduledAt TEXT NOT NULL DEFAULT '',
                RepeatInterval TEXT NULL,
                RepeatMode INTEGER NOT NULL DEFAULT 0,
                ToleranceBeforeMinutes INTEGER NOT NULL DEFAULT 0,
                ToleranceAfterMinutes INTEGER NOT NULL DEFAULT 2,
                IsMain INTEGER NOT NULL DEFAULT 0,
                Enabled INTEGER NOT NULL DEFAULT 1,
                TargetDeck INTEGER NOT NULL DEFAULT 0,
                IsFolderSource INTEGER NOT NULL DEFAULT 0,
                BlockDurationMinutes INTEGER NOT NULL DEFAULT 60,
                PlaysetId INTEGER NULL
            );

            CREATE TABLE IF NOT EXISTS Playsets (
                Id INTEGER NOT NULL CONSTRAINT PK_Playsets PRIMARY KEY AUTOINCREMENT,
                Name TEXT NOT NULL DEFAULT '',
                Description TEXT NOT NULL DEFAULT '',
                Kind INTEGER NOT NULL DEFAULT 0,
                AccentColor TEXT NOT NULL DEFAULT '#0284C7',
                TransitionModeOverride INTEGER NULL,
                RuleJson TEXT NOT NULL DEFAULT '',
                CreatedAtUtc TEXT NOT NULL DEFAULT '',
                UpdatedAtUtc TEXT NOT NULL DEFAULT ''
            );

            CREATE TABLE IF NOT EXISTS PlaysetEntries (
                Id INTEGER NOT NULL CONSTRAINT PK_PlaysetEntries PRIMARY KEY AUTOINCREMENT,
                PlaysetId INTEGER NOT NULL,
                LibraryItemId INTEGER NOT NULL,
                SortOrder INTEGER NOT NULL DEFAULT 0,
                CustomTransitionMs INTEGER NULL,
                Notes TEXT NOT NULL DEFAULT '',
                CONSTRAINT FK_PlaysetEntries_Playsets_PlaysetId FOREIGN KEY (PlaysetId) REFERENCES Playsets (Id) ON DELETE CASCADE,
                CONSTRAINT FK_PlaysetEntries_LibraryItems_LibraryItemId FOREIGN KEY (LibraryItemId) REFERENCES LibraryItems (Id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS PersistedQueueItems (
                Id INTEGER NOT NULL CONSTRAINT PK_PersistedQueueItems PRIMARY KEY AUTOINCREMENT,
                SortOrder INTEGER NOT NULL DEFAULT 0,
                LibraryItemId INTEGER NULL,
                FilePath TEXT NOT NULL DEFAULT '',
                Title TEXT NOT NULL DEFAULT '',
                Artist TEXT NOT NULL DEFAULT '',
                Album TEXT NOT NULL DEFAULT '',
                Category TEXT NOT NULL DEFAULT 'Music',
                DurationTicks INTEGER NOT NULL DEFAULT 0,
                IsAutoDj INTEGER NOT NULL DEFAULT 0,
                SourcePlaysetId INTEGER NULL
            );",
        )
        .map_err(|e| format!("Failed creating SQLite tables: {e}"))?;

        // Backward-compatible column upgrades for older C# databases
        let lib_cols = [
            ("SourceModifiedAtUtc", "TEXT NULL"),
            ("LastPlayedAtUtc", "TEXT NULL"),
            ("PlayCount", "INTEGER NOT NULL DEFAULT 0"),
            ("StartCueMs", "INTEGER NULL"),
            ("IntroCueMs", "INTEGER NULL"),
            ("OutroCueMs", "INTEGER NULL"),
            ("EndCueMs", "INTEGER NULL"),
            ("Bpm", "REAL NULL"),
            ("BpmConfidence", "REAL NULL"),
            ("FirstBeatMs", "INTEGER NULL"),
            ("OutroBeatMs", "INTEGER NULL"),
            ("LoudnessLufs", "REAL NULL"),
            ("TruePeakDb", "REAL NULL"),
            ("AutoCueInMs", "INTEGER NULL"),
            ("AutoMixOutMs", "INTEGER NULL"),
            ("AutoCueOutMs", "INTEGER NULL"),
            ("IntroProfile", "INTEGER NOT NULL DEFAULT 0"),
            ("OutroProfile", "INTEGER NOT NULL DEFAULT 0"),
            ("EncoderDelaySamples", "INTEGER NULL"),
            ("EncoderPaddingSamples", "INTEGER NULL"),
            ("WaveformPeaksBase64", "TEXT NULL"),
            ("AnalysisVersion", "INTEGER NOT NULL DEFAULT 0"),
            ("FileExistsCached", "INTEGER NOT NULL DEFAULT 1"),
        ];
        for (col, def) in lib_cols {
            ensure_column(&conn, "LibraryItems", col, def)?;
        }

        let sched_cols = [
            ("RepeatMode", "INTEGER NOT NULL DEFAULT 0"),
            ("ToleranceBeforeMinutes", "INTEGER NOT NULL DEFAULT 0"),
            ("ToleranceAfterMinutes", "INTEGER NOT NULL DEFAULT 2"),
            ("IsMain", "INTEGER NOT NULL DEFAULT 0"),
            ("IsFolderSource", "INTEGER NOT NULL DEFAULT 0"),
            ("BlockDurationMinutes", "INTEGER NOT NULL DEFAULT 60"),
            ("PlaysetId", "INTEGER NULL"),
        ];
        for (col, def) in sched_cols {
            ensure_column(&conn, "ScheduleItems", col, def)?;
        }

        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS IX_LibraryItems_FilePath ON LibraryItems (FilePath);
             CREATE INDEX IF NOT EXISTS IX_LibraryItems_Category ON LibraryItems (Category);
             CREATE INDEX IF NOT EXISTS IX_PlaysetEntries_PlaysetId_SortOrder ON PlaysetEntries (PlaysetId, SortOrder);",
        )
        .map_err(|e| format!("Failed creating SQLite indexes: {e}"))?;

        Ok(())
    }

    pub fn verify_integrity(&self) -> (bool, String) {
        match self.connect() {
            Ok(conn) => {
                let res: Result<String, _> =
                    conn.query_row("PRAGMA integrity_check;", [], |r| r.get(0));
                match res {
                    Ok(s) if s.eq_ignore_ascii_case("ok") => {
                        (true, "SQLite integrity check passed.".to_string())
                    }
                    Ok(s) => (false, format!("Integrity check warning: {s}")),
                    Err(e) => (false, format!("Integrity check failed: {e}")),
                }
            }
            Err(e) => (false, format!("Integrity check failed: {e}")),
        }
    }

    pub fn create_backup(&self, destination: Option<&Path>) -> Result<PathBuf, String> {
        let conn = self.connect()?;
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        drop(conn);

        let target = match destination {
            Some(p) => {
                if let Some(parent) = p.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                p.to_path_buf()
            }
            None => {
                let dir = default_app_data_folder().join("backups");
                let _ = fs::create_dir_all(&dir);
                let ts = chrono::Local::now().format("%Y%m%d-%H%M%S");
                dir.join(format!("radioapp-{ts}.db"))
            }
        };

        fs::copy(&self.db_path, &target)
            .map_err(|e| format!("Failed to copy backup to '{}': {e}", target.display()))?;
        Ok(target)
    }

    // ---- LibraryItems CRUD ----

    pub fn load_all_library_items(&self) -> Result<Vec<LibraryItem>, String> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT Id, FilePath, Title, Artist, Album, Category, Tags, Duration, DateAdded,
                        SourceModifiedAtUtc, LastPlayedAtUtc, PlayCount,
                        StartCueMs, IntroCueMs, OutroCueMs, EndCueMs,
                        Bpm, BpmConfidence, FirstBeatMs, OutroBeatMs,
                        LoudnessLufs, TruePeakDb, AutoCueInMs, AutoMixOutMs, AutoCueOutMs,
                        IntroProfile, OutroProfile, EncoderDelaySamples, EncoderPaddingSamples,
                        WaveformPeaksBase64, AnalysisVersion, FileExistsCached
                 FROM LibraryItems
                 ORDER BY Title COLLATE NOCASE",
            )
            .map_err(|e| format!("SQLite query error: {e}"))?;

        let rows = stmt
            .query_map([], |row| {
                let dur_raw: String = row.get::<_, String>(7).unwrap_or_default();
                let date_added_raw: String = row.get::<_, String>(8).unwrap_or_default();
                let src_mod_raw: Option<String> = row.get(9)?;
                let last_played_raw: Option<String> = row.get(10)?;
                Ok(LibraryItem {
                    id: row.get(0)?,
                    file_path: row.get::<_, String>(1).unwrap_or_default(),
                    title: row.get::<_, String>(2).unwrap_or_default(),
                    artist: row.get::<_, String>(3).unwrap_or_default(),
                    album: row.get::<_, String>(4).unwrap_or_default(),
                    category: row.get::<_, String>(5).unwrap_or_else(|_| "Music".to_string()),
                    tags: row.get::<_, String>(6).unwrap_or_default(),
                    duration_ms: parse_csharp_timespan_ms(&dur_raw),
                    date_added: parse_utc_datetime(&date_added_raw).unwrap_or_else(Utc::now),
                    source_modified_at_utc: src_mod_raw.as_deref().and_then(parse_utc_datetime),
                    last_played_at_utc: last_played_raw.as_deref().and_then(parse_utc_datetime),
                    play_count: row.get::<_, i32>(11).unwrap_or(0),
                    start_cue_ms: row.get(12)?,
                    intro_cue_ms: row.get(13)?,
                    outro_cue_ms: row.get(14)?,
                    end_cue_ms: row.get(15)?,
                    bpm: row.get(16)?,
                    bpm_confidence: row.get(17)?,
                    first_beat_ms: row.get(18)?,
                    outro_beat_ms: row.get(19)?,
                    loudness_lufs: row.get(20)?,
                    true_peak_db: row.get(21)?,
                    auto_cue_in_ms: row.get(22)?,
                    auto_mix_out_ms: row.get(23)?,
                    auto_cue_out_ms: row.get(24)?,
                    intro_profile: TrackEdgeProfile::from_i32(row.get::<_, i32>(25).unwrap_or(0))
                        .unwrap_or(TrackEdgeProfile::Unknown),
                    outro_profile: TrackEdgeProfile::from_i32(row.get::<_, i32>(26).unwrap_or(0))
                        .unwrap_or(TrackEdgeProfile::Unknown),
                    encoder_delay_samples: row.get(27)?,
                    encoder_padding_samples: row.get(28)?,
                    waveform_peaks_base64: row.get(29)?,
                    analysis_version: row.get::<_, i32>(30).unwrap_or(0),
                    file_exists_cached: row.get::<_, i32>(31).unwrap_or(1) != 0,
                })
            })
            .map_err(|e| format!("SQLite map error: {e}"))?;

        let mut list = Vec::new();
        for item in rows.flatten() {
            list.push(item);
        }
        Ok(list)
    }

    pub fn upsert_library_item(&self, item: &mut LibraryItem) -> Result<(), String> {
        let conn = self.connect()?;
        let dur_str = format_csharp_timespan_ms(item.duration_ms);
        let date_added_str = format_utc_datetime(item.date_added);
        let src_mod_str = item.source_modified_at_utc.map(format_utc_datetime);
        let last_played_str = item.last_played_at_utc.map(format_utc_datetime);

        if item.id <= 0 {
            conn.execute(
                "INSERT INTO LibraryItems (
                    FilePath, Title, Artist, Album, Category, Tags, Duration, DateAdded,
                    SourceModifiedAtUtc, LastPlayedAtUtc, PlayCount,
                    StartCueMs, IntroCueMs, OutroCueMs, EndCueMs,
                    Bpm, BpmConfidence, FirstBeatMs, OutroBeatMs,
                    LoudnessLufs, TruePeakDb, AutoCueInMs, AutoMixOutMs, AutoCueOutMs,
                    IntroProfile, OutroProfile, EncoderDelaySamples, EncoderPaddingSamples,
                    WaveformPeaksBase64, AnalysisVersion, FileExistsCached
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                    ?9, ?10, ?11,
                    ?12, ?13, ?14, ?15,
                    ?16, ?17, ?18, ?19,
                    ?20, ?21, ?22, ?23, ?24,
                    ?25, ?26, ?27, ?28,
                    ?29, ?30, ?31
                )",
                params![
                    item.file_path,
                    item.title,
                    item.artist,
                    item.album,
                    item.category,
                    item.tags,
                    dur_str,
                    date_added_str,
                    src_mod_str,
                    last_played_str,
                    item.play_count,
                    item.start_cue_ms,
                    item.intro_cue_ms,
                    item.outro_cue_ms,
                    item.end_cue_ms,
                    item.bpm,
                    item.bpm_confidence,
                    item.first_beat_ms,
                    item.outro_beat_ms,
                    item.loudness_lufs,
                    item.true_peak_db,
                    item.auto_cue_in_ms,
                    item.auto_mix_out_ms,
                    item.auto_cue_out_ms,
                    item.intro_profile.as_i32(),
                    item.outro_profile.as_i32(),
                    item.encoder_delay_samples,
                    item.encoder_padding_samples,
                    item.waveform_peaks_base64,
                    item.analysis_version,
                    if item.file_exists_cached { 1 } else { 0 },
                ],
            )
            .map_err(|e| format!("Failed inserting LibraryItem: {e}"))?;
            item.id = conn.last_insert_rowid() as i32;
        } else {
            conn.execute(
                "UPDATE LibraryItems SET
                    FilePath=?1, Title=?2, Artist=?3, Album=?4, Category=?5, Tags=?6, Duration=?7,
                    SourceModifiedAtUtc=?8, LastPlayedAtUtc=?9, PlayCount=?10,
                    StartCueMs=?11, IntroCueMs=?12, OutroCueMs=?13, EndCueMs=?14,
                    Bpm=?15, BpmConfidence=?16, FirstBeatMs=?17, OutroBeatMs=?18,
                    LoudnessLufs=?19, TruePeakDb=?20, AutoCueInMs=?21, AutoMixOutMs=?22, AutoCueOutMs=?23,
                    IntroProfile=?24, OutroProfile=?25, EncoderDelaySamples=?26, EncoderPaddingSamples=?27,
                    WaveformPeaksBase64=?28, AnalysisVersion=?29, FileExistsCached=?30
                 WHERE Id=?31",
                params![
                    item.file_path,
                    item.title,
                    item.artist,
                    item.album,
                    item.category,
                    item.tags,
                    dur_str,
                    src_mod_str,
                    last_played_str,
                    item.play_count,
                    item.start_cue_ms,
                    item.intro_cue_ms,
                    item.outro_cue_ms,
                    item.end_cue_ms,
                    item.bpm,
                    item.bpm_confidence,
                    item.first_beat_ms,
                    item.outro_beat_ms,
                    item.loudness_lufs,
                    item.true_peak_db,
                    item.auto_cue_in_ms,
                    item.auto_mix_out_ms,
                    item.auto_cue_out_ms,
                    item.intro_profile.as_i32(),
                    item.outro_profile.as_i32(),
                    item.encoder_delay_samples,
                    item.encoder_padding_samples,
                    item.waveform_peaks_base64,
                    item.analysis_version,
                    if item.file_exists_cached { 1 } else { 0 },
                    item.id,
                ],
            )
            .map_err(|e| format!("Failed updating LibraryItem: {e}"))?;
        }
        Ok(())
    }

    pub fn delete_library_item(&self, id: i32) -> Result<(), String> {
        let conn = self.connect()?;
        conn.execute("DELETE FROM LibraryItems WHERE Id = ?1", params![id])
            .map_err(|e| format!("Failed deleting LibraryItem: {e}"))?;
        Ok(())
    }

    pub fn record_library_item_played(&self, id: i32, played_at: DateTime<Utc>) -> Result<(), String> {
        if id <= 0 {
            return Ok(());
        }
        let conn = self.connect()?;
        conn.execute(
            "UPDATE LibraryItems SET LastPlayedAtUtc = ?1, PlayCount = PlayCount + 1 WHERE Id = ?2",
            params![format_utc_datetime(played_at), id],
        )
        .map_err(|e| format!("Failed updating play stats: {e}"))?;
        Ok(())
    }

    // ---- Playsets & Entries ----

    pub fn load_all_playsets(&self) -> Result<Vec<(Playset, Vec<PlaysetEntry>)>, String> {
        let conn = self.connect()?;
        let mut ps_stmt = conn
            .prepare(
                "SELECT Id, Name, Description, Kind, AccentColor, TransitionModeOverride,
                        RuleJson, CreatedAtUtc, UpdatedAtUtc
                 FROM Playsets ORDER BY Name COLLATE NOCASE",
            )
            .map_err(|e| format!("SQLite Playsets query error: {e}"))?;

        let playsets: Vec<Playset> = ps_stmt
            .query_map([], |row| {
                let tm: Option<i32> = row.get(5)?;
                let created_raw: String = row.get::<_, String>(7).unwrap_or_default();
                let updated_raw: String = row.get::<_, String>(8).unwrap_or_default();
                Ok(Playset {
                    id: row.get(0)?,
                    name: row.get::<_, String>(1).unwrap_or_default(),
                    description: row.get::<_, String>(2).unwrap_or_default(),
                    kind: PlaysetKind::from_i32(row.get::<_, i32>(3).unwrap_or(0))
                        .unwrap_or(PlaysetKind::Manual),
                    accent_color: row
                        .get::<_, String>(4)
                        .unwrap_or_else(|_| "#0284C7".to_string()),
                    transition_mode_override: tm.and_then(TransitionMode::from_i32),
                    rule_json: row.get::<_, String>(6).unwrap_or_default(),
                    created_at_utc: parse_utc_datetime(&created_raw).unwrap_or_else(Utc::now),
                    updated_at_utc: parse_utc_datetime(&updated_raw).unwrap_or_else(Utc::now),
                    track_count: 0,
                    total_duration: std::time::Duration::ZERO,
                })
            })
            .map_err(|e| format!("SQLite Playsets map error: {e}"))?
            .flatten()
            .collect();

        let mut out = Vec::with_capacity(playsets.len());
        let mut entry_stmt = conn
            .prepare(
                "SELECT Id, PlaysetId, LibraryItemId, SortOrder, CustomTransitionMs, Notes
                 FROM PlaysetEntries WHERE PlaysetId = ?1 ORDER BY SortOrder ASC",
            )
            .map_err(|e| format!("SQLite PlaysetEntries query error: {e}"))?;

        for ps in playsets {
            let entries: Vec<PlaysetEntry> = entry_stmt
                .query_map(params![ps.id], |r| {
                    Ok(PlaysetEntry {
                        id: r.get(0)?,
                        playset_id: r.get(1)?,
                        library_item_id: r.get(2)?,
                        sort_order: r.get(3)?,
                        custom_transition_ms: r.get(4)?,
                        notes: r.get::<_, String>(5).unwrap_or_default(),
                    })
                })
                .map_err(|e| format!("SQLite PlaysetEntries map error: {e}"))?
                .flatten()
                .collect();
            out.push((ps, entries));
        }

        Ok(out)
    }

    pub fn load_playset_entry_ids(&self, playset_id: i32) -> Result<Vec<i32>, String> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT LibraryItemId FROM PlaysetEntries WHERE PlaysetId = ?1 ORDER BY SortOrder ASC",
            )
            .map_err(|e| format!("SQLite entry ids query error: {e}"))?;
        let ids: Vec<i32> = stmt
            .query_map(params![playset_id], |r| r.get(0))
            .map_err(|e| format!("SQLite entry ids map error: {e}"))?
            .flatten()
            .collect();
        Ok(ids)
    }

    pub fn save_playset(&self, playset: &mut Playset) -> Result<(), String> {
        let conn = self.connect()?;
        playset.updated_at_utc = Utc::now();
        let name = playset.name.trim().to_string();
        let desc = playset.description.trim().to_string();
        let color = if playset.accent_color.trim().is_empty() {
            "#0284C7".to_string()
        } else {
            playset.accent_color.clone()
        };
        let tm = playset.transition_mode_override.map(|m| m.as_i32());

        if playset.id <= 0 {
            playset.created_at_utc = Utc::now();
            conn.execute(
                "INSERT INTO Playsets (Name, Description, Kind, AccentColor, TransitionModeOverride, RuleJson, CreatedAtUtc, UpdatedAtUtc)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    name,
                    desc,
                    playset.kind.as_i32(),
                    color,
                    tm,
                    playset.rule_json,
                    format_utc_datetime(playset.created_at_utc),
                    format_utc_datetime(playset.updated_at_utc),
                ],
            )
            .map_err(|e| format!("Failed inserting Playset: {e}"))?;
            playset.id = conn.last_insert_rowid() as i32;
        } else {
            conn.execute(
                "UPDATE Playsets SET Name=?1, Description=?2, Kind=?3, AccentColor=?4,
                        TransitionModeOverride=?5, RuleJson=?6, UpdatedAtUtc=?7
                 WHERE Id=?8",
                params![
                    name,
                    desc,
                    playset.kind.as_i32(),
                    color,
                    tm,
                    playset.rule_json,
                    format_utc_datetime(playset.updated_at_utc),
                    playset.id,
                ],
            )
            .map_err(|e| format!("Failed updating Playset: {e}"))?;
        }
        Ok(())
    }

    pub fn delete_playset(&self, playset_id: i32) -> Result<(), String> {
        let conn = self.connect()?;
        conn.execute("DELETE FROM Playsets WHERE Id = ?1", params![playset_id])
            .map_err(|e| format!("Failed deleting Playset: {e}"))?;
        Ok(())
    }

    pub fn add_tracks_to_playset(&self, playset_id: i32, item_ids: &[i32]) -> Result<(), String> {
        let conn = self.connect()?;
        let kind: Option<i32> = conn
            .query_row(
                "SELECT Kind FROM Playsets WHERE Id = ?1",
                params![playset_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("Playset lookup error: {e}"))?;
        if kind != Some(PlaysetKind::Manual.as_i32()) {
            return Ok(());
        }

        let max_order: Option<i32> = conn
            .query_row(
                "SELECT MAX(SortOrder) FROM PlaysetEntries WHERE PlaysetId = ?1",
                params![playset_id],
                |r| r.get(0),
            )
            .unwrap_or(None);
        let mut next_order = max_order.unwrap_or(-1);

        for &item_id in item_ids {
            if item_id <= 0 {
                continue;
            }
            next_order += 1;
            conn.execute(
                "INSERT INTO PlaysetEntries (PlaysetId, LibraryItemId, SortOrder, Notes) VALUES (?1, ?2, ?3, '')",
                params![playset_id, item_id, next_order],
            )
            .map_err(|e| format!("Failed adding PlaysetEntry: {e}"))?;
        }
        conn.execute(
            "UPDATE Playsets SET UpdatedAtUtc = ?1 WHERE Id = ?2",
            params![format_utc_datetime(Utc::now()), playset_id],
        )
        .map_err(|e| format!("Failed updating Playset timestamp: {e}"))?;
        Ok(())
    }

    pub fn replace_playset_tracks(&self, playset_id: i32, item_ids: &[i32]) -> Result<(), String> {
        let conn = self.connect()?;
        conn.execute(
            "DELETE FROM PlaysetEntries WHERE PlaysetId = ?1",
            params![playset_id],
        )
        .map_err(|e| format!("Failed clearing PlaysetEntries: {e}"))?;
        for (order, &item_id) in item_ids.iter().enumerate() {
            if item_id <= 0 {
                continue;
            }
            conn.execute(
                "INSERT INTO PlaysetEntries (PlaysetId, LibraryItemId, SortOrder, Notes) VALUES (?1, ?2, ?3, '')",
                params![playset_id, item_id, order as i32],
            )
            .map_err(|e| format!("Failed inserting PlaysetEntry: {e}"))?;
        }
        conn.execute(
            "UPDATE Playsets SET UpdatedAtUtc = ?1 WHERE Id = ?2",
            params![format_utc_datetime(Utc::now()), playset_id],
        )
        .map_err(|e| format!("Failed updating Playset timestamp: {e}"))?;
        Ok(())
    }

    // ---- PersistedQueueItems ----

    pub fn save_persisted_queue(&self, items: &[PersistedQueueItem]) -> Result<(), String> {
        let mut conn = self.connect()?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Failed starting queue tx: {e}"))?;
        tx.execute("DELETE FROM PersistedQueueItems", [])
            .map_err(|e| format!("Failed clearing queue: {e}"))?;
        for item in items {
            tx.execute(
                "INSERT INTO PersistedQueueItems (
                    SortOrder, LibraryItemId, FilePath, Title, Artist, Album,
                    Category, DurationTicks, IsAutoDj, SourcePlaysetId
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    item.sort_order,
                    item.library_item_id,
                    item.file_path,
                    item.title,
                    item.artist,
                    item.album,
                    item.category,
                    item.duration_ticks,
                    if item.is_auto_dj { 1 } else { 0 },
                    item.source_playset_id,
                ],
            )
            .map_err(|e| format!("Failed saving persisted queue item: {e}"))?;
        }
        tx.commit().map_err(|e| format!("Failed committing queue tx: {e}"))?;
        Ok(())
    }

    pub fn load_persisted_queue(&self) -> Result<Vec<PersistedQueueItem>, String> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT Id, SortOrder, LibraryItemId, FilePath, Title, Artist, Album,
                        Category, DurationTicks, IsAutoDj, SourcePlaysetId
                 FROM PersistedQueueItems ORDER BY SortOrder ASC",
            )
            .map_err(|e| format!("Failed querying persisted queue: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(PersistedQueueItem {
                    id: r.get(0)?,
                    sort_order: r.get(1)?,
                    library_item_id: r.get(2)?,
                    file_path: r.get::<_, String>(3).unwrap_or_default(),
                    title: r.get::<_, String>(4).unwrap_or_default(),
                    artist: r.get::<_, String>(5).unwrap_or_default(),
                    album: r.get::<_, String>(6).unwrap_or_default(),
                    category: r
                        .get::<_, String>(7)
                        .unwrap_or_else(|_| "Music".to_string()),
                    duration_ticks: r.get::<_, i64>(8).unwrap_or(0),
                    is_auto_dj: r.get::<_, i32>(9).unwrap_or(0) != 0,
                    source_playset_id: r.get(10)?,
                })
            })
            .map_err(|e| format!("Failed mapping persisted queue: {e}"))?;
        Ok(rows.flatten().collect())
    }

    // ---- ScheduleItems CRUD ----

    pub fn load_all_schedules(&self) -> Result<Vec<ScheduleItem>, String> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT Id, Title, EventType, FilePath, ScheduledAt, RepeatInterval,
                        RepeatMode, ToleranceBeforeMinutes, ToleranceAfterMinutes,
                        IsMain, Enabled, TargetDeck, IsFolderSource, BlockDurationMinutes, PlaysetId
                 FROM ScheduleItems ORDER BY ScheduledAt ASC",
            )
            .map_err(|e| format!("Failed querying schedules: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                let sched_raw: String = r.get::<_, String>(4).unwrap_or_default();
                let rep_raw: Option<String> = r.get(5)?;
                Ok(ScheduleItem {
                    id: r.get(0)?,
                    title: r.get::<_, String>(1).unwrap_or_default(),
                    event_type: ScheduleEventType::from_i32(r.get::<_, i32>(2).unwrap_or(0))
                        .unwrap_or(ScheduleEventType::Sweep),
                    file_path: r.get::<_, String>(3).unwrap_or_default(),
                    scheduled_at: parse_naive_datetime(&sched_raw)
                        .unwrap_or_else(|| chrono::Local::now().naive_local()),
                    repeat_interval_secs: rep_raw
                        .as_deref()
                        .map(|s| (parse_csharp_timespan_ms(s) / 1000) as i64),
                    repeat_mode: ScheduleRepeatMode::from_i32(r.get::<_, i32>(6).unwrap_or(0))
                        .unwrap_or(ScheduleRepeatMode::None),
                    tolerance_before_minutes: r.get::<_, i32>(7).unwrap_or(0),
                    tolerance_after_minutes: r.get::<_, i32>(8).unwrap_or(2),
                    is_main: r.get::<_, i32>(9).unwrap_or(0) != 0,
                    enabled: r.get::<_, i32>(10).unwrap_or(1) != 0,
                    target_deck: DeckId::from_i32(r.get::<_, i32>(11).unwrap_or(0))
                        .unwrap_or(DeckId::A),
                    is_folder_source: r.get::<_, i32>(12).unwrap_or(0) != 0,
                    block_duration_minutes: r.get::<_, i32>(13).unwrap_or(60),
                    playset_id: r.get(14)?,
                })
            })
            .map_err(|e| format!("Failed mapping schedules: {e}"))?;
        Ok(rows.flatten().collect())
    }

    pub fn upsert_schedule(&self, item: &mut ScheduleItem) -> Result<(), String> {
        let conn = self.connect()?;
        let sched_str = item.scheduled_at.format("%Y-%m-%d %H:%M:%S").to_string();
        let rep_str = item
            .repeat_interval_secs
            .map(|s| format_csharp_timespan_ms((s.max(0) as u64) * 1000));

        if item.id <= 0 {
            conn.execute(
                "INSERT INTO ScheduleItems (
                    Title, EventType, FilePath, ScheduledAt, RepeatInterval,
                    RepeatMode, ToleranceBeforeMinutes, ToleranceAfterMinutes,
                    IsMain, Enabled, TargetDeck, IsFolderSource, BlockDurationMinutes, PlaysetId
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    item.title,
                    item.event_type.as_i32(),
                    item.file_path,
                    sched_str,
                    rep_str,
                    item.repeat_mode.as_i32(),
                    item.tolerance_before_minutes,
                    item.tolerance_after_minutes,
                    if item.is_main { 1 } else { 0 },
                    if item.enabled { 1 } else { 0 },
                    item.target_deck.as_i32(),
                    if item.is_folder_source { 1 } else { 0 },
                    item.block_duration_minutes,
                    item.playset_id,
                ],
            )
            .map_err(|e| format!("Failed inserting ScheduleItem: {e}"))?;
            item.id = conn.last_insert_rowid() as i32;
        } else {
            conn.execute(
                "UPDATE ScheduleItems SET
                    Title=?1, EventType=?2, FilePath=?3, ScheduledAt=?4, RepeatInterval=?5,
                    RepeatMode=?6, ToleranceBeforeMinutes=?7, ToleranceAfterMinutes=?8,
                    IsMain=?9, Enabled=?10, TargetDeck=?11, IsFolderSource=?12,
                    BlockDurationMinutes=?13, PlaysetId=?14
                 WHERE Id=?15",
                params![
                    item.title,
                    item.event_type.as_i32(),
                    item.file_path,
                    sched_str,
                    rep_str,
                    item.repeat_mode.as_i32(),
                    item.tolerance_before_minutes,
                    item.tolerance_after_minutes,
                    if item.is_main { 1 } else { 0 },
                    if item.enabled { 1 } else { 0 },
                    item.target_deck.as_i32(),
                    if item.is_folder_source { 1 } else { 0 },
                    item.block_duration_minutes,
                    item.playset_id,
                    item.id,
                ],
            )
            .map_err(|e| format!("Failed updating ScheduleItem: {e}"))?;
        }
        Ok(())
    }

    pub fn delete_schedule(&self, id: i32) -> Result<(), String> {
        let conn = self.connect()?;
        conn.execute("DELETE FROM ScheduleItems WHERE Id = ?1", params![id])
            .map_err(|e| format!("Failed deleting ScheduleItem: {e}"))?;
        Ok(())
    }
}

fn ensure_column(conn: &Connection, table: &str, col: &str, def: &str) -> Result<(), String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table});"))
        .map_err(|e| format!("PRAGMA table_info error: {e}"))?;
    let exists = stmt
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(|e| format!("PRAGMA table_info map error: {e}"))?
        .flatten()
        .any(|name| name.eq_ignore_ascii_case(col));
    if !exists {
        conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {col} {def};"), [])
            .map_err(|e| format!("ALTER TABLE {table} ADD {col} failed: {e}"))?;
    }
    Ok(())
}

/// Parses C# EF Core TimeSpan string (`HH:mm:ss`, `HH:mm:ss.fffffff`, `d.HH:mm:ss.fff`) into milliseconds.
pub fn parse_csharp_timespan_ms(raw: &str) -> u64 {
    let s = raw.trim();
    if s.is_empty() {
        return 0;
    }
    if let Ok(ms) = s.parse::<u64>() {
        return ms;
    }
    let (days, rest) = if let Some(dot_idx) = s.find('.') {
        let before = &s[..dot_idx];
        if !before.contains(':') {
            (before.parse::<u64>().unwrap_or(0), &s[dot_idx + 1..])
        } else {
            (0, s)
        }
    } else {
        (0, s)
    };
    let parts: Vec<&str> = rest.split(':').collect();
    if parts.len() != 3 {
        return 0;
    }
    let hours = parts[0].parse::<u64>().unwrap_or(0);
    let mins = parts[1].parse::<u64>().unwrap_or(0);
    let secs_f = parts[2].parse::<f64>().unwrap_or(0.0);
    let total_secs = (days * 86400 + hours * 3600 + mins * 60) as f64 + secs_f;
    (total_secs.max(0.0) * 1000.0).round() as u64
}

pub fn format_csharp_timespan_ms(ms: u64) -> String {
    let total_secs = ms / 1000;
    let rem_ms = ms % 1000;
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if rem_ms == 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{h:02}:{m:02}:{s:02}.{rem_ms:03}0000")
    }
}

pub fn parse_utc_datetime(raw: &str) -> Option<DateTime<Utc>> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    parse_naive_datetime(s).map(|n| DateTime::<Utc>::from_naive_utc_and_offset(n, Utc))
}

pub fn parse_naive_datetime(raw: &str) -> Option<NaiveDateTime> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(n) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(n);
        }
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.naive_local());
    }
    None
}

pub fn format_utc_datetime(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%d %H:%M:%S%.6f").to_string()
}
