use crate::{
    AppResult,
    database::{
        Database,
        row::{AssetMappingStatus, VersionRow},
        version::check_backfill_client,
    },
    external::{ak_api::AkApi, kubernetes::KubernetesClient, notification::NotificationClient},
    service::types::{HotUpdateList, RemoteVersion},
};
use std::{collections::HashMap, fs};
use tracing::{error, info, instrument};

#[derive(Clone)]
pub struct VersionCheckService {
    pub database: Database,
    pub ak_api: AkApi,
    pub notification: NotificationClient,
    pub kubernetes: Option<KubernetesClient>,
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

    #[allow(clippy::cognitive_complexity)]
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

        self.save_version(&remote).await?;
        let RemoteVersion {
            res_version,
            client_version,
        } = &remote;

        if let Some(kubernetes) = &self.kubernetes
            && let Some(prev) = &prev
        {
            info!("Attempting to launch Kubernetes Job for new version");
            match kubernetes
                .launch_container(
                    client_version,
                    res_version,
                    &prev.client,
                    &prev.res,
                    None,
                    None,
                )
                .await
            {
                Ok(job_name) => {
                    info!("Kubernetes Job launched successfully: {job_name}");
                }
                Err(err) => error!("Failed to launch Kubernetes Job: {err}"),
            }
        }

        Ok(true)
    }

    pub(crate) async fn prepare_backfill(
        &self,
        versions: &[RemoteVersion],
        before_version_id: Option<i32>,
    ) -> AppResult<Vec<i32>> {
        let mut known: HashMap<_, _> = self
            .database
            .query_versions()
            .await?
            .into_iter()
            .map(|v| (v.res_version, v.client_version))
            .collect();
        // A full historical CSV can contain hundreds of multi-megabyte manifests.
        let staging = tempfile::tempdir()?;
        let mut manifests = Vec::new();
        for (index, version) in versions.iter().enumerate() {
            if let Some(client) = known.get(&version.res_version) {
                check_backfill_client(&version.res_version, client, &version.client_version)?;
                continue;
            }
            let path = staging.path().join(index.to_string());
            fs::write(&path, self.fetch_manifest(version).await?)?;
            manifests.push((version, path));
            known.insert(version.res_version.clone(), version.client_version.clone());
        }
        self.database
            .insert_backfill_versions(
                before_version_id,
                manifests.into_iter().map(|(v, path)| {
                    Ok((
                        v.res_version.as_str(),
                        v.client_version.as_str(),
                        fs::read_to_string(path)?,
                    ))
                }),
            )
            .await?;
        let resources = versions
            .iter()
            .map(|v| v.res_version.clone())
            .collect::<Vec<_>>();
        self.database.pending_listed_versions(&resources).await
    }

    async fn fetch_manifest(&self, remote: &RemoteVersion) -> AppResult<String> {
        let hot_update_list = self.ak_api.get_hot_update_list(&remote.res_version).await?;
        HotUpdateList::new(&hot_update_list)?;
        Ok(hot_update_list)
    }

    async fn save_version(&self, remote: &RemoteVersion) -> AppResult<()> {
        let hot_update_list = self.fetch_manifest(remote).await?;
        let id = self
            .database
            .create_version(VersionRow {
                id: None,
                res: remote.res_version.clone(),
                client: remote.client_version.clone(),
                hot_update_list,
                is_ready: false,
                asset_mapping_status: AssetMappingStatus::Pending,
            })
            .await?;
        info!(id, "new version created and ready for download");
        Ok(())
    }
}
