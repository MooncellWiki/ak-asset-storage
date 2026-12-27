use super::{Database, db_error};
use crate::AppResult;
use sqlx::{Postgres, Transaction};

pub(crate) struct FileUpload {
    id: i32,
    transaction: Transaction<'static, Postgres>,
}

impl FileUpload {
    pub async fn complete(self) -> AppResult<i32> {
        self.transaction.commit().await.map_err(db_error)?;
        Ok(self.id)
    }
}

impl Database {
    /// Different regions can download the same content concurrently, even
    /// with different ZIP encodings. Only the winner may upload and publish
    /// its compressed size. An interrupted upload rolls back the reservation.
    pub(crate) async fn reserve_file(
        &self,
        hash: &str,
        size: i32,
    ) -> AppResult<Option<FileUpload>> {
        let mut transaction = self.pool().begin().await.map_err(db_error)?;
        let id = sqlx::query_scalar!(
            "INSERT INTO files (hash, size) VALUES ($1, $2)
             ON CONFLICT (hash) DO NOTHING RETURNING id",
            hash,
            size
        )
        .fetch_optional(&mut *transaction)
        .await
        .map_err(db_error)?;
        Ok(id.map(|id| FileUpload { id, transaction }))
    }

    pub(crate) async fn file_id_by_hash(&self, hash: &str) -> AppResult<i32> {
        sqlx::query_scalar!("SELECT id FROM files WHERE hash = $1", hash)
            .fetch_one(self.pool())
            .await
            .map_err(db_error)
    }
}
