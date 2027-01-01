use crate::service::{asset_download::AssetDownloadService, version_check::VersionCheckService};
use std::time::Duration;
use tokio::time::{MissedTickBehavior, interval, sleep};
use tracing::{error, instrument};

pub struct SyncWorker {
    pub version_check: VersionCheckService,
    pub download: AssetDownloadService,
    pub poll_interval: Duration,
}

impl SyncWorker {
    /// Discovery and archival run independently. Historical versions can be
    /// published by another process even when the upstream version never changes.
    #[instrument(name = "services.android_sync", skip_all, fields(region = self.version_check.ak_api.region().code()))]
    pub async fn run(&self) {
        let shutdown = &self.download.archive.shutdown;
        let poll = async {
            let mut timer = interval(self.poll_interval);
            timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
            loop {
                timer.tick().await;
                if let Err(err) = self.version_check.perform_check().await {
                    error!(?err, "Android version check failed");
                }
            }
        };
        let download = async {
            // Drain unfinished versions immediately after a restart, even
            // if the upstream version endpoint is unavailable.
            while !shutdown.is_cancelled() {
                let delay = match self.download.perform_download().await {
                    Ok(true) => continue,
                    Ok(false) => Duration::from_secs(5),
                    Err(err) => {
                        error!(?err, "Retrying Android download in one minute");
                        Duration::from_mins(1)
                    }
                };
                shutdown.run_until_cancelled(sleep(delay)).await;
            }
        };
        tokio::join!(shutdown.run_until_cancelled(poll), download);
    }
}
