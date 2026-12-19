use crate::{
    AppError, AppResult,
    database::{Database, model::BundleDetails, row::BundleRow},
};
use sqlx::{query, query_as};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BundleFilter {
    /// A literal path when exact, otherwise a LIKE-escaped substring.
    pub path: Option<String>,
    /// Cursors issued before exact matching used substring search.
    #[serde(default)]
    pub exact: bool,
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
    /// path and bundle ID. Look up the cursor version's resource name for the bound.
    /// The cursor version seeks past its last (path, id). Once the requested
    /// bundle IDs are collected, older versions need no bundle lookup.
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
WITH filter_file AS (
    SELECT id FROM files WHERE hash = $2::bpchar AND ($3::int IS NULL OR id = $3)
    UNION ALL
    SELECT id FROM files WHERE $2 IS NULL AND id = $3
), filter_paths AS MATERIALIZED (
    -- Resolve a substring once across versions. History already has the full path.
    SELECT CASE WHEN $9::bool THEN ARRAY[$1::varchar] ELSE ARRAY(
        SELECT path FROM bundle_paths WHERE path LIKE '%' || $1 || '%' LIMIT 4096
    ) END AS paths
    WHERE $1 IS NOT NULL AND $2 IS NULL AND $3 IS NULL AND ($4::int IS NULL OR $9)
), indexed_paths AS (
    -- Thousands of index probes per release cost more than filtering a release
    -- directly. At the cap discard the entire array, never return partial results.
    SELECT paths FROM filter_paths WHERE cardinality(paths) < 4096
), matches AS NOT MATERIALIZED (
    -- Keep the index conditions separate even in generic prepared plans.
    -- The outer version and cursor bounds apply to each branch.
    SELECT id, version, path FROM bundles
    WHERE $2 IS NULL AND $3 IS NULL AND NOT EXISTS (SELECT FROM indexed_paths)
      AND ($1 IS NULL OR path LIKE '%' || $1 || '%')
    UNION ALL
    SELECT id, version, path FROM bundles
    WHERE path = ANY ((SELECT paths FROM indexed_paths)::varchar[])
    UNION ALL
    -- A file narrows the search first, even for a very broad substring.
    SELECT id, version, path FROM bundles
    WHERE ($2 IS NOT NULL OR $3 IS NOT NULL) AND file = (SELECT id FROM filter_file)
      AND ($1 IS NULL OR CASE WHEN $9 THEN path = $1 ELSE path LIKE '%' || $1 || '%' END)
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
      AND NOT EXISTS (SELECT FROM filter_paths WHERE cardinality(paths) = 0)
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
            limit,
            query.exact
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
