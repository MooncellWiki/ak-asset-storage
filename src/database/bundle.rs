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

    /// Walk the exact path oldest first, reversing the listing's ID tie-break.
    /// A file ID identifies one hash. Keep the start of each run, including
    /// a return to previously used content.
    pub async fn bundle_history(&self, path: &str) -> AppResult<Vec<BundleDetails>> {
        let mut rows = query_as!(
            BundleDetails,
            r#"
            SELECT b.id, b.path, b.file AS file_id, b.version AS version_id,
                   f.hash AS file_hash, f.size AS file_size, v.client AS version_client,
                   v.res AS version_res, v.is_ready AS version_is_ready
            FROM bundles b
            JOIN versions v ON v.id = b.version
            JOIN files f ON f.id = b.file
            WHERE b.path = $1
            ORDER BY v.res COLLATE "C", b.id DESC
            "#,
            path
        )
        .fetch_all(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))?;
        rows.dedup_by_key(|b| b.file_id);
        rows.reverse();
        Ok(rows)
    }

    /// One page of the bundle filter query, deterministically ordered by
    /// newest resource version, then by path and bundle ID ascending.
    /// `after` identifies the previous page's last bundle by version ID,
    /// path and bundle ID. Look up the cursor version's resource name for the bound.
    /// The cursor version seeks past its last (path, id). Once the requested
    /// bundle IDs are collected, older versions need no bundle lookup.
    pub async fn query_bundles_with_details_page(
        &self,
        query: &BundleFilter,
        after: Option<(i32, &str, i32)>,
        limit: i64,
    ) -> AppResult<Vec<BundleDetails>> {
        // The search palette only needs the first few matches in one version.
        // Page on the covering (version, path, id) index before loading details.
        if let (Some(version), Some(path)) = (query.version, &query.path)
            && query.file.is_none()
            && query.hash.is_none()
            && after.is_none()
        {
            return query_as!(
                BundleDetails,
                r#"
                SELECT b.id, b.path, b.file AS file_id, b.version AS version_id,
                       f.hash AS file_hash, f.size AS file_size, v.client AS version_client,
                       v.res AS version_res, v.is_ready AS version_is_ready
                FROM (
                    SELECT id FROM bundles
                    WHERE version = $1 AND path LIKE '%' || $2 || '%'
                    ORDER BY path, id LIMIT $3
                ) page
                JOIN bundles b ON b.id = page.id
                JOIN versions v ON v.id = b.version
                JOIN files f ON f.id = b.file
                ORDER BY b.path, b.id
                "#,
                version,
                path,
                limit
            )
            .fetch_all(self.pool())
            .await
            .map_err(|err| AppError::ExternalService(err.into()));
        }

        let (after_version, after_path, after_id) = match after {
            Some((version, path, id)) => (Some(version), Some(path), Some(id)),
            None => (None, None, None),
        };
        query_as!(
            BundleDetails,
            r#"
WITH filter_file AS (
    SELECT id FROM files WHERE hash = $2::bpchar AND ($3::int IS NULL OR id = $3)
    UNION ALL
    SELECT id FROM files WHERE $2 IS NULL AND id = $3
), matches AS NOT MATERIALIZED (
    SELECT id, version, path FROM bundles
    WHERE ($1::varchar IS NULL OR path LIKE CONCAT('%', $1, '%'))
      AND (($2 IS NULL AND $3 IS NULL) OR file = (SELECT id FROM filter_file))
), page AS MATERIALIZED (
    -- PostgreSQL expands a SELECT-list unnest after ORDER BY and before LIMIT.
    -- Each release supplies its IDs in (path, id) order until the page is full.
    SELECT v.client, v.res, v.is_ready,
           unnest(CASE WHEN v.id = $5::int THEN ARRAY(
               SELECT id FROM matches WHERE version = v.id AND (path, id) > ($6, $7)
               ORDER BY path, id LIMIT $8
           ) ELSE ARRAY(
               SELECT id FROM matches WHERE version = v.id
               ORDER BY path, id LIMIT $8
           ) END) AS bundle_id
    FROM versions v
    WHERE (($2 IS NULL AND $3 IS NULL) OR EXISTS (SELECT 1 FROM filter_file))
      AND ($4::int IS NULL OR v.id = $4)
      AND ($5 IS NULL OR v.res COLLATE "C" <= (SELECT res FROM versions WHERE id = $5))
    ORDER BY v.res COLLATE "C" DESC
    LIMIT $8
)
SELECT b.id, b.path, b.file AS file_id, b.version AS version_id,
       f.hash AS file_hash, f.size AS file_size, p.client AS "version_client!",
       p.res AS "version_res!", p.is_ready AS "version_is_ready!"
FROM page p
JOIN bundles b ON b.id = p.bundle_id
JOIN files f ON f.id = b.file
ORDER BY p.res COLLATE "C" DESC, b.path, b.id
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
