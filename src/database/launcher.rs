use super::db_error;
use crate::{AppError, AppResult, config::LauncherRegion, database::Database};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;

pub(crate) const ARCHIVE_FAILURE_MESSAGE: &str = "Archive attempt failed";

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LauncherRelease {
    #[schema(value_type = LauncherRegion)]
    pub region: String,
    pub id: i64,
    pub package_version: String,
    pub game_version: String,
    pub file_path: String,
    pub manifest_md5: String,
    pub discovered_at: DateTime<Utc>,
    pub ready_at: Option<DateTime<Utc>>,
    pub total_files: i64,
    pub archived_files: i64,
    pub total_bytes: i64,
    pub archived_bytes: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LauncherEntry {
    pub path: String,
    /// Serde is used for the CN/TW JSONL wire format. Internally a Yostar
    /// checksum is stored as `crc64:<unsigned decimal>`.
    #[serde(rename = "md5")]
    pub checksum: String,
    pub size: i64,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LauncherFile {
    pub path: String,
    pub md5: Option<String>,
    pub crc64: Option<String>,
    pub size: i64,
    pub sha256: Option<String>,
    pub attempts: i32,
    pub last_error: Option<String>,
    /// Failed every retry. A worker restart or a new publication listing this content requeues it.
    pub retries_exhausted: bool,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LauncherDiff {
    pub path: String,
    /// `added`, `deleted`, `modified`, `unchanged` or `unknown`. `unknown`: the
    /// sizes match, but the releases use different checksum algorithms and the
    /// file is not archived on both sides yet.
    pub change: String,
    pub old_md5: Option<String>,
    pub old_crc64: Option<String>,
    pub old_size: Option<i64>,
    pub new_md5: Option<String>,
    pub new_crc64: Option<String>,
    pub new_size: Option<i64>,
}

/// A lease on one pending blob.
///
/// Claiming pushes `retry_at` into the future, so no transaction or connection
/// is held while the content is transferred. An interrupted claim becomes
/// claimable again once its lease expires.
///
/// That `retry_at` also identifies the lease. Renewing or failing only applies
/// while the row still holds it, so an attempt whose blob was reset for a new
/// source, or claimed again after its lease expired, cannot overwrite the
/// newer state.
pub struct LauncherBlobJob {
    database: Database,
    pub checksum: String,
    pub size: i64,
    lease: DateTime<Utc>,
}

pub struct LauncherBlobSource {
    pub path: String,
    pub file_path: String,
}

pub struct LauncherImport<'a> {
    pub region: LauncherRegion,
    pub package_version: &'a str,
    pub game_version: &'a str,
    pub file_path: &'a str,
    pub backup_file_path: Option<&'a str>,
    pub manifest_md5: &'a str,
    pub raw_manifest: &'a [u8],
    pub entries: &'a [LauncherEntry],
}

impl Database {
    pub async fn launcher_release_exists(&self, version: &str, md5: &str) -> AppResult<bool> {
        self.regional_release_exists(LauncherRegion::Cn, version, md5)
            .await
    }

    pub async fn regional_release_exists(
        &self,
        region: LauncherRegion,
        version: &str,
        md5: &str,
    ) -> AppResult<bool> {
        sqlx::query_scalar!(
            "SELECT EXISTS(SELECT 1 FROM launcher_releases WHERE region = $1 AND package_version = $2 AND manifest_md5 = $3) AS \"exists!\"",
            region.code(), version, md5
        ).fetch_one(self.pool()).await.map_err(db_error)
    }

    /// The ciphertext and the complete manifest become visible together.
    pub async fn import_launcher_release(
        &self,
        package_version: &str,
        game_version: &str,
        file_path: &str,
        manifest_md5: &str,
        ciphertext: &[u8],
        entries: &[LauncherEntry],
    ) -> AppResult<i64> {
        self.import_regional_release(&LauncherImport {
            region: LauncherRegion::Cn,
            package_version,
            game_version,
            file_path,
            backup_file_path: None,
            manifest_md5,
            raw_manifest: ciphertext,
            entries,
        })
        .await
    }

    /// Atomically publish the upstream bytes and their normalized file list.
    pub async fn import_regional_release(&self, release: &LauncherImport<'_>) -> AppResult<i64> {
        self.publish_regional_release(release, false).await
    }

    pub(crate) async fn publish_regional_release(
        &self,
        release: &LauncherImport<'_>,
        trigger_gamedata: bool,
    ) -> AppResult<i64> {
        let mut tx = self.pool().begin().await.map_err(db_error)?;
        let inserted = sqlx::query_scalar!(
            "INSERT INTO launcher_releases
                (region, package_version, game_version, file_path, backup_file_path, manifest_md5, raw_manifest)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (region, package_version, manifest_md5) DO NOTHING RETURNING id",
            release.region.code(), release.package_version, release.game_version, release.file_path,
            release.backup_file_path, release.manifest_md5, release.raw_manifest
        ).fetch_optional(&mut *tx).await.map_err(db_error)?;
        let Some(id) = inserted else {
            return sqlx::query_scalar!(
                "SELECT id FROM launcher_releases WHERE region = $1 AND package_version = $2 AND manifest_md5 = $3",
                release.region.code(), release.package_version, release.manifest_md5
            )
            .fetch_one(&mut *tx)
            .await
            .map_err(db_error);
        };
        let entries = release.entries;
        let paths: Vec<_> = entries.iter().map(|e| e.path.clone()).collect();
        let checksums: Vec<_> = entries.iter().map(|e| e.checksum.clone()).collect();
        let sizes: Vec<_> = entries.iter().map(|e| e.size).collect();
        sqlx::query!(
            "INSERT INTO launcher_blobs (checksum, size) SELECT DISTINCT * FROM UNNEST($1::text[], $2::bigint[]) ORDER BY 1, 2 ON CONFLICT DO NOTHING",
            &checksums, &sizes
        ).execute(&mut *tx).await.map_err(db_error)?;
        sqlx::query!(
            "INSERT INTO launcher_entries (release_id, path, checksum, size) SELECT $1, * FROM UNNEST($2::text[], $3::text[], $4::bigint[])",
            id, &paths, &checksums, &sizes
        ).execute(&mut *tx).await.map_err(db_error)?;
        requeue_failed_blobs(&mut tx, id).await?;
        if trigger_gamedata {
            sqlx::query!(
                "INSERT INTO torappu_jobs (launcher_release_id) VALUES ($1)",
                id
            )
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        }
        tx.commit().await.map_err(db_error)?;
        self.refresh_launcher_ready().await?;
        Ok(id)
    }

    /// Point an existing release at its current CDN addresses and retry its
    /// failed files there. Returns whether an address changed. A backup that is
    /// no longer announced is kept: it is only ever tried last.
    pub async fn update_launcher_sources(&self, release: &LauncherImport<'_>) -> AppResult<bool> {
        let mut tx = self.pool().begin().await.map_err(db_error)?;
        let updated = sqlx::query_scalar!(
            "UPDATE launcher_releases SET file_path = $4, backup_file_path = coalesce($5, backup_file_path)
             WHERE region = $1 AND package_version = $2 AND manifest_md5 = $3
                AND (file_path, backup_file_path) IS DISTINCT FROM ($4, coalesce($5, backup_file_path))
             RETURNING id",
            release.region.code(), release.package_version, release.manifest_md5,
            release.file_path, release.backup_file_path
        ).fetch_optional(&mut *tx).await.map_err(db_error)?;
        let Some(id) = updated else {
            return Ok(false);
        };
        requeue_failed_blobs(&mut tx, id).await?;
        tx.commit().await.map_err(db_error)?;
        Ok(true)
    }

    /// Newest package version first; imports of older releases do not jump the
    /// queue. `before` is the id of the last release on the previous page.
    ///
    /// The page is chosen from `launcher_releases` first, and the progress
    /// view is evaluated per listed id. `OFFSET 0` stops the planner from
    /// merging it back into one aggregate over every release's entries.
    pub async fn list_launcher_releases(
        &self,
        before: Option<i64>,
        pending_only: bool,
        limit: i64,
    ) -> AppResult<Vec<LauncherRelease>> {
        self.list_regional_releases(None, before, pending_only, limit)
            .await
    }

    pub async fn list_regional_releases(
        &self,
        region: Option<LauncherRegion>,
        before: Option<i64>,
        pending_only: bool,
        limit: i64,
    ) -> AppResult<Vec<LauncherRelease>> {
        sqlx::query_as!(LauncherRelease,
            r#"SELECT p.region AS "region!", p.id AS "id!", p.package_version AS "package_version!", p.game_version AS "game_version!",
            p.file_path AS "file_path!", p.manifest_md5 AS "manifest_md5!", p.discovered_at AS "discovered_at!", p.ready_at,
            p.total_files AS "total_files!", p.archived_files AS "archived_files!", p.total_bytes AS "total_bytes!", p.archived_bytes AS "archived_bytes!"
            FROM (
                SELECT r.id FROM launcher_releases r
                WHERE (NOT $2 OR r.ready_at IS NULL) AND ($4::text IS NULL OR r.region = $4)
                  AND ($1::bigint IS NULL OR (launcher_version_key(r.package_version), r.id) <
                    (SELECT launcher_version_key(c.package_version), c.id FROM launcher_releases c WHERE c.id = $1))
                ORDER BY launcher_version_key(r.package_version) DESC, r.id DESC LIMIT $3
            ) page
            CROSS JOIN LATERAL (SELECT * FROM launcher_release_progress v WHERE v.id = page.id OFFSET 0) p
            ORDER BY launcher_version_key(p.package_version) DESC, p.id DESC"#,
            before, pending_only, limit, region.map(LauncherRegion::code)
        ).fetch_all(self.pool()).await.map_err(db_error)
    }

    pub async fn launcher_release_id_exists(&self, id: i64) -> AppResult<bool> {
        sqlx::query_scalar!(
            "SELECT EXISTS(SELECT 1 FROM launcher_releases WHERE id = $1) AS \"exists!\"",
            id
        )
        .fetch_one(self.pool())
        .await
        .map_err(db_error)
    }

    pub async fn get_launcher_release(&self, id: i64) -> AppResult<Option<LauncherRelease>> {
        sqlx::query_as!(LauncherRelease,
            r#"SELECT region AS "region!", id AS "id!", package_version AS "package_version!", game_version AS "game_version!",
            file_path AS "file_path!", manifest_md5 AS "manifest_md5!", discovered_at AS "discovered_at!", ready_at,
            total_files AS "total_files!", archived_files AS "archived_files!", total_bytes AS "total_bytes!", archived_bytes AS "archived_bytes!"
            FROM launcher_release_progress WHERE id = $1"#,
            id
        ).fetch_optional(self.pool()).await.map_err(db_error)
    }

    pub async fn launcher_files(
        &self,
        id: i64,
        after: &str,
        search: &str,
        limit: i64,
    ) -> AppResult<Vec<LauncherFile>> {
        // Older workers stored full upstream diagnostics in last_error.
        sqlx::query_as!(LauncherFile,
            r#"SELECT e.path, e.size, b.sha256, b.attempts,
            CASE WHEN e.checksum NOT LIKE 'crc64:%' THEN e.checksum END AS md5,
            CASE WHEN e.checksum LIKE 'crc64:%' THEN substr(e.checksum, 7) END AS crc64,
            CASE WHEN b.last_error IS NOT NULL THEN $5::text END AS last_error,
            b.sha256 IS NULL AND b.retry_at = 'infinity' AS "retries_exhausted!"
            FROM launcher_entries e JOIN launcher_blobs b USING (checksum, size)
            WHERE e.release_id = $1 AND e.path > $2 AND strpos(e.path, $3) > 0 ORDER BY e.path LIMIT $4"#,
            id, after, search, limit, ARCHIVE_FAILURE_MESSAGE
        ).fetch_all(self.pool()).await.map_err(db_error)
    }

    /// A rename appears as an addition and a deletion, with the same content hash.
    pub async fn launcher_diff(
        &self,
        from: i64,
        to: i64,
        after: &str,
        limit: i64,
    ) -> AppResult<Vec<LauncherDiff>> {
        self.compare_launcher_entries(from, to, Some((after, limit)))
            .await
    }

    /// Compare both complete manifests, including paths whose content is identical.
    pub async fn launcher_diff_files(&self, from: i64, to: i64) -> AppResult<Vec<LauncherDiff>> {
        self.compare_launcher_entries(from, to, None).await
    }

    async fn compare_launcher_entries(
        &self,
        from: i64,
        to: i64,
        change_page: Option<(&str, i64)>,
    ) -> AppResult<Vec<LauncherDiff>> {
        let (after, limit) = change_page.unzip();
        // Compare verified SHA-256 values when both sides are archived. This
        // also recognizes identical bytes across the MD5 and CRC64 namespaces.
        // Until then, equal sizes across those namespaces prove nothing.
        sqlx::query_as!(LauncherDiff,
            r#"SELECT coalesce(o.path, n.path) AS "path!",
            CASE WHEN o.path IS NULL THEN 'added' WHEN n.path IS NULL THEN 'deleted'
                WHEN (o.content, o.size) = (n.content, n.size) THEN 'unchanged'
                WHEN o.size = n.size AND (o.sha256 IS NULL OR n.sha256 IS NULL)
                    AND (o.checksum LIKE 'crc64:%') <> (n.checksum LIKE 'crc64:%') THEN 'unknown'
                ELSE 'modified' END AS "change!",
            CASE WHEN o.checksum NOT LIKE 'crc64:%' THEN o.checksum END AS "old_md5?",
            CASE WHEN o.checksum LIKE 'crc64:%' THEN substr(o.checksum, 7) END AS "old_crc64?", o.size AS "old_size?",
            CASE WHEN n.checksum NOT LIKE 'crc64:%' THEN n.checksum END AS "new_md5?",
            CASE WHEN n.checksum LIKE 'crc64:%' THEN substr(n.checksum, 7) END AS "new_crc64?", n.size AS "new_size?"
            FROM (SELECT path, checksum, size, sha256, coalesce(sha256, checksum) AS content
                  FROM launcher_entries JOIN launcher_blobs USING (checksum, size) WHERE release_id = $1) o
            FULL JOIN (SELECT path, checksum, size, sha256, coalesce(sha256, checksum) AS content
                       FROM launcher_entries JOIN launcher_blobs USING (checksum, size) WHERE release_id = $2) n USING (path)
            WHERE $3::text IS NULL OR ((o.content, o.size) IS DISTINCT FROM (n.content, n.size) AND coalesce(o.path, n.path) > $3)
            ORDER BY coalesce(o.path, n.path) LIMIT $4"#,
            from, to, after, limit
        ).fetch_all(self.pool()).await.map_err(db_error)
    }

    pub async fn launcher_manifest(&self, id: i64) -> AppResult<Option<Vec<u8>>> {
        Ok(self
            .launcher_manifest_download(id)
            .await?
            .map(|(_, bytes)| bytes))
    }

    pub async fn launcher_manifest_download(
        &self,
        id: i64,
    ) -> AppResult<Option<(String, Vec<u8>)>> {
        let row = sqlx::query!(
            "SELECT region, raw_manifest FROM launcher_releases WHERE id = $1",
            id
        )
        .fetch_optional(self.pool())
        .await
        .map_err(db_error)?;
        Ok(row.map(|row| (row.region, row.raw_manifest)))
    }

    /// Give exhausted blobs a fresh retry budget when the worker starts.
    pub(crate) async fn requeue_exhausted_launcher_blobs(&self) -> AppResult<()> {
        sqlx::query!(
            "UPDATE launcher_blobs SET retry_at = now(), attempts = 0, last_error = NULL
            WHERE sha256 IS NULL AND retry_at = 'infinity'"
        )
        .execute(self.pool())
        .await
        .map_err(db_error)?;
        Ok(())
    }

    /// Lease the pending blob that has waited longest. The row lock only
    /// lasts for this statement; `FOR NO KEY UPDATE` still permits the FK's
    /// KEY SHARE lock when discovery inserts another release's entries.
    pub async fn claim_launcher_blob(
        &self,
        lease_seconds: i32,
    ) -> AppResult<Option<LauncherBlobJob>> {
        let row = sqlx::query!(
            r#"UPDATE launcher_blobs SET retry_at = now() + make_interval(secs => $1::double precision)
            WHERE (checksum, size) = (
                SELECT b.checksum, b.size FROM launcher_blobs b
                WHERE b.sha256 IS NULL AND b.retry_at <= now()
                    AND EXISTS (SELECT 1 FROM launcher_entries e WHERE (e.checksum, e.size) = (b.checksum, b.size))
                ORDER BY b.retry_at, b.checksum, b.size LIMIT 1 FOR NO KEY UPDATE OF b SKIP LOCKED)
            RETURNING checksum, size, retry_at"#,
            f64::from(lease_seconds)
        )
        .fetch_optional(self.pool())
        .await
        .map_err(db_error)?;
        Ok(row.map(|row| LauncherBlobJob {
            database: self.clone(),
            checksum: row.checksum,
            size: row.size,
            lease: row.retry_at,
        }))
    }

    pub async fn refresh_launcher_ready(&self) -> AppResult<()> {
        sqlx::query!(
            "UPDATE launcher_releases r SET ready_at = now() WHERE ready_at IS NULL AND NOT EXISTS (SELECT 1 FROM launcher_entries e JOIN launcher_blobs b USING (checksum, size) WHERE e.release_id = r.id AND b.sha256 IS NULL)"
        ).execute(self.pool()).await.map_err(db_error)?;
        Ok(())
    }
}

/// The release is a new source for content that is waiting out the backoff of
/// earlier failures or has exhausted its retries: retry it now, with fresh
/// retries. A retry in flight loses its lease, so its failure is not recorded;
/// its download may still finish and complete the blob, which is
/// content-addressed.
async fn requeue_failed_blobs(conn: &mut PgConnection, release_id: i64) -> AppResult<()> {
    sqlx::query!(
        "UPDATE launcher_blobs b SET retry_at = now(), attempts = 0, last_error = NULL
            FROM launcher_entries e
            WHERE e.release_id = $1 AND (b.checksum, b.size) = (e.checksum, e.size)
                AND b.sha256 IS NULL AND b.last_error IS NOT NULL AND b.retry_at > now()",
        release_id
    )
    .execute(conn)
    .await
    .map_err(db_error)?;
    Ok(())
}

impl LauncherBlobJob {
    /// Distinct sources for this content, newest package version first: the
    /// current release's CDN directory is the one most likely to still exist.
    pub async fn sources(&self) -> AppResult<Vec<LauncherBlobSource>> {
        sqlx::query_as!(LauncherBlobSource,
            r#"SELECT e.path, src.base AS "file_path!"
            FROM launcher_entries e JOIN launcher_releases r ON r.id = e.release_id
            CROSS JOIN LATERAL (VALUES (r.file_path, 0), (r.backup_file_path, 1)) src(base, priority)
            WHERE e.checksum = $1 AND e.size = $2 AND src.base IS NOT NULL
            GROUP BY e.path, src.base
            ORDER BY max(launcher_version_key(r.package_version)) DESC, max(r.id) DESC,
                     min(src.priority), e.path, src.base"#,
            &self.checksum, self.size
        ).fetch_all(self.database.pool()).await.map_err(db_error)
    }

    /// Extend the lease before another long step, e.g. the next source.
    /// Fails once the lease has passed to another attempt.
    pub async fn renew(&mut self, lease_seconds: i32) -> AppResult<()> {
        let renewed = sqlx::query_scalar!(
            "UPDATE launcher_blobs SET retry_at = now() + make_interval(secs => $3::double precision)
            WHERE checksum = $1 AND size = $2 AND sha256 IS NULL AND retry_at = $4 RETURNING retry_at",
            &self.checksum, self.size, f64::from(lease_seconds), self.lease
        ).fetch_optional(self.database.pool()).await.map_err(db_error)?;
        self.lease = renewed.ok_or_else(|| {
            AppError::Application(anyhow::anyhow!(
                "lease on launcher blob {} passed to another attempt",
                self.checksum
            ))
        })?;
        Ok(())
    }

    pub async fn complete(self, sha256: &str) -> AppResult<()> {
        sqlx::query!(
            "UPDATE launcher_blobs SET sha256 = $3, attempts = attempts + 1, last_error = NULL WHERE checksum = $1 AND size = $2 AND sha256 IS NULL",
            &self.checksum, self.size, sha256
        ).execute(self.database.pool()).await.map_err(db_error)?;
        Ok(())
    }

    /// Back off exponentially from `retry_seconds` (capped at one day) for
    /// up to `max_retries` retries. After that the content waits for a worker
    /// restart or a new publication that lists it. Does nothing once the
    /// lease has passed on.
    pub async fn fail(self, error: &str, retry_seconds: i32, max_retries: i32) -> AppResult<()> {
        sqlx::query!(
            "UPDATE launcher_blobs SET attempts = attempts + 1, last_error = $3,
                retry_at = CASE WHEN attempts < $5
                    THEN now() + make_interval(secs => least($4::double precision * power(2::double precision, least(attempts, 16)), 86400))
                    ELSE 'infinity' END
            WHERE checksum = $1 AND size = $2 AND sha256 IS NULL AND retry_at = $6",
            &self.checksum, self.size, error, f64::from(retry_seconds), max_retries, self.lease
        ).execute(self.database.pool()).await.map_err(db_error)?;
        Ok(())
    }
}
