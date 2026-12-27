use crate::{
    AppResult,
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
        let exists = self
            .database
            .is_client_and_res_exist(&remote.client_version, &remote.res_version)
            .await?;

        if exists {
            info!("no change, skip");
            return Ok(false);
        }

        let prev = self.database.get_latest_version().await?;
        if let Some(prev) = &prev {
            self.notification
                .notify_update(
                    &prev.client,
                    &prev.res,
                    &remote.client_version,
                    &remote.res_version,
                )
                .await;
        } else {
            self.notification
                .notify_update("", "", &remote.client_version, &remote.res_version)
                .await;
        }

        let hot_update_list = self.ak_api.get_hot_update_list(&remote.res_version).await?;
        HotUpdateList::new(&hot_update_list)?;
        let RemoteVersion {
            res_version,
            client_version,
        } = &remote;
        let version = VersionRow {
            id: None,
            res: res_version.clone(),
            client: client_version.clone(),
            hot_update_list,
            is_ready: false,
            asset_mapping_status: AssetMappingStatus::Pending,
        };

        let extract_from = prev.filter(|_| self.schedule_extraction).and_then(|v| v.id);
        self.database.publish_version(version, extract_from).await?;
        info!("new version created and ready for download");

        Ok(true)
    }
}
