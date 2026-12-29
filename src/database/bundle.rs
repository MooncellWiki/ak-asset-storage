use crate::{
    AppError, AppResult,
    config::Region,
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

const fn cursor_parts(after: Option<(i32, &str, i32)>) -> (Option<i32>, Option<&str>, Option<i32>) {
    match after {
        Some((version, path, id)) => (Some(version), Some(path), Some(id)),
        None => (None, None, None),
    }
}

// Each strategy selects one page of bundle IDs. Share the detail joins and
// final ordering while keeping every complete query a literal for SQLx.
macro_rules! bundle_page {
    ($db:expr, $ids:literal, $($arg:expr),+ $(,)?) => {
        query_as!(
            BundleDetails,
            r#"
            SELECT b.id, b.path, b.file AS file_id, b.version AS version_id,
                   f.hash AS file_hash, f.size AS file_size, v.client AS version_client,
                   v.res AS version_res, v.is_ready AS version_is_ready
            FROM ("# + $ids + r#") page
            JOIN bundles b ON b.id = page.id
            JOIN versions v ON v.id = b.version
            JOIN files f ON f.id = b.file
            ORDER BY v.res COLLATE "C" DESC, b.path, b.id
            "#,
            $($arg),+
        )
        .fetch_all($db.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))
    };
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
    pub async fn bundle_history(
        &self,
        region: Region,
        path: &str,
    ) -> AppResult<Vec<BundleDetails>> {
        let mut rows = query_as!(
            BundleDetails,
            r#"
            SELECT b.id, b.path, b.file AS file_id, b.version AS version_id,
                   f.hash AS file_hash, f.size AS file_size, v.client AS version_client,
                   v.res AS version_res, v.is_ready AS version_is_ready
            FROM bundles b
            JOIN versions v ON v.id = b.version
            JOIN files f ON f.id = b.file
            WHERE b.path = $1 AND v.region = $2
            ORDER BY v.res COLLATE "C", b.id DESC
            "#,
            path,
            region.code()
        )
        .fetch_all(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))?;
        rows.dedup_by_key(|b| b.file_id);
        rows.reverse();
        Ok(rows)
    }

    /// Newest release first, then path and bundle ID ascending. `after` is the
    /// last (version ID, path, bundle ID) returned for the same filter. REST
    /// and MCP request an extra row to detect whether another page exists.
    pub async fn query_bundles_with_details_page(
        &self,
        query: &BundleFilter,
        after: Option<(i32, &str, i32)>,
        limit: i64,
    ) -> AppResult<Vec<BundleDetails>> {
        if query.file.is_some() || query.hash.is_some() {
            return self.bundle_page_by_file(query, after, limit).await;
        }

        let path = query.path.as_deref();
        if let Some(version) = query.version {
            let position = after.map(|(_, path, id)| (path, id));
            return self
                .bundle_page_in_version(version, path, position, limit)
                .await;
        }
        self.bundle_page_across_versions(path, after, limit).await
    }

    async fn bundle_page_in_version(
        &self,
        version: i32,
        path: Option<&str>,
        after: Option<(&str, i32)>,
        limit: i64,
    ) -> AppResult<Vec<BundleDetails>> {
        // Keep the tuple bound unconditional on continuations so even a generic
        // plan can seek into (version, path, id) instead of rescanning the prefix.
        if let Some((after_path, after_id)) = after {
            return bundle_page!(
                self,
                "SELECT id FROM bundles
                 WHERE version = $1 AND ($2::varchar IS NULL OR path LIKE '%' || $2 || '%')
                   AND (path, id) > ($3, $4)
                 ORDER BY path, id LIMIT $5",
                version,
                path,
                after_path,
                after_id,
                limit
            );
        }

        bundle_page!(
            self,
            "SELECT id FROM bundles
             WHERE version = $1 AND ($2::varchar IS NULL OR path LIKE '%' || $2 || '%')
             ORDER BY path, id LIMIT $3",
            version,
            path,
            limit
        )
    }

    // Walk releases in resource-name order, including backfills. PostgreSQL
    // expands the SELECT-list unnest after ORDER BY and before LIMIT, so the
    // server stops looking up bundles once the page is full.
    async fn bundle_page_across_versions(
        &self,
        path: Option<&str>,
        after: Option<(i32, &str, i32)>,
        limit: i64,
    ) -> AppResult<Vec<BundleDetails>> {
        let (after_version, after_path, after_id) = cursor_parts(after);
        bundle_page!(
            self,
            r#"
            WITH matches AS NOT MATERIALIZED (
                SELECT id, version, path FROM bundles
                WHERE $1::varchar IS NULL OR path LIKE '%' || $1 || '%'
            )
            SELECT unnest(CASE WHEN v.id = $2::int THEN ARRAY(
                SELECT id FROM matches WHERE version = v.id AND (path, id) > ($3, $4)
                ORDER BY path, id LIMIT $5
            ) ELSE ARRAY(
                SELECT id FROM matches WHERE version = v.id
                ORDER BY path, id LIMIT $5
            ) END) AS id
            FROM versions v
            WHERE v.region = 'CN'
              AND ($2 IS NULL OR v.res COLLATE "C" <= (SELECT res FROM versions WHERE id = $2))
            ORDER BY v.res COLLATE "C" DESC
            LIMIT $5
            "#,
            path,
            after_version,
            after_path,
            after_id,
            limit
        )
    }

    // A hash and an ID must identify the same file. Skip the release walk
    // when neither lookup finds a matching file.
    async fn bundle_page_by_file(
        &self,
        query: &BundleFilter,
        after: Option<(i32, &str, i32)>,
        limit: i64,
    ) -> AppResult<Vec<BundleDetails>> {
        let (after_version, after_path, after_id) = cursor_parts(after);
        bundle_page!(
            self,
            r#"
            WITH target AS (
                SELECT id FROM files WHERE hash = $1::bpchar AND ($2::int IS NULL OR id = $2)
                UNION ALL
                SELECT id FROM files WHERE $1 IS NULL AND id = $2
            ), matches AS NOT MATERIALIZED (
                SELECT id, version, path FROM bundles
                WHERE file = (SELECT id FROM target)
                  AND ($3::varchar IS NULL OR path LIKE '%' || $3 || '%')
            )
            SELECT unnest(CASE WHEN v.id = $5::int THEN ARRAY(
                SELECT id FROM matches WHERE version = v.id AND (path, id) > ($6, $7)
                ORDER BY path, id LIMIT $8
            ) ELSE ARRAY(
                SELECT id FROM matches WHERE version = v.id
                ORDER BY path, id LIMIT $8
            ) END) AS id
            FROM versions v
            WHERE EXISTS (SELECT FROM target)
              AND (($4::int IS NULL AND v.region = 'CN') OR v.id = $4)
              AND ($5 IS NULL OR v.res COLLATE "C" <= (SELECT res FROM versions WHERE id = $5))
            ORDER BY v.res COLLATE "C" DESC
            LIMIT $8
            "#,
            query.hash,
            query.file,
            query.path,
            query.version,
            after_version,
            after_path,
            after_id,
            limit
        )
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
