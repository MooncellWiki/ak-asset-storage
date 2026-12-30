use super::{Database, db_error};
use crate::AppResult;

impl Database {
    /// A concurrent commit may describe a different ZIP encoding. Leave
    /// that row untouched until the caller verifies the stored object.
    pub(crate) async fn insert_file(&self, hash: &str, size: i32) -> AppResult<Option<i32>> {
        sqlx::query_scalar!(
            "INSERT INTO files (hash, size) VALUES ($1, $2)
             ON CONFLICT (hash) DO NOTHING RETURNING id",
            hash,
            size
        )
        .fetch_optional(self.pool())
        .await
        .map_err(db_error)
    }

    pub(crate) async fn update_file_size(&self, hash: &str, size: i32) -> AppResult<i32> {
        sqlx::query_scalar!(
            "UPDATE files SET size = $2 WHERE hash = $1 RETURNING id",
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
