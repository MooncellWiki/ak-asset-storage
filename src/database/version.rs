use crate::{
    AppError, AppResult,
    database::{
        Database, db_error,
        model::{VersionDetails, VersionSummary},
        row::{AssetMappingStatus, VersionRow},
    },
};
use sqlx::query_as;

pub(crate) fn check_backfill_client(res: &str, existing: &str, client: &str) -> AppResult<()> {
    if existing != client {
        return Err(AppError::InvalidInput(format!(
            "{res} already belongs to client {existing}, CSV specifies {client}"
        )));
    }
    Ok(())
}

fn build_version(
    id: i32,
    res: String,
    client: String,
    is_ready: bool,
    hot_update_list: &str,
    asset_mapping_status: AssetMappingStatus,
) -> VersionRow {
    VersionRow {
        id: Some(id),
        res,
        client,
        is_ready,
        asset_mapping_status,
        hot_update_list: hot_update_list.to_string(),
    }
}

impl Database {
    pub async fn create_version(&self, version: VersionRow) -> AppResult<i32> {
        let row = sqlx::query!(
            "INSERT INTO versions (res, client, is_ready, hot_update_list, asset_mapping_status) VALUES ($1, $2, $3, $4, $5::asset_mapping_status) RETURNING id",
            version.res,
            version.client,
            version.is_ready,
            version.hot_update_list,
            version.asset_mapping_status as AssetMappingStatus
        )
        .fetch_one(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))?;

        Ok(row.id)
    }

    /// Insert the new CSV entries as one block. Manifests are read from local
    /// staging one at a time; no CDN request holds the table lock.
    pub(crate) async fn insert_backfill_versions<'a>(
        &self,
        before_version_id: Option<i32>,
        versions: impl Iterator<Item = AppResult<(&'a str, &'a str, String)>>,
    ) -> AppResult<()> {
        let mut tx = self.pool().begin().await.map_err(db_error)?;
        sqlx::query!("LOCK TABLE versions IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        let anchor = sqlx::query_scalar!(
            "SELECT sort_id FROM versions WHERE $1::int IS NULL OR id = $1 ORDER BY sort_id LIMIT 1",
            before_version_id
        ).fetch_optional(&mut *tx).await.map_err(db_error)?;
        if let Some(id) = before_version_id
            && anchor.is_none()
        {
            return Err(AppError::InvalidInput(format!(
                "unknown --before-version-id {id}"
            )));
        }

        let mut added = Vec::new();
        for entry in versions {
            let (res, client, manifest) = entry?;
            // Another import may have committed this release while we fetched its manifest.
            if let Some(existing) =
                sqlx::query_scalar!("SELECT client FROM versions WHERE res = $1", res)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(db_error)?
            {
                check_backfill_client(res, &existing, client)?;
                continue;
            }
            let id = sqlx::query_scalar!(
                "INSERT INTO versions (res, client, hot_update_list, is_ready, is_backfill)
                 VALUES ($1, $2, $3, false, true) RETURNING id",
                res,
                client,
                manifest
            )
            .fetch_one(&mut *tx)
            .await
            .map_err(db_error)?;
            added.push(id);
        }
        if let Some(anchor) = anchor
            && !added.is_empty()
        {
            // All INSERTs took a fresh tail position from the identity sequence.
            // Move that block into the gap and shift the old suffix in one statement.
            sqlx::query!(
                "UPDATE versions SET sort_id = CASE WHEN id = ANY($1::int[])
                       THEN $2 + (array_position($1, id) - 1)
                       ELSE sort_id + cardinality($1) END
                 WHERE sort_id >= $2",
                &added,
                anchor
            )
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        }
        tx.commit().await.map_err(db_error)
    }

    pub(crate) async fn pending_listed_versions(
        &self,
        resources: &[String],
    ) -> AppResult<Vec<i32>> {
        sqlx::query_scalar!(
            "SELECT id FROM versions WHERE NOT is_ready AND res = ANY($1::text[]) ORDER BY sort_id",
            resources
        )
        .fetch_all(self.pool())
        .await
        .map_err(db_error)
    }

    pub async fn get_version_by_id(&self, id: i32) -> AppResult<Option<VersionRow>> {
        let result = sqlx::query!(
            "SELECT id, res, client, is_ready, hot_update_list, asset_mapping_status AS \"asset_mapping_status!: AssetMappingStatus\" FROM versions WHERE id = $1",
            id
        )
        .fetch_optional(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))?;

        Ok(result.map(|row| {
            build_version(
                row.id,
                row.res,
                row.client,
                row.is_ready,
                &row.hot_update_list,
                row.asset_mapping_status,
            )
        }))
    }

    pub async fn get_version_by_res(&self, res: &str) -> AppResult<Option<VersionRow>> {
        let result = sqlx::query!(
            "SELECT id, res, client, is_ready, hot_update_list, asset_mapping_status AS \"asset_mapping_status!: AssetMappingStatus\" FROM versions WHERE res = $1",
            res
        )
        .fetch_optional(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))?;

        Ok(result.map(|row| {
            build_version(
                row.id,
                row.res,
                row.client,
                row.is_ready,
                &row.hot_update_list,
                row.asset_mapping_status,
            )
        }))
    }

    pub async fn get_latest_version(&self) -> AppResult<Option<VersionRow>> {
        let result = sqlx::query!(
            "SELECT id, res, client, is_ready, hot_update_list, asset_mapping_status AS \"asset_mapping_status!: AssetMappingStatus\" FROM versions ORDER BY sort_id DESC LIMIT 1"
        )
        .fetch_optional(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))?;

        Ok(result.map(|row| {
            build_version(
                row.id,
                row.res,
                row.client,
                row.is_ready,
                &row.hot_update_list,
                row.asset_mapping_status,
            )
        }))
    }

    /// Newest version whose manifest import finished. Version-aware read
    /// paths prefer this so the minutes-long window between a version being
    /// discovered (`pending`) and its manifest being imported does not look
    /// like "resource does not exist".
    pub async fn get_latest_ready_version(&self) -> AppResult<Option<VersionRow>> {
        let result = sqlx::query!(
            "SELECT id, res, client, is_ready, hot_update_list, asset_mapping_status AS \"asset_mapping_status!: AssetMappingStatus\" FROM versions WHERE asset_mapping_status = $1 ORDER BY sort_id DESC LIMIT 1",
            AssetMappingStatus::Ready as AssetMappingStatus
        )
        .fetch_optional(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))?;

        Ok(result.map(|row| {
            build_version(
                row.id,
                row.res,
                row.client,
                row.is_ready,
                &row.hot_update_list,
                row.asset_mapping_status,
            )
        }))
    }

    pub async fn is_client_and_res_exist(&self, client: &str, res: &str) -> AppResult<bool> {
        let result = sqlx::query!(
            "SELECT id FROM versions WHERE client = $1 AND res = $2",
            client,
            res
        )
        .fetch_optional(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))?;

        Ok(result.is_some())
    }

    pub async fn get_oldest_unready_version(&self) -> AppResult<Option<VersionRow>> {
        let result = sqlx::query!(
            "SELECT id, res, client, is_ready, hot_update_list, asset_mapping_status AS \"asset_mapping_status!: AssetMappingStatus\" FROM versions WHERE NOT is_ready AND NOT is_backfill ORDER BY sort_id LIMIT 1"
        )
        .fetch_optional(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))?;

        Ok(result.map(|row| {
            build_version(
                row.id,
                row.res,
                row.client,
                row.is_ready,
                &row.hot_update_list,
                row.asset_mapping_status,
            )
        }))
    }

    pub(crate) async fn get_download_baseline(
        &self,
        version_id: i32,
    ) -> AppResult<Option<(i32, String)>> {
        let baseline = sqlx::query!(
            "SELECT id, hot_update_list FROM versions
             WHERE is_ready AND sort_id < (SELECT sort_id FROM versions WHERE id = $1)
             ORDER BY sort_id DESC LIMIT 1",
            version_id
        )
        .fetch_optional(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))?;
        Ok(baseline.map(|row| (row.id, row.hot_update_list)))
    }

    pub async fn mark_version_ready(&self, id: i32) -> AppResult<()> {
        sqlx::query!("UPDATE versions SET is_ready = true WHERE id = $1", id)
            .execute(self.pool())
            .await
            .map_err(|err| AppError::ExternalService(err.into()))?;
        Ok(())
    }

    pub async fn set_asset_mapping_status(
        &self,
        id: i32,
        status: AssetMappingStatus,
    ) -> AppResult<()> {
        sqlx::query!(
            "UPDATE versions SET asset_mapping_status = $2::asset_mapping_status WHERE id = $1",
            id,
            status as AssetMappingStatus
        )
        .execute(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))?;
        Ok(())
    }

    pub async fn query_versions(&self) -> AppResult<Vec<VersionSummary>> {
        query_as!(
            VersionSummary,
            r#"SELECT id, client as "client_version", res as "res_version", is_ready, asset_mapping_status::text AS "asset_mapping_status!" FROM versions ORDER BY sort_id"#
        )
        .fetch_all(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))
    }

    pub async fn query_version_detail_by_id(&self, id: i32) -> AppResult<Option<VersionDetails>> {
        query_as!(
            VersionDetails,
            r#"SELECT id, client as "client_version", res as "res_version", is_ready, hot_update_list FROM versions WHERE id = $1"#,
            id
        )
        .fetch_optional(self.pool())
        .await
        .map_err(|err| AppError::ExternalService(err.into()))
    }
}
