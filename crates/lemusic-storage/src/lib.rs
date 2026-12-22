use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use lemusic_domain::{
    AnalysisMethod, AnalysisStatus, AppSettings, BiliSearchCandidate, CacheStats, DomainError,
    DomainResult, ImportJob, ImportJobItem, ImportMatchStatus, MediaSource, PlayEvent,
    PlayEventType, Playlist, PlaylistDetail, QualityTier, RecognitionResult, Track,
    WorkSourceMapping, VERIFIED_LABELS,
};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

pub const LIKED_PLAYLIST_ID: &str = "system:liked";

pub struct Storage {
    conn: Mutex<Connection>,
    cache_dir: PathBuf,
    is_portable: bool,
}

mod recommendations;

impl Storage {
    pub fn open(db_path: &Path, cache_dir: &Path, is_portable: bool) -> DomainResult<Self> {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent).map_err(|e| DomainError::Storage(e.to_string()))?;
        }
        fs::create_dir_all(cache_dir).map_err(|e| DomainError::Storage(e.to_string()))?;

        let conn = Connection::open(db_path).map_err(|e| DomainError::Storage(e.to_string()))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA synchronous = NORMAL;",
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;

        let storage = Self {
            conn: Mutex::new(conn),
            cache_dir: cache_dir.to_path_buf(),
            is_portable,
        };
        storage.migrate()?;
        Ok(storage)
    }

    fn migrate(&self) -> DomainResult<()> {
        let conn = self.conn.lock();
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS recommendation_data (
                bucket TEXT NOT NULL, id TEXT NOT NULL, data TEXT NOT NULL,
                PRIMARY KEY(bucket,id)
            );
            CREATE TABLE IF NOT EXISTS media_sources (
                id              TEXT PRIMARY KEY,
                source_type     TEXT NOT NULL,
                bvid            TEXT,
                cid             INTEGER,
                part_index      INTEGER DEFAULT 1,
                origin_title    TEXT NOT NULL,
                uploader        TEXT NOT NULL DEFAULT '',
                uploader_mid    INTEGER,
                bili_tid        INTEGER,
                tags_json       TEXT NOT NULL DEFAULT '[]',
                cover_url       TEXT NOT NULL DEFAULT '',
                total_dur_ms    INTEGER NOT NULL DEFAULT 0,
                analysis_status TEXT NOT NULL DEFAULT 'pending',
                analysis_method TEXT,
                is_invalid      INTEGER NOT NULL DEFAULT 0,
                created_at      INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS tracks (
                id              TEXT PRIMARY KEY,
                source_id       TEXT NOT NULL REFERENCES media_sources(id) ON DELETE CASCADE,
                title           TEXT NOT NULL,
                artist          TEXT NOT NULL,
                album           TEXT,
                trim_start_ms   INTEGER NOT NULL DEFAULT 0,
                trim_end_ms     INTEGER NOT NULL DEFAULT 0,
                loudness_lufs   REAL,
                chromaprint     TEXT,
                audio_embedding BLOB,
                lyric_content   TEXT,
                lyric_offset_ms INTEGER NOT NULL DEFAULT 0,
                quality_tier    TEXT,
                is_user_edited  INTEGER NOT NULL DEFAULT 0,
                created_at      INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS playlists (
                id              TEXT PRIMARY KEY,
                name            TEXT NOT NULL,
                description     TEXT NOT NULL DEFAULT '',
                cover_url       TEXT NOT NULL DEFAULT '',
                origin_type     TEXT NOT NULL DEFAULT 'local',
                origin_ref      TEXT,
                sort_order      INTEGER NOT NULL DEFAULT 0,
                updated_at      INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS playlist_tracks (
                playlist_id     TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
                track_id        TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
                position        INTEGER NOT NULL DEFAULT 0,
                added_at        INTEGER NOT NULL,
                PRIMARY KEY (playlist_id, track_id)
            );

            CREATE TABLE IF NOT EXISTS play_events (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                track_id        TEXT NOT NULL,
                played_at       INTEGER NOT NULL,
                hour_of_day     INTEGER NOT NULL,
                listen_ms       INTEGER NOT NULL,
                completion_rate REAL NOT NULL,
                event_type      TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS import_jobs (
                id                   TEXT PRIMARY KEY,
                platform             TEXT NOT NULL,
                target_playlist_id   TEXT NOT NULL,
                target_playlist_name TEXT NOT NULL,
                total_count          INTEGER NOT NULL,
                processed_count      INTEGER NOT NULL DEFAULT 0,
                auto_ok_count        INTEGER NOT NULL DEFAULT 0,
                review_count         INTEGER NOT NULL DEFAULT 0,
                failed_count         INTEGER NOT NULL DEFAULT 0,
                status               TEXT NOT NULL,
                created_at           INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS import_job_items (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                job_id          TEXT NOT NULL REFERENCES import_jobs(id) ON DELETE CASCADE,
                raw_title       TEXT NOT NULL,
                raw_artist      TEXT NOT NULL DEFAULT '',
                raw_duration_ms INTEGER,
                match_status    TEXT NOT NULL DEFAULT 'pending',
                match_score     REAL NOT NULL DEFAULT 0.0,
                selected_bvid   TEXT,
                candidates_json TEXT NOT NULL DEFAULT '[]'
            );

            CREATE TABLE IF NOT EXISTS audio_cache (
                cache_key       TEXT PRIMARY KEY,
                file_path       TEXT NOT NULL,
                file_size_bytes INTEGER NOT NULL,
                quality_id      INTEGER NOT NULL,
                is_pinned       INTEGER NOT NULL DEFAULT 0,
                last_accessed   INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS kv_settings (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS work_source_map (
                work_key    TEXT PRIMARY KEY,
                bvid        TEXT NOT NULL,
                cid         INTEGER,
                part_index  INTEGER NOT NULL DEFAULT 1,
                title       TEXT NOT NULL DEFAULT '',
                artist      TEXT NOT NULL DEFAULT '',
                score       REAL NOT NULL DEFAULT 0.0,
                user_pinned INTEGER NOT NULL DEFAULT 0,
                updated_at  INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_tracks_source ON tracks(source_id);
            CREATE INDEX IF NOT EXISTS idx_media_sources_bvid ON media_sources(bvid);
            CREATE INDEX IF NOT EXISTS idx_play_events_time ON play_events(played_at DESC);
            CREATE INDEX IF NOT EXISTS idx_import_items_job ON import_job_items(job_id);
            "#,
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;

        // Ensure default "我喜欢" playlist exists
        let now = Utc::now().timestamp();
        conn.execute(
            "INSERT OR IGNORE INTO playlists (id, name, description, cover_url, origin_type, sort_order, updated_at)
             VALUES (?1, '我喜欢', '收藏的喜爱音乐', '', 'liked', -100, ?2)",
            params![LIKED_PLAYLIST_ID, now],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;

        Ok(())
    }

    pub fn load_settings(&self) -> DomainResult<AppSettings> {
        let conn = self.conn.lock();
        let json: Option<String> = conn
            .query_row(
                "SELECT value FROM kv_settings WHERE key = 'app_settings'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        match json {
            Some(s) => serde_json::from_str(&s).map_err(|e| DomainError::Parse(e.to_string())),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> DomainResult<()> {
        let conn = self.conn.lock();
        let json = serde_json::to_string(settings).map_err(|e| DomainError::Parse(e.to_string()))?;
        conn.execute(
            "INSERT OR REPLACE INTO kv_settings (key, value) VALUES ('app_settings', ?1)",
            params![json],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn upsert_media_source(&self, source: &MediaSource) -> DomainResult<()> {
        let conn = self.conn.lock();
        let tags_json =
            serde_json::to_string(&source.tags).map_err(|e| DomainError::Parse(e.to_string()))?;
        let status_str = serde_json::to_string(&source.analysis_status)
            .unwrap_or_else(|_| "\"pending\"".into())
            .trim_matches('"')
            .to_string();
        let method_str = source.analysis_method.map(|m| {
            serde_json::to_string(&m)
                .unwrap_or_default()
                .trim_matches('"')
                .to_string()
        });

        conn.execute(
            "INSERT INTO media_sources
             (id, source_type, bvid, cid, part_index, origin_title, uploader, uploader_mid,
              bili_tid, tags_json, cover_url, total_dur_ms, analysis_status, analysis_method, is_invalid, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)
             ON CONFLICT(id) DO UPDATE SET
              origin_title = excluded.origin_title,
              uploader = excluded.uploader,
              uploader_mid = COALESCE(excluded.uploader_mid, media_sources.uploader_mid),
              bili_tid = COALESCE(excluded.bili_tid, media_sources.bili_tid),
              tags_json = CASE WHEN excluded.tags_json != '[]' THEN excluded.tags_json ELSE media_sources.tags_json END,
              cover_url = CASE WHEN excluded.cover_url != '' THEN excluded.cover_url ELSE media_sources.cover_url END,
              total_dur_ms = CASE WHEN excluded.total_dur_ms > 0 THEN excluded.total_dur_ms ELSE media_sources.total_dur_ms END,
              is_invalid = excluded.is_invalid",
            params![
                source.id,
                source.source_type,
                source.bvid,
                source.cid.map(|v| v as i64),
                source.part_index,
                source.origin_title,
                source.uploader,
                source.uploader_mid.map(|v| v as i64),
                source.bili_tid.map(|v| v as i64),
                tags_json,
                source.cover_url,
                source.total_dur_ms as i64,
                status_str,
                method_str,
                if source.is_invalid { 1 } else { 0 },
                source.created_at,
            ],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn upsert_track(&self, track: &Track) -> DomainResult<()> {
        let source = MediaSource {
            id: track.source_id.clone(),
            source_type: if track.bvid.is_some() {
                "bilibili".to_string()
            } else {
                "local".to_string()
            },
            bvid: track.bvid.clone(),
            cid: track.cid,
            part_index: track.part_index,
            origin_title: track.origin_title.clone(),
            uploader: track.artist.clone(),
            uploader_mid: None,
            bili_tid: None,
            tags: vec![],
            cover_url: track.cover_url.clone(),
            total_dur_ms: track.total_dur_ms,
            analysis_status: track.analysis_status,
            analysis_method: track.analysis_method,
            is_invalid: track.is_invalid,
            created_at: track.created_at,
        };
        self.upsert_media_source(&source)?;

        let conn = self.conn.lock();
        let emb_bytes = track.audio_embedding.as_ref().map(|v| floats_to_bytes(v));
        let tier_str = track.quality_tier.map(|q| {
            serde_json::to_string(&q)
                .unwrap_or_default()
                .trim_matches('"')
                .to_string()
        });

        conn.execute(
            "INSERT INTO tracks
             (id, source_id, title, artist, album, trim_start_ms, trim_end_ms, loudness_lufs,
              chromaprint, audio_embedding, lyric_content, lyric_offset_ms, quality_tier, is_user_edited, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
             ON CONFLICT(id) DO UPDATE SET
              title = CASE WHEN tracks.is_user_edited = 1 AND excluded.is_user_edited = 0 THEN tracks.title ELSE excluded.title END,
              artist = CASE WHEN tracks.is_user_edited = 1 AND excluded.is_user_edited = 0 THEN tracks.artist ELSE excluded.artist END,
              album = COALESCE(excluded.album, tracks.album),
              trim_start_ms = CASE WHEN tracks.is_user_edited = 1 AND excluded.is_user_edited = 0 THEN tracks.trim_start_ms ELSE excluded.trim_start_ms END,
              trim_end_ms = CASE WHEN tracks.is_user_edited = 1 AND excluded.is_user_edited = 0 THEN tracks.trim_end_ms ELSE excluded.trim_end_ms END,
              loudness_lufs = COALESCE(excluded.loudness_lufs, tracks.loudness_lufs),
              chromaprint = COALESCE(excluded.chromaprint, tracks.chromaprint),
              audio_embedding = COALESCE(excluded.audio_embedding, tracks.audio_embedding),
              lyric_content = COALESCE(excluded.lyric_content, tracks.lyric_content),
              lyric_offset_ms = excluded.lyric_offset_ms,
              quality_tier = COALESCE(excluded.quality_tier, tracks.quality_tier),
              is_user_edited = MAX(tracks.is_user_edited, excluded.is_user_edited)",
            params![
                track.id,
                track.source_id,
                track.title,
                track.artist,
                track.album,
                track.trim_start_ms as i64,
                track.trim_end_ms as i64,
                track.loudness_lufs,
                track.chromaprint,
                emb_bytes,
                track.lyric_content,
                track.lyric_offset_ms,
                tier_str,
                if track.is_user_edited { 1 } else { 0 },
                track.created_at,
            ],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn apply_recognition(&self, track_id: &str, res: &RecognitionResult) -> DomainResult<Option<Track>> {
        let conn = self.conn.lock();
        let method_str = serde_json::to_string(&res.method)
            .unwrap_or_else(|_| "\"acoustic_ai\"".into())
            .trim_matches('"')
            .to_string();

        conn.execute(
            "UPDATE media_sources SET analysis_status = 'done', analysis_method = ?1 WHERE id = ?2",
            params![method_str, res.source_id],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;

        let (start_ms, end_ms) = if let Some(first) = res.segments.first() {
            (first.start_ms, first.end_ms)
        } else {
            (0, 0)
        };
        let emb_bytes = res.audio_embedding.as_ref().map(|v| floats_to_bytes(v));

        conn.execute(
            "UPDATE tracks SET
              title = CASE WHEN is_user_edited = 0 AND ?1 != '' THEN ?1 ELSE title END,
              artist = CASE WHEN is_user_edited = 0 AND ?2 != '' THEN ?2 ELSE artist END,
              album = COALESCE(?3, album),
              trim_start_ms = CASE WHEN is_user_edited = 0 AND ?5 > 0 THEN ?4 ELSE trim_start_ms END,
              trim_end_ms = CASE WHEN is_user_edited = 0 AND ?5 > 0 THEN ?5 ELSE trim_end_ms END,
              loudness_lufs = COALESCE(?6, loudness_lufs),
              chromaprint = COALESCE(?7, chromaprint),
              audio_embedding = COALESCE(?8, audio_embedding),
              lyric_content = COALESCE(?9, lyric_content)
             WHERE id = ?10",
            params![
                res.cleaned_title,
                res.cleaned_artist,
                res.album,
                start_ms as i64,
                end_ms as i64,
                res.loudness_lufs,
                res.chromaprint,
                emb_bytes,
                res.lyric_content,
                track_id,
            ],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        drop(conn);
        self.get_track(track_id)
    }

    pub fn update_track_trim(
        &self,
        track_id: &str,
        trim_start_ms: u64,
        trim_end_ms: u64,
    ) -> DomainResult<Option<Track>> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE tracks SET trim_start_ms = ?1, trim_end_ms = ?2, is_user_edited = 1 WHERE id = ?3",
            params![trim_start_ms as i64, trim_end_ms as i64, track_id],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        conn.execute(
            "UPDATE media_sources SET analysis_status = 'done', analysis_method = 'manual'
             WHERE id = (SELECT source_id FROM tracks WHERE id = ?1)",
            params![track_id],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        drop(conn);
        self.get_track(track_id)
    }

    /// A late network response must never attach lyrics to an edited song.
    pub fn save_lyrics(&self, track: &Track, content: &str) -> DomainResult<bool> {
        let changed = self.conn.lock().execute(
            "UPDATE tracks SET lyric_content = ?1 WHERE id = ?2 AND title = ?3 AND artist = ?4
             AND trim_start_ms = ?5 AND trim_end_ms = ?6 AND lyric_content IS ?7",
            params![content, track.id, track.title, track.artist, track.trim_start_ms as i64,
                    track.trim_end_ms as i64, track.lyric_content],
        ).map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(changed == 1)
    }

    pub fn update_track_metadata(
        &self,
        track_id: &str,
        title: &str,
        artist: &str,
        album: Option<&str>,
        lyric_offset_ms: i64,
    ) -> DomainResult<Option<Track>> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE tracks SET lyric_content = CASE WHEN title = ?1 AND artist = ?2 THEN lyric_content END,
             title = ?1, artist = ?2, album = ?3, lyric_offset_ms = ?4, is_user_edited = 1
             WHERE id = ?5",
            params![title, artist, album, lyric_offset_ms, track_id],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        drop(conn);
        self.get_track(track_id)
    }

    pub fn get_track(&self, track_id: &str) -> DomainResult<Option<Track>> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT t.id, t.source_id, s.bvid, s.cid, s.part_index, t.title, s.origin_title,
                    t.artist, t.album, s.cover_url, s.total_dur_ms, t.trim_start_ms, t.trim_end_ms,
                    t.loudness_lufs, t.chromaprint, t.audio_embedding, t.lyric_content, t.lyric_offset_ms,
                    s.analysis_status, s.analysis_method, t.quality_tier, t.is_user_edited, s.is_invalid, t.created_at,
                    EXISTS(SELECT 1 FROM playlist_tracks pt WHERE pt.playlist_id = ?2 AND pt.track_id = t.id)
             FROM tracks t
             JOIN media_sources s ON t.source_id = s.id
             WHERE t.id = ?1",
            params![track_id, LIKED_PLAYLIST_ID],
            row_to_track,
        )
        .optional()
        .map_err(|e| DomainError::Storage(e.to_string()))
    }

    pub fn list_all_tracks(&self, limit: usize) -> DomainResult<Vec<Track>> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT t.id, t.source_id, s.bvid, s.cid, s.part_index, t.title, s.origin_title,
                        t.artist, t.album, s.cover_url, s.total_dur_ms, t.trim_start_ms, t.trim_end_ms,
                        t.loudness_lufs, t.chromaprint, t.audio_embedding, t.lyric_content, t.lyric_offset_ms,
                        s.analysis_status, s.analysis_method, t.quality_tier, t.is_user_edited, s.is_invalid, t.created_at,
                        EXISTS(SELECT 1 FROM playlist_tracks pt WHERE pt.playlist_id = ?1 AND pt.track_id = t.id)
                 FROM tracks t
                 JOIN media_sources s ON t.source_id = s.id
                 ORDER BY t.created_at DESC
                 LIMIT ?2",
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        let rows = stmt
            .query_map(params![LIKED_PLAYLIST_ID, limit as i64], row_to_track)
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| DomainError::Storage(e.to_string()))
    }

    pub fn create_playlist(
        &self,
        name: &str,
        description: &str,
        origin_type: &str,
        origin_ref: Option<&str>,
    ) -> DomainResult<Playlist> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().timestamp();
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO playlists (id, name, description, cover_url, origin_type, origin_ref, sort_order, updated_at)
             VALUES (?1, ?2, ?3, '', ?4, ?5, 0, ?6)",
            params![id, name, description, origin_type, origin_ref, now],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;

        Ok(Playlist {
            id,
            name: name.to_string(),
            description: description.to_string(),
            cover_url: String::new(),
            origin_type: origin_type.to_string(),
            origin_ref: origin_ref.map(|s| s.to_string()),
            track_count: 0,
            sort_order: 0,
            updated_at: now,
        })
    }

    pub fn delete_playlist(&self, playlist_id: &str) -> DomainResult<()> {
        if playlist_id == LIKED_PLAYLIST_ID {
            return Err(DomainError::InvalidInput("不能删除系统歌单“我喜欢”".into()));
        }
        let conn = self.conn.lock();
        conn.execute("DELETE FROM playlists WHERE id = ?1", params![playlist_id])
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_playlists(&self) -> DomainResult<Vec<Playlist>> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT p.id, p.name, p.description,
                        COALESCE(NULLIF(p.cover_url, ''), (
                            SELECT s.cover_url FROM playlist_tracks pt
                            JOIN tracks t ON pt.track_id = t.id
                            JOIN media_sources s ON t.source_id = s.id
                            WHERE pt.playlist_id = p.id
                            ORDER BY pt.position ASC, pt.added_at DESC LIMIT 1
                        ), ''),
                        p.origin_type, p.origin_ref,
                        (SELECT COUNT(*) FROM playlist_tracks pt WHERE pt.playlist_id = p.id),
                        p.sort_order, p.updated_at
                 FROM playlists p
                 ORDER BY p.sort_order ASC, p.updated_at DESC",
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        let rows = stmt
            .query_map([], |r| {
                Ok(Playlist {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    description: r.get(2)?,
                    cover_url: r.get(3)?,
                    origin_type: r.get(4)?,
                    origin_ref: r.get(5)?,
                    track_count: r.get::<_, i64>(6)? as usize,
                    sort_order: r.get(7)?,
                    updated_at: r.get(8)?,
                })
            })
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| DomainError::Storage(e.to_string()))
    }

    pub fn get_playlist_detail(&self, playlist_id: &str) -> DomainResult<PlaylistDetail> {
        let playlists = self.list_playlists()?;
        let playlist = playlists
            .into_iter()
            .find(|p| p.id == playlist_id)
            .ok_or_else(|| DomainError::NotFound(format!("歌单不存在: {playlist_id}")))?;

        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT t.id, t.source_id, s.bvid, s.cid, s.part_index, t.title, s.origin_title,
                        t.artist, t.album, s.cover_url, s.total_dur_ms, t.trim_start_ms, t.trim_end_ms,
                        t.loudness_lufs, t.chromaprint, t.audio_embedding, t.lyric_content, t.lyric_offset_ms,
                        s.analysis_status, s.analysis_method, t.quality_tier, t.is_user_edited, s.is_invalid, t.created_at,
                        EXISTS(SELECT 1 FROM playlist_tracks pt2 WHERE pt2.playlist_id = ?2 AND pt2.track_id = t.id)
                 FROM playlist_tracks pt
                 JOIN tracks t ON pt.track_id = t.id
                 JOIN media_sources s ON t.source_id = s.id
                 WHERE pt.playlist_id = ?1
                 ORDER BY pt.position ASC, pt.added_at DESC",
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        let rows = stmt
            .query_map(params![playlist_id, LIKED_PLAYLIST_ID], row_to_track)
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        let tracks = rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        Ok(PlaylistDetail { playlist, tracks })
    }

    pub fn add_track_to_playlist(&self, playlist_id: &str, track: &Track) -> DomainResult<()> {
        self.upsert_track(track)?;
        let now = Utc::now().timestamp();
        let conn = self.conn.lock();
        let next_pos: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_tracks WHERE playlist_id = ?1",
                params![playlist_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        conn.execute(
            "INSERT OR IGNORE INTO playlist_tracks (playlist_id, track_id, position, added_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![playlist_id, track.id, next_pos, now],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        conn.execute(
            "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
            params![now, playlist_id],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn remove_track_from_playlist(&self, playlist_id: &str, track_id: &str) -> DomainResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
            params![playlist_id, track_id],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn toggle_like(&self, track: &Track) -> DomainResult<bool> {
        self.upsert_track(track)?;
        let exists: bool = {
            let conn = self.conn.lock();
            conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2)",
                params![LIKED_PLAYLIST_ID, track.id],
                |r| r.get(0),
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?
        };

        if exists {
            self.remove_track_from_playlist(LIKED_PLAYLIST_ID, &track.id)?;
            Ok(false)
        } else {
            self.add_track_to_playlist(LIKED_PLAYLIST_ID, track)?;
            Ok(true)
        }
    }

    pub fn record_play_event(&self, event: &PlayEvent) -> DomainResult<()> {
        let conn = self.conn.lock();
        let ev_str = serde_json::to_string(&event.event_type)
            .unwrap_or_else(|_| "\"complete\"".into())
            .trim_matches('"')
            .to_string();
        conn.execute(
            "INSERT INTO play_events (track_id, played_at, hour_of_day, listen_ms, completion_rate, event_type)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                event.track_id,
                event.played_at,
                event.hour_of_day as i64,
                event.listen_ms as i64,
                event.completion_rate,
                ev_str,
            ],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_play_events(&self, limit: usize) -> DomainResult<Vec<PlayEvent>> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT track_id, played_at, hour_of_day, listen_ms, completion_rate, event_type
                 FROM play_events ORDER BY played_at DESC, id DESC LIMIT ?1",
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                let ev_str: String = r.get(5)?;
                let event_type = match ev_str.as_str() {
                    "search_play" => PlayEventType::SearchPlay,
                    "skip" => PlayEventType::Skip,
                    "like" => PlayEventType::Like,
                    "dislike" => PlayEventType::Dislike,
                    "repeat" => PlayEventType::Repeat,
                    _ => PlayEventType::Complete,
                };
                Ok(PlayEvent {
                    track_id: r.get(0)?,
                    played_at: r.get(1)?,
                    hour_of_day: r.get::<_, i64>(2)? as u8,
                    listen_ms: r.get::<_, i64>(3)? as u64,
                    completion_rate: r.get(4)?,
                    event_type,
                })
            })
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| DomainError::Storage(e.to_string()))
    }

    pub fn list_recent_tracks(&self, limit: usize) -> DomainResult<Vec<Track>> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT t.id, t.source_id, s.bvid, s.cid, s.part_index, t.title, s.origin_title,
                        t.artist, t.album, s.cover_url, s.total_dur_ms, t.trim_start_ms, t.trim_end_ms,
                        t.loudness_lufs, t.chromaprint, t.audio_embedding, t.lyric_content, t.lyric_offset_ms,
                        s.analysis_status, s.analysis_method, t.quality_tier, t.is_user_edited, s.is_invalid, t.created_at,
                        EXISTS(SELECT 1 FROM playlist_tracks pt WHERE pt.playlist_id = ?1 AND pt.track_id = t.id)
                 FROM (
                    SELECT track_id, MAX(played_at) AS last_played FROM play_events GROUP BY track_id
                 ) pe
                 JOIN tracks t ON pe.track_id = t.id
                 JOIN media_sources s ON t.source_id = s.id
                 ORDER BY pe.last_played DESC
                 LIMIT ?2",
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![LIKED_PLAYLIST_ID, limit as i64], row_to_track)
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| DomainError::Storage(e.to_string()))
    }

    // ---- Import Jobs ----

    pub fn create_import_job(&self, job: &ImportJob, items: &[(String, String, Option<u64>)]) -> DomainResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction().map_err(|e| DomainError::Storage(e.to_string()))?;
        tx.execute(
            "INSERT INTO import_jobs
             (id, platform, target_playlist_id, target_playlist_name, total_count, processed_count,
              auto_ok_count, review_count, failed_count, status, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                job.id,
                job.platform,
                job.target_playlist_id,
                job.target_playlist_name,
                job.total_count as i64,
                job.processed_count as i64,
                job.auto_ok_count as i64,
                job.review_count as i64,
                job.failed_count as i64,
                job.status,
                job.created_at,
            ],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;

        for (title, artist, dur) in items {
            tx.execute(
                "INSERT INTO import_job_items (job_id, raw_title, raw_artist, raw_duration_ms)
                 VALUES (?1, ?2, ?3, ?4)",
                params![job.id, title, artist, dur.map(|d| d as i64)],
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        }
        tx.commit().map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn reset_failed_imports(&self, job_id: &str) -> DomainResult<()> {
        let mut conn = self.conn.lock();
        let storage = |e: rusqlite::Error| DomainError::Storage(e.to_string());
        let tx = conn.transaction().map_err(storage)?;
        let changed = tx.execute(
            "UPDATE import_job_items SET match_status='pending', match_score=0,
                selected_bvid=NULL, candidates_json='[]'
             WHERE job_id=?1 AND match_status IN ('failed','search_error')
             AND EXISTS (SELECT 1 FROM import_jobs j JOIN playlists p ON p.id=j.target_playlist_id
                         WHERE j.id=?1)",
            params![job_id],
        ).map_err(storage)?;
        if changed == 0 {
            return Err(DomainError::InvalidInput("没有可重试的歌曲，或目标歌单已删除".into()));
        }
        tx.execute(
            "UPDATE import_jobs SET status='paused', failed_count=0,
             processed_count=(SELECT count(*) FROM import_job_items WHERE job_id=?1 AND match_status!='pending'),
             auto_ok_count=(SELECT count(*) FROM import_job_items WHERE job_id=?1 AND match_status='auto_ok'),
             review_count=(SELECT count(*) FROM import_job_items WHERE job_id=?1 AND match_status='review')
             WHERE id=?1", params![job_id],
        ).map_err(storage)?;
        tx.commit().map_err(storage)
    }

    pub fn update_import_job(&self, job: &ImportJob) -> DomainResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE import_jobs SET processed_count=?1, auto_ok_count=?2, review_count=?3,
             failed_count=?4, status=?5 WHERE id=?6",
            params![
                job.processed_count as i64,
                job.auto_ok_count as i64,
                job.review_count as i64,
                job.failed_count as i64,
                job.status,
                job.id,
            ],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn update_import_item(
        &self,
        item_id: i64,
        status: ImportMatchStatus,
        score: f32,
        selected_bvid: Option<&str>,
        candidates: &[BiliSearchCandidate],
    ) -> DomainResult<()> {
        let conn = self.conn.lock();
        let status_str = match status {
            ImportMatchStatus::Pending => "pending",
            ImportMatchStatus::AutoOk => "auto_ok",
            ImportMatchStatus::Review => "review",
            ImportMatchStatus::Failed => "failed",
            ImportMatchStatus::SearchError => "search_error",
        };
        let cand_json =
            serde_json::to_string(candidates).map_err(|e| DomainError::Parse(e.to_string()))?;
        conn.execute(
            "UPDATE import_job_items SET match_status=?1, match_score=?2, selected_bvid=?3, candidates_json=?4
             WHERE id=?5",
            params![status_str, score, selected_bvid, cand_json, item_id],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_import_jobs(&self) -> DomainResult<Vec<ImportJob>> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT id, platform, target_playlist_id, target_playlist_name, total_count,
                        processed_count, auto_ok_count, review_count, failed_count, status, created_at
                 FROM import_jobs ORDER BY created_at DESC LIMIT 30",
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ImportJob {
                    id: r.get(0)?,
                    platform: r.get(1)?,
                    target_playlist_id: r.get(2)?,
                    target_playlist_name: r.get(3)?,
                    total_count: r.get::<_, i64>(4)? as usize,
                    processed_count: r.get::<_, i64>(5)? as usize,
                    auto_ok_count: r.get::<_, i64>(6)? as usize,
                    review_count: r.get::<_, i64>(7)? as usize,
                    failed_count: r.get::<_, i64>(8)? as usize,
                    status: r.get(9)?,
                    created_at: r.get(10)?,
                })
            })
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| DomainError::Storage(e.to_string()))
    }

    pub fn list_import_job_items(&self, job_id: &str) -> DomainResult<Vec<ImportJobItem>> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT id, job_id, raw_title, raw_artist, raw_duration_ms, match_status,
                        match_score, selected_bvid, candidates_json
                 FROM import_job_items WHERE job_id = ?1 ORDER BY id ASC",
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![job_id], |r| {
                let st: String = r.get(5)?;
                let match_status = match st.as_str() {
                    "auto_ok" => ImportMatchStatus::AutoOk,
                    "review" => ImportMatchStatus::Review,
                    "failed" => ImportMatchStatus::Failed,
                    "search_error" => ImportMatchStatus::SearchError,
                    _ => ImportMatchStatus::Pending,
                };
                let cjson: String = r.get(8)?;
                let candidates: Vec<BiliSearchCandidate> =
                    serde_json::from_str(&cjson).unwrap_or_default();
                Ok(ImportJobItem {
                    id: r.get(0)?,
                    job_id: r.get(1)?,
                    raw_title: r.get(2)?,
                    raw_artist: r.get(3)?,
                    raw_duration_ms: r.get::<_, Option<i64>>(4)?.map(|v| v as u64),
                    match_status,
                    match_score: r.get(6)?,
                    selected_bvid: r.get(7)?,
                    candidates,
                })
            })
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| DomainError::Storage(e.to_string()))
    }

    // ---- Audio Disk Cache (LRU) ----

    pub fn cache_path_for(&self, cache_key: &str) -> PathBuf {
        let safe = cache_key.replace([':', '/', '\\'], "_");
        self.cache_dir.join(format!("{safe}.audio"))
    }

    pub fn get_cached_audio(&self, cache_key: &str) -> DomainResult<Option<PathBuf>> {
        let conn = self.conn.lock();
        let path_str: Option<String> = conn
            .query_row(
                "SELECT file_path FROM audio_cache WHERE cache_key = ?1",
                params![cache_key],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        if let Some(p) = path_str {
            let pb = PathBuf::from(&p);
            if pb.exists() {
                let _ = conn.execute(
                    "UPDATE audio_cache SET last_accessed = ?1 WHERE cache_key = ?2",
                    params![Utc::now().timestamp(), cache_key],
                );
                return Ok(Some(pb));
            } else {
                let _ = conn.execute(
                    "DELETE FROM audio_cache WHERE cache_key = ?1",
                    params![cache_key],
                );
            }
        }

        // Cross-user shared cache adoption: if another user already cached this track on disk, reuse it immediately
        let shared_path = self.cache_path_for(cache_key);
        if let Ok(meta) = fs::metadata(&shared_path) {
            if meta.is_file() && meta.len() > 0 {
                let quality_id = cache_key
                    .rsplit(':')
                    .next()
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(0);
                let _ = conn.execute(
                    "INSERT OR REPLACE INTO audio_cache (cache_key, file_path, file_size_bytes, quality_id, is_pinned, last_accessed)
                     VALUES (?1, ?2, ?3, ?4, 0, ?5)",
                    params![
                        cache_key,
                        shared_path.to_string_lossy().to_string(),
                        meta.len() as i64,
                        quality_id,
                        Utc::now().timestamp(),
                    ],
                );
                return Ok(Some(shared_path));
            }
        }

        Ok(None)
    }

    pub fn put_cached_audio(
        &self,
        cache_key: &str,
        quality_id: u32,
        bytes: &[u8],
        max_cache_mb: u64,
    ) -> DomainResult<PathBuf> {
        fs::create_dir_all(&self.cache_dir).map_err(|e| DomainError::Storage(e.to_string()))?;
        let path = self.cache_path_for(cache_key);
        // Atomic write via temp file + rename to prevent torn reads across concurrent multi-user requests
        let tmp_path = self
            .cache_dir
            .join(format!(".tmp-{}.audio", Uuid::new_v4().simple()));
        fs::write(&tmp_path, bytes).map_err(|e| DomainError::Storage(e.to_string()))?;
        if let Err(rename_err) = fs::rename(&tmp_path, &path) {
            if path.exists() {
                let _ = fs::remove_file(&tmp_path);
            } else {
                let _ = fs::remove_file(&tmp_path);
                return Err(DomainError::Storage(rename_err.to_string()));
            }
        }

        let now = Utc::now().timestamp();
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR REPLACE INTO audio_cache (cache_key, file_path, file_size_bytes, quality_id, is_pinned, last_accessed)
             VALUES (?1, ?2, ?3, ?4, 0, ?5)",
            params![
                cache_key,
                path.to_string_lossy().to_string(),
                bytes.len() as i64,
                quality_id as i64,
                now,
            ],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        drop(conn);

        self.evict_cache_lru(max_cache_mb * 1024 * 1024)?;
        Ok(path)
    }

    pub fn evict_cache_lru(&self, max_bytes: u64) -> DomainResult<()> {
        let conn = self.conn.lock();
        let mut total: u64 = conn
            .query_row(
                "SELECT COALESCE(SUM(file_size_bytes), 0) FROM audio_cache",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0) as u64;

        if total <= max_bytes {
            return Ok(());
        }

        let mut stmt = conn
            .prepare(
                "SELECT cache_key, file_path, file_size_bytes FROM audio_cache
                 WHERE is_pinned = 0 ORDER BY last_accessed ASC",
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        let candidates: Vec<(String, String, u64)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)? as u64,
                ))
            })
            .map_err(|e| DomainError::Storage(e.to_string()))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);

        for (key, path, size) in candidates {
            if total <= max_bytes {
                break;
            }
            let _ = fs::remove_file(&path);
            let _ = conn.execute("DELETE FROM audio_cache WHERE cache_key = ?1", params![key]);
            total = total.saturating_sub(size);
        }
        Ok(())
    }

    pub fn clear_audio_cache(&self) -> DomainResult<()> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare("SELECT file_path FROM audio_cache")
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        let paths: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .map_err(|e| DomainError::Storage(e.to_string()))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);

        for p in paths {
            let _ = fs::remove_file(p);
        }
        // Also remove any shared-cache .audio files created by other tenants
        if let Ok(entries) = fs::read_dir(&self.cache_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("audio") {
                    let _ = fs::remove_file(path);
                }
            }
        }
        conn.execute("DELETE FROM audio_cache", [])
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn cache_stats(&self, max_cache_mb: u64) -> DomainResult<CacheStats> {
        let mut count: usize = 0;
        let mut bytes: u64 = 0;
        if let Ok(entries) = fs::read_dir(&self.cache_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let is_audio = path.extension().and_then(|e| e.to_str()) == Some("audio");
                let is_tmp = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with(".tmp-"))
                    .unwrap_or(false);
                if is_audio && !is_tmp {
                    if let Ok(meta) = entry.metadata() {
                        count += 1;
                        bytes = bytes.saturating_add(meta.len());
                    }
                }
            }
        }
        Ok(CacheStats {
            entry_count: count,
            total_bytes: bytes,
            max_bytes: max_cache_mb * 1024 * 1024,
            cache_dir: self.cache_dir.to_string_lossy().to_string(),
            is_portable: self.is_portable,
        })
    }

    pub fn export_backup_json(&self) -> DomainResult<String> {
        let playlists = self.list_playlists()?;
        let mut details = Vec::new();
        for p in playlists {
            if let Ok(d) = self.get_playlist_detail(&p.id) {
                details.push(d);
            }
        }
        let settings = self.load_settings()?;
        let feedback: Vec<serde_json::Value> = self.rec_list("feedback").unwrap_or_default();
        let payload = serde_json::json!({
            "version": 2,
            "exported_at": Utc::now().timestamp(),
            "settings": settings,
            "playlists": details,
            "recommendation_feedback": feedback,
        });
        serde_json::to_string_pretty(&payload).map_err(|e| DomainError::Parse(e.to_string()))
    }

    // ---- Search Hydration, Known Artists & Persistent Work-Source Bindings ----

    pub fn get_work_source(&self, work_key: &str) -> DomainResult<Option<WorkSourceMapping>> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT work_key, bvid, cid, part_index, title, artist, score, user_pinned, updated_at
             FROM work_source_map WHERE work_key = ?1",
            params![work_key],
            |r| {
                Ok(WorkSourceMapping {
                    work_key: r.get(0)?,
                    bvid: r.get(1)?,
                    cid: r.get::<_, Option<i64>>(2)?.map(|v| v as u64),
                    part_index: r.get::<_, i64>(3)? as u32,
                    title: r.get(4)?,
                    artist: r.get(5)?,
                    score: r.get(6)?,
                    user_pinned: r.get::<_, i64>(7)? != 0,
                    updated_at: r.get(8)?,
                })
            },
        )
        .optional()
        .map_err(|e| DomainError::Storage(e.to_string()))
    }

    pub fn put_work_source(&self, mapping: &WorkSourceMapping) -> DomainResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO work_source_map
             (work_key, bvid, cid, part_index, title, artist, score, user_pinned, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(work_key) DO UPDATE SET
               bvid = excluded.bvid,
               cid = excluded.cid,
               part_index = excluded.part_index,
               title = excluded.title,
               artist = excluded.artist,
               score = excluded.score,
               user_pinned = excluded.user_pinned,
               updated_at = excluded.updated_at",
            params![
                mapping.work_key,
                mapping.bvid,
                mapping.cid.map(|v| v as i64),
                mapping.part_index as i64,
                mapping.title,
                mapping.artist,
                mapping.score,
                if mapping.user_pinned { 1 } else { 0 },
                mapping.updated_at,
            ],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn get_work_sources_batch(
        &self,
        keys: &[String],
    ) -> DomainResult<HashMap<String, WorkSourceMapping>> {
        let mut out = HashMap::new();
        if keys.is_empty() {
            return Ok(out);
        }
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT work_key, bvid, cid, part_index, title, artist, score, user_pinned, updated_at
                 FROM work_source_map WHERE work_key = ?1",
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        for k in keys {
            if let Some(m) = stmt
                .query_row(params![k], |r| {
                    Ok(WorkSourceMapping {
                        work_key: r.get(0)?,
                        bvid: r.get(1)?,
                        cid: r.get::<_, Option<i64>>(2)?.map(|v| v as u64),
                        part_index: r.get::<_, i64>(3)? as u32,
                        title: r.get(4)?,
                        artist: r.get(5)?,
                        score: r.get(6)?,
                        user_pinned: r.get::<_, i64>(7)? != 0,
                        updated_at: r.get(8)?,
                    })
                })
                .optional()
                .map_err(|e| DomainError::Storage(e.to_string()))?
            {
                out.insert(k.clone(), m);
            }
        }
        Ok(out)
    }

    /// Batch-hydrate search results from SQLite: returns
    /// `(tracks_by_id, playlist_track_ids, library_bvids)`.
    pub fn hydrate_tracks_snapshot(
        &self,
        ids: &[String],
    ) -> DomainResult<(HashMap<String, Track>, HashSet<String>, HashSet<String>)> {
        let conn = self.conn.lock();
        let mut by_id = HashMap::new();

        if !ids.is_empty() {
            let mut stmt = conn
                .prepare(
                    "SELECT t.id, t.source_id, s.bvid, s.cid, s.part_index, t.title, s.origin_title,
                            t.artist, t.album, s.cover_url, s.total_dur_ms, t.trim_start_ms, t.trim_end_ms,
                            t.loudness_lufs, t.chromaprint, t.audio_embedding, t.lyric_content, t.lyric_offset_ms,
                            s.analysis_status, s.analysis_method, t.quality_tier, t.is_user_edited, s.is_invalid, t.created_at,
                            EXISTS(SELECT 1 FROM playlist_tracks pt WHERE pt.playlist_id = ?2 AND pt.track_id = t.id)
                     FROM tracks t
                     JOIN media_sources s ON t.source_id = s.id
                     WHERE t.id = ?1",
                )
                .map_err(|e| DomainError::Storage(e.to_string()))?;

            for id in ids {
                if let Some(track) = stmt
                    .query_row(params![id, LIKED_PLAYLIST_ID], row_to_track)
                    .optional()
                    .map_err(|e| DomainError::Storage(e.to_string()))?
                {
                    by_id.insert(id.clone(), track);
                }
            }
        }

        let mut playlist_ids = HashSet::new();
        let mut library_bvids = HashSet::new();
        {
            let mut stmt = conn
                .prepare(
                    "SELECT DISTINCT pt.track_id, s.bvid
                     FROM playlist_tracks pt
                     JOIN tracks t ON pt.track_id = t.id
                     JOIN media_sources s ON t.source_id = s.id",
                )
                .map_err(|e| DomainError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))
                .map_err(|e| DomainError::Storage(e.to_string()))?;
            for row in rows.flatten() {
                playlist_ids.insert(row.0);
                if let Some(b) = row.1 {
                    if !b.is_empty() {
                        library_bvids.insert(b);
                    }
                }
            }
        }

        Ok((by_id, playlist_ids, library_bvids))
    }

    /// Collect known artist names from local tracks & offline verified-label songs.
    pub fn list_known_artists(&self) -> DomainResult<HashSet<String>> {
        let mut artists = HashSet::new();
        let conn = self.conn.lock();
        {
            let mut stmt = conn
                .prepare("SELECT DISTINCT artist FROM tracks WHERE artist != '' AND artist != '未知歌手' LIMIT 2000")
                .map_err(|e| DomainError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| DomainError::Storage(e.to_string()))?;
            for a in rows.flatten() {
                artists.insert(a);
            }
        }
        drop(conn);
        // Also collect from offline verified-label catalog songs
        for v in self.rec_list::<serde_json::Value>("songs").unwrap_or_default() {
            if let Some(a) = v.pointer("/track/artist").and_then(|x| x.as_str()) {
                if !a.is_empty() && a != "未知歌手" {
                    artists.insert(a.to_string());
                }
            }
        }
        Ok(artists)
    }

    /// Collect all strictly verified label MIDs (built-in + runtime verified in `recommendation_data`).
    pub fn list_verified_label_mids(&self) -> DomainResult<HashSet<u64>> {
        let mut mids = HashSet::new();
        for &(name, id) in VERIFIED_LABELS {
            if id != 0 {
                mids.insert(id);
            } else if let Ok(Some(verified)) = self.rec_get::<u64>("verified", name) {
                if verified != 0 {
                    mids.insert(verified);
                }
            }
        }
        Ok(mids)
    }

    /// Load offline verified-label catalog songs stored by recommender sync (for instant local search & source binding).
    pub fn list_offline_label_tracks(&self) -> DomainResult<Vec<(Track, u64, u64)>> {
        let mut out = Vec::new();
        for v in self.rec_list::<serde_json::Value>("songs").unwrap_or_default() {
            if let Some(track_val) = v.get("track") {
                if let Ok(track) = serde_json::from_value::<Track>(track_val.clone()) {
                    let mid = v.get("mid").and_then(|x| x.as_u64()).unwrap_or(0);
                    let plays = v.get("plays").and_then(|x| x.as_u64()).unwrap_or(0);
                    out.push((track, mid, plays));
                }
            }
        }
        Ok(out)
    }
}

fn row_to_track(r: &rusqlite::Row<'_>) -> rusqlite::Result<Track> {
    let status_str: String = r.get(18)?;
    let analysis_status = match status_str.as_str() {
        "running" => AnalysisStatus::Running,
        "done" => AnalysisStatus::Done,
        "failed" => AnalysisStatus::Failed,
        _ => AnalysisStatus::Pending,
    };
    let method_str: Option<String> = r.get(19)?;
    let analysis_method = method_str.as_deref().and_then(|s| match s {
        "chapter" => Some(AnalysisMethod::Chapter),
        "description" => Some(AnalysisMethod::Description),
        "comment" => Some(AnalysisMethod::Comment),
        "acoustic_ai" => Some(AnalysisMethod::AcousticAi),
        "onnx_ai" => Some(AnalysisMethod::OnnxAi),
        "manual" => Some(AnalysisMethod::Manual),
        _ => None,
    });
    let tier_str: Option<String> = r.get(20)?;
    let quality_tier = tier_str.as_deref().and_then(|s| match s {
        "hi_res" => Some(QualityTier::HiRes),
        "dolby" => Some(QualityTier::Dolby),
        "high192k" => Some(QualityTier::High192k),
        "medium132k" => Some(QualityTier::Medium132k),
        "low64k" => Some(QualityTier::Low64k),
        "local" => Some(QualityTier::Local),
        _ => None,
    });
    let emb_blob: Option<Vec<u8>> = r.get(15)?;
    let audio_embedding = emb_blob.map(|b| bytes_to_floats(&b));
    let total_dur_ms = r.get::<_, i64>(10)? as u64;
    let trim_end_raw = r.get::<_, i64>(12)? as u64;
    let trim_end_ms = if trim_end_raw == 0 {
        total_dur_ms
    } else {
        trim_end_raw
    };

    Ok(Track {
        id: r.get(0)?,
        source_id: r.get(1)?,
        bvid: r.get(2)?,
        cid: r.get::<_, Option<i64>>(3)?.map(|v| v as u64),
        part_index: r.get::<_, i64>(4)? as u32,
        title: r.get(5)?,
        origin_title: r.get(6)?,
        artist: r.get(7)?,
        album: r.get(8)?,
        cover_url: r.get(9)?,
        total_dur_ms,
        trim_start_ms: r.get::<_, i64>(11)? as u64,
        trim_end_ms,
        loudness_lufs: r.get(13)?,
        chromaprint: r.get(14)?,
        audio_embedding,
        lyric_content: r.get(16)?,
        lyric_offset_ms: r.get(17)?,
        analysis_status,
        analysis_method,
        quality_tier,
        is_user_edited: r.get::<_, i64>(21)? != 0,
        is_invalid: r.get::<_, i64>(22)? != 0,
        created_at: r.get(23)?,
        is_liked: r.get::<_, bool>(24)?,
    })
}

fn floats_to_bytes(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for &f in v {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out
}

fn bytes_to_floats(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

#[cfg(test)]
mod lyric_tests {
    use super::*;

    #[test]
    fn cache_survives_offset_but_not_renames_or_stale_results() {
        let db = Storage {
            conn: Mutex::new(Connection::open_in_memory().unwrap()),
            cache_dir: PathBuf::new(),
            is_portable: false,
        };
        db.migrate().unwrap();
        db.conn.lock().execute_batch(
            "INSERT INTO media_sources(id, source_type, origin_title, created_at) VALUES ('s','bili','song',0);
             INSERT INTO tracks(id,source_id,title,artist,created_at) VALUES ('t','s','song','artist',0);"
        ).unwrap();
        let song = db.get_track("t").unwrap().unwrap();
        assert!(db.save_lyrics(&song, "lyrics").unwrap());
        assert!(!db.save_lyrics(&song, "late").unwrap());
        let edited = db.update_track_metadata("t", "song", "artist", None, 130).unwrap().unwrap();
        assert_eq!(edited.lyric_content.as_deref(), Some("lyrics"));
        let other = db.update_track_metadata("t", "other", "artist", None, 0).unwrap().unwrap();
        assert!(other.lyric_content.is_none());
        assert!(!db.save_lyrics(&song, "stale").unwrap());
    }
}

#[cfg(test)]
mod import_tests {
    use super::*;

    #[test]
    fn retry_only_resets_failed_and_search_errors() {
        let db = Storage {
            conn: Mutex::new(Connection::open_in_memory().unwrap()),
            cache_dir: PathBuf::new(),
            is_portable: false,
        };
        db.migrate().unwrap();
        db.conn.lock().execute(
            "INSERT INTO playlists(id,name,updated_at) VALUES ('p','test',0)", [],
        ).unwrap();
        let job = ImportJob {
            id: "j".into(), platform: "qq".into(), target_playlist_id: "p".into(),
            target_playlist_name: "test".into(), total_count: 4, processed_count: 4,
            auto_ok_count: 1, review_count: 1, failed_count: 2,
            status: "completed".into(), created_at: 0,
        };
        db.create_import_job(&job, &vec![("song".into(), "artist".into(), None); 4]).unwrap();
        use ImportMatchStatus::*;
        let items = || db.list_import_job_items("j").unwrap();
        for (item, status) in items().iter().zip([AutoOk, Review, Failed, SearchError]) {
            db.update_import_item(item.id, status, 50., Some("BV"), &[]).unwrap();
        }
        assert_eq!(items()[3].match_status, SearchError);
        db.reset_failed_imports("j").unwrap();
        assert_eq!(items().iter().map(|i| i.match_status).collect::<Vec<_>>(),
                   [AutoOk, Review, Pending, Pending]);
        let job = db.list_import_jobs().unwrap().remove(0);
        assert_eq!((job.processed_count, job.failed_count, job.auto_ok_count, job.review_count),
                   (2, 0, 1, 1));
        assert!(db.reset_failed_imports("j").is_err());
    }
}
