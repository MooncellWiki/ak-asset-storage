use super::db_error;
use crate::{
    AppError, AppResult,
    config::Region,
    database::{
        Database,
        model::{VersionDetails, VersionSummary},
        row::{AssetMappingStatus, VersionRow},
    },
};
use sqlx::query_as;

// Keep version lookup scoped even when two regions publish the same resVersion.
macro_rules! version_row {
    ($db:expr, $filter:literal, $($arg:expr),+ $(,)?) => {
        query_as!(
            VersionRow,
            r#"SELECT id, region AS "region: Region", res, client, is_ready, hot_update_list,
                      asset_mapping_status AS "asset_mapping_status: AssetMappingStatus"
               FROM versions WHERE "# + $filter,
            $($arg),+
        )
        .fetch_optional($db.pool())
        .await
        .map_err(db_error)
    };
}

impl Database {
    pub async fn create_version(&self, version: VersionRow) -> AppResult<i32> {
        self.publish_version(version, None)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Android resource version already exists").into())
    }

    pub(crate) async fn publish_version(
        &self,
        version: VersionRow,
        extract_from: Option<i32>,
    ) -> AppResult<Option<i32>> {
        let mut tx = self.pool().begin().await.map_err(db_error)?;
        let Some(id) = sqlx::query_scalar!(
            "INSERT INTO versions (region, res, client, is_ready, hot_update_list, asset_mapping_status)
             VALUES ($1, $2, $3, $4, $5, $6::asset_mapping_status)
             ON CONFLICT (region, res) DO NOTHING RETURNING id",
            version.region.code(),
            version.res,
            version.client,
            version.is_ready,
            version.hot_update_list,
            version.asset_mapping_status as AssetMappingStatus
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)? else {
            return Ok(None);
        };

        if let Some(previous) = extract_from {
            sqlx::query!(
                "INSERT INTO torappu_jobs (version_id, previous_version_id) VALUES ($1, $2)",
                id,
                previous
            )
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        }
        tx.commit().await.map_err(db_error)?;
        Ok(Some(id))
    }

    pub async fn get_version_by_id(&self, id: i32) -> AppResult<Option<VersionRow>> {
        version_row!(self, "id = $1", id)
    }

    pub async fn get_version_by_res(
        &self,
        region: Region,
        res: &str,
    ) -> AppResult<Option<VersionRow>> {
        version_row!(self, "region = $1 AND res = $2", region.code(), res)
    }

    pub async fn get_latest_version(&self) -> AppResult<Option<VersionRow>> {
        self.latest_version_in(Region::Cn).await
    }

    pub(crate) async fn latest_version_in(&self, region: Region) -> AppResult<Option<VersionRow>> {
        version_row!(
            self,
            r#"region = $1 ORDER BY res COLLATE "C" DESC LIMIT 1"#,
            region.code()
        )
    }

    /// The manifest watcher only imports CN. A pending download is distinct
    /// from a version with an imported resource manifest.
    pub async fn get_latest_ready_version(&self) -> AppResult<Option<VersionRow>> {
        version_row!(
            self,
            r#"region = 'CN' AND asset_mapping_status = $1 ORDER BY res COLLATE "C" DESC LIMIT 1"#,
            AssetMappingStatus::Ready as AssetMappingStatus
        )
    }

    pub(crate) async fn has_resource_version(&self, region: Region, res: &str) -> AppResult<bool> {
        sqlx::query_scalar!(
            r#"SELECT EXISTS(SELECT FROM versions WHERE region = $1 AND res = $2) AS "exists!""#,
            region.code(),
            res
        )
        .fetch_one(self.pool())
        .await
        .map_err(db_error)
    }

    pub(crate) async fn get_oldest_unready_version(
        &self,
        region: Region,
    ) -> AppResult<Option<VersionRow>> {
        version_row!(
            self,
            r#"region = $1 AND NOT is_ready ORDER BY res COLLATE "C" LIMIT 1"#,
            region.code()
        )
    }

    pub(crate) async fn get_download_baseline(
        &self,
        region: Region,
        res: &str,
    ) -> AppResult<Option<(i32, String)>> {
        let baseline = sqlx::query!(
            r#"SELECT id, hot_update_list FROM versions
               WHERE region = $2 AND is_ready AND res COLLATE "C" < $1
               ORDER BY res COLLATE "C" DESC LIMIT 1"#,
            res,
            region.code()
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
        self.query_region_versions(Region::Cn).await
    }

    pub async fn query_region_versions(&self, region: Region) -> AppResult<Vec<VersionSummary>> {
        query_as!(
            VersionSummary,
            r#"SELECT id, client AS client_version, res AS res_version, is_ready,
                      asset_mapping_status::text AS "asset_mapping_status!"
               FROM versions WHERE region = $1 ORDER BY res COLLATE "C""#,
            region.code()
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
