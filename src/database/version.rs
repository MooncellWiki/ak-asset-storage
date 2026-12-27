use super::db_error;
use crate::{
    AppError, AppResult,
    database::{
        Database,
        model::{VersionDetails, VersionSummary},
        row::{AssetMappingStatus, VersionRow},
    },
};
use sqlx::query_as;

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
        self.publish_version(version, None).await
    }

    pub(crate) async fn publish_version(
        &self,
        version: VersionRow,
        extract_from: Option<i32>,
    ) -> AppResult<i32> {
        let mut tx = self.pool().begin().await.map_err(db_error)?;
        let row = sqlx::query!(
            "INSERT INTO versions (res, client, is_ready, hot_update_list, asset_mapping_status) VALUES ($1, $2, $3, $4, $5::asset_mapping_status) RETURNING id",
            version.res,
            version.client,
            version.is_ready,
            version.hot_update_list,
            version.asset_mapping_status as AssetMappingStatus
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;

        if let Some(previous) = extract_from {
            sqlx::query!(
                "INSERT INTO torappu_jobs (version_id, previous_version_id) VALUES ($1, $2)",
                row.id,
                previous
            )
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        }
        tx.commit().await.map_err(db_error)?;
        Ok(row.id)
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
            r#"SELECT id, res, client, is_ready, hot_update_list,
                      asset_mapping_status AS "asset_mapping_status!: AssetMappingStatus"
               FROM versions ORDER BY res COLLATE "C" DESC LIMIT 1"#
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
            r#"SELECT id, res, client, is_ready, hot_update_list,
                      asset_mapping_status AS "asset_mapping_status!: AssetMappingStatus"
               FROM versions WHERE asset_mapping_status = $1
               ORDER BY res COLLATE "C" DESC LIMIT 1"#,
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
            r#"SELECT id, res, client, is_ready, hot_update_list,
                      asset_mapping_status AS "asset_mapping_status!: AssetMappingStatus"
               FROM versions WHERE NOT is_ready ORDER BY res COLLATE "C" LIMIT 1"#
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
        res: &str,
    ) -> AppResult<Option<(i32, String)>> {
        let baseline = sqlx::query!(
            r#"SELECT id, hot_update_list FROM versions
               WHERE is_ready AND res COLLATE "C" < $1
               ORDER BY res COLLATE "C" DESC LIMIT 1"#,
            res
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
            r#"SELECT id, client AS client_version, res AS res_version, is_ready,
                      asset_mapping_status::text AS "asset_mapping_status!"
               FROM versions ORDER BY res COLLATE "C""#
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
