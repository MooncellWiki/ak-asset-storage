use crate::{
    AppError, AppResult,
    database::{Database, db_error, row::FileRow},
};
use sqlx::query_as;

impl Database {
    pub async fn create_file(&self, file: FileRow) -> AppResult<i32> {
        sqlx::query_scalar!(
            "INSERT INTO files (hash, size) VALUES ($1, $2) RETURNING id",
            file.hash.as_str(),
            file.size
        )
        .fetch_one(self.pool())
        .await
        .map_err(db_error)
    }

    /// The first writer of a content hash uploads its archive. Concurrent
    /// downloads can have identical content compressed to different sizes.
    pub(crate) async fn archive_file(
        &self,
        file: FileRow,
        upload: impl Future<Output = AppResult<()>>,
    ) -> AppResult<i32> {
        let mut tx = self.pool().begin().await.map_err(db_error)?;
        let inserted = sqlx::query_scalar!(
            "INSERT INTO files (hash, size) VALUES ($1, $2) ON CONFLICT (hash) DO NOTHING RETURNING id",
            file.hash.as_str(),
            file.size
        )
        .fetch_optional(&mut *tx).await.map_err(db_error)?;
        let id = if let Some(id) = inserted {
            upload.await?;
            id
        } else {
            sqlx::query_scalar!("SELECT id FROM files WHERE hash = $1", file.hash)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_error)?
        };
        tx.commit().await.map_err(db_error)?;
        Ok(id)
    }

    pub async fn get_file_by_hash(&self, hash: &str) -> AppResult<Option<FileRow>> {
        query_as!(
            FileRow,
            "SELECT id, hash, size FROM files WHERE hash = $1",
            hash
        )
        .fetch_optional(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))
    }
}
