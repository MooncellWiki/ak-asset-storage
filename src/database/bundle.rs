use crate::{
    AppError, AppResult,
    database::{Database, model::BundleDetails, row::BundleRow},
};
use sqlx::{query, query_as};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BundleFilter {
    /// Path substring; callers must pre-escape LIKE metacharacters (`_`,
    /// `%`, `\`) so the value matches literally.
    pub path: Option<String>,
    pub hash: Option<String>,
    pub file: Option<i32>,
    pub version: Option<i32>,
}

impl Database {
    pub async fn create_bundle(&self, bundle: BundleRow) -> AppResult<i32> {
        let row = query!(
            "INSERT INTO bundles (path, version, file) VALUES ($1, $2, $3) RETURNING id",
            bundle.path.as_str(),
            bundle.version_id,
            bundle.file_id
        )
        .fetch_one(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))?;
        Ok(row.id)
    }

    pub async fn get_bundle_by_version_and_path(
        &self,
        version_id: i32,
        path: &str,
    ) -> AppResult<Option<BundleRow>> {
        query_as!(
            BundleRow,
            r#"SELECT id, path, version as "version_id", file as "file_id" FROM bundles WHERE version = $1 AND path = $2"#,
            version_id,
            path
        )
        .fetch_optional(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))
    }

    pub async fn query_bundle_by_id_with_details(
        &self,
        id: i32,
    ) -> AppResult<Option<BundleDetails>> {
        query_as!(
            BundleDetails,
            r#"
SELECT
    b.id as "id!",
    b.path as "path!",
    b.file as "file_id!",
    b.version as "version_id!",
    f.hash as "file_hash",
    f.size as "file_size",
    v.client as "version_client",
    v.res as "version_res",
    v.is_ready as "version_is_ready!"
FROM
    bundles b
INNER JOIN
    files f ON b.file = f.id
INNER JOIN
    versions v ON b.version = v.id
WHERE
    b.id = $1
            "#,
            id
        )
        .fetch_optional(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))
    }

    /// One page of the bundle filter query, deterministically ordered by
    /// newest resource version, then by path and bundle ID ascending.
    /// `after` identifies the previous page's last bundle by version ID,
    /// path and bundle ID. Resolve its current sort position on every request.
    /// Each version contributes at most one page. The cursor version can use
    /// the bundle index to seek past its last (path, id).
    pub async fn query_bundles_with_details_page(
        &self,
        query: &BundleFilter,
        after: Option<(i32, &str, i32)>,
        limit: i64,
    ) -> AppResult<Vec<BundleDetails>> {
        let (after_version, after_path, after_id) = match after {
            Some((version, path, id)) => (Some(version), Some(path), Some(id)),
            None => (None, None, None),
        };
        query_as!(
            BundleDetails,
            r#"
WITH hash_file AS (
    SELECT id FROM files WHERE hash = $2::bpchar
), matches AS NOT MATERIALIZED (
    SELECT id, version, path, file FROM bundles
    WHERE ($1::varchar IS NULL OR path LIKE CONCAT('%', $1, '%'))
      AND ($2 IS NULL OR file = (SELECT id FROM hash_file))
      AND ($3::int IS NULL OR file = $3)
)
SELECT b.id AS "id!", b.path AS "path!", b.file AS "file_id!", v.id AS "version_id!",
       f.hash AS "file_hash", f.size AS "file_size", v.client AS "version_client",
       v.res AS "version_res", v.is_ready AS "version_is_ready!"
FROM versions v
CROSS JOIN LATERAL (
    (SELECT id, path, file FROM matches WHERE version = v.id AND v.id IS DISTINCT FROM $5::int
     ORDER BY path, id LIMIT $8)
    UNION ALL
    (SELECT id, path, file FROM matches WHERE version = v.id AND v.id = $5 AND (path, id) > ($6, $7)
     ORDER BY path, id LIMIT $8)
) b
JOIN files f ON f.id = b.file
WHERE ($2 IS NULL OR EXISTS (SELECT 1 FROM hash_file))
  AND ($4::int IS NULL OR v.id = $4)
  AND ($5 IS NULL OR v.sort_id <= (SELECT sort_id FROM versions WHERE id = $5))
ORDER BY v.sort_id DESC, b.path, b.id
LIMIT $8
            "#,
            query.path,
            query.hash,
            query.file,
            query.version,
            after_version,
            after_path,
            after_id,
            limit
        )
        .fetch_all(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))
    }

    pub async fn query_bundles_by_version_id(
        &self,
        version_id: i32,
    ) -> AppResult<Vec<BundleDetails>> {
        query_as!(
            BundleDetails,
            r#"
        SELECT
            b.id as "id!",
            b.path as "path!",
            b.file as "file_id!",
            b.version as "version_id!",
            f.hash as "file_hash",
            f.size as "file_size",
            v.client as "version_client",
            v.res as "version_res",
            v.is_ready as "version_is_ready!"
        FROM
            bundles b
        INNER JOIN
            files f ON b.file = f.id
        INNER JOIN
            versions v ON b.version = v.id
        WHERE
            b.version = $1
            "#,
            version_id
        )
        .fetch_all(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))
    }
}
