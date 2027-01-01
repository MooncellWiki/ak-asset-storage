use super::{Database, db_error};
use crate::AppResult;

impl Database {
    /// Only publish a confirmed upload. A conflict here means two writers
    /// may have uploaded different ZIP encodings to the same key.
    pub(crate) async fn insert_file(&self, hash: &str, size: i32) -> AppResult<i32> {
        sqlx::query_scalar!(
            "INSERT INTO files (hash, size) VALUES ($1, $2) RETURNING id",
            hash,
            size
        )
        .fetch_one(self.pool())
        .await
        .map_err(db_error)
    }

    pub(crate) async fn file_id_by_hash(&self, hash: &str) -> AppResult<Option<i32>> {
        sqlx::query_scalar!("SELECT id FROM files WHERE hash = $1", hash)
            .fetch_optional(self.pool())
            .await
            .map_err(db_error)
    }
}
