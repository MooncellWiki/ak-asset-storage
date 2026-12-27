use crate::{
    AppError, AppResult,
    config::Region,
    database::{
        Database,
        row::{AssetMappingStatus, VersionRow},
    },
    external::{ak_api::AkApi, notification::NotificationClient},
    service::types::{HotUpdateList, RemoteVersion},
};
use tracing::{error, info, instrument};

#[derive(Clone)]
pub struct VersionCheckService {
    pub database: Database,
    pub ak_api: AkApi,
    pub notification: NotificationClient,
    pub schedule_extraction: bool,
}

impl VersionCheckService {
    #[instrument(name = "services.asset_check", skip_all)]
    pub async fn perform_check(&self) -> AppResult<bool> {
        match self.inner_perform().await {
            Ok(has_update) => Ok(has_update),
            Err(err) => {
                error!("check failed: {err:?}");
                Err(err)
            }
        }
    }

    async fn inner_perform(&self) -> AppResult<bool> {
        let remote = self.ak_api.get_version().await?;
        info!(
            "remote version {} {}",
            &remote.client_version, &remote.res_version
        );
        self.check_and_save(remote).await
    }

    pub async fn check_and_save(&self, remote: RemoteVersion) -> AppResult<bool> {
        let region = self.ak_api.region();
        if self
            .database
            .has_resource_version(region, &remote.res_version)
            .await?
        {
            info!("no change, skip");
            return Ok(false);
        }

        let hot_update_list = self.ak_api.get_hot_update_list(&remote.res_version).await?;
        let version_id = HotUpdateList::new(&hot_update_list)?.version_id;
        // Older CN manifests may omit versionId. Never publish a different
        // resource version from the one the Android endpoint advertised.
        if version_id
            .as_deref()
            .map_or(region != Region::Cn, |id| id != remote.res_version)
        {
            return Err(AppError::ExternalService(anyhow::anyhow!(
                "{} expected hot update list for {}, got {version_id:?}",
                region.code(),
                remote.res_version
            )));
        }
        let prev = self.database.latest_version_in(region).await?;
        let version = VersionRow {
            id: None,
            region,
            res: remote.res_version.clone(),
            client: remote.client_version.clone(),
            hot_update_list,
            is_ready: false,
            asset_mapping_status: AssetMappingStatus::Pending,
        };

        let extract_from = prev
            .as_ref()
            .filter(|_| self.schedule_extraction)
            .and_then(|v| v.id);
        if self
            .database
            .publish_version(version, extract_from)
            .await?
            .is_none()
        {
            return Ok(false);
        }
        let (old_client, old_res) = prev
            .as_ref()
            .map_or(("", ""), |v| (v.client.as_str(), v.res.as_str()));
        self.notification
            .notify_update(
                old_client,
                old_res,
                &remote.client_version,
                &remote.res_version,
            )
            .await;
        info!("new version created and ready for download");
        Ok(true)
    }
}
