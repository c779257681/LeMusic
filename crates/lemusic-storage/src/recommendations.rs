use super::*;
use serde::{de::DeserializeOwned, Serialize};

fn err(e: impl ToString) -> DomainError {
    DomainError::Storage(e.to_string())
}

impl Storage {
    pub fn rec_put<T: Serialize>(&self, bucket: &str, id: &str, item: &T) -> DomainResult<()> {
        let data = serde_json::to_string(item).map_err(err)?;
        self.conn
            .lock()
            .execute(
                "INSERT OR REPLACE INTO recommendation_data VALUES (?1,?2,?3)",
                params![bucket, id, data],
            )
            .map_err(err)?;
        Ok(())
    }
    pub fn rec_get<T: DeserializeOwned>(&self, bucket: &str, id: &str) -> DomainResult<Option<T>> {
        let data: Option<String> = self
            .conn
            .lock()
            .query_row(
                "SELECT data FROM recommendation_data WHERE bucket=?1 AND id=?2",
                params![bucket, id],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        data.map(|s| serde_json::from_str(&s).map_err(err))
            .transpose()
    }
    pub fn rec_list<T: DeserializeOwned>(&self, bucket: &str) -> DomainResult<Vec<T>> {
        let db = self.conn.lock();
        let mut stmt = db
            .prepare("SELECT data FROM recommendation_data WHERE bucket=?1 ORDER BY id")
            .map_err(err)?;
        let rows = stmt
            .query_map([bucket], |r| r.get::<_, String>(0))
            .map_err(err)?;
        rows.map(|r| serde_json::from_str(&r.map_err(err)?).map_err(err))
            .collect()
    }
    pub fn disliked_tracks(&self) -> DomainResult<Vec<String>> {
        let db = self.conn.lock();
        let mut stmt = db
            .prepare("SELECT DISTINCT track_id FROM play_events WHERE event_type='dislike'")
            .map_err(err)?;
        let rows = stmt.query_map([], |r| r.get(0)).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }
    pub fn playlist_seeds(&self) -> DomainResult<Vec<String>> {
        let db = self.conn.lock();
        let mut stmt=db.prepare("SELECT DISTINCT track_id FROM playlist_tracks WHERE playlist_id<>?1 ORDER BY added_at DESC LIMIT 500").map_err(err)?;
        let rows = stmt
            .query_map([LIKED_PLAYLIST_ID], |r| r.get(0))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }
}
