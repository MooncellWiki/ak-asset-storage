use crate::service::{asset_download::AssetDownloadService, version_check::VersionCheckService};
use std::time::Duration;
use tokio::{
    sync::Notify,
    time::{MissedTickBehavior, interval, sleep},
};
use tracing::{error, instrument};

pub struct SyncWorker {
    pub version_check: VersionCheckService,
    pub download: AssetDownloadService,
    pub poll_interval: Duration,
}

impl SyncWorker {
    /// Polling continues during downloads. Notify retains a wakeup if a
    /// publication races the final empty query, or arrives during a retry.
    #[instrument(name = "services.android_sync", skip_all, fields(region = self.version_check.ak_api.region().code()))]
    pub async fn run(&self) {
        let published = Notify::new();
        let poll = async {
            let mut timer = interval(self.poll_interval);
            timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
            loop {
                timer.tick().await;
                if matches!(self.version_check.perform_check().await, Ok(true)) {
                    published.notify_one();
                }
            }
        };
        let download = async {
            // Drain unfinished versions immediately after a restart, even
            // if the upstream version endpoint is unavailable.
            loop {
                match self.download.perform_download().await {
                    Ok(true) => {}
                    Ok(false) => published.notified().await,
                    Err(err) => {
                        error!(?err, "Retrying Android download in one minute");
                        sleep(Duration::from_mins(1)).await;
                    }
                }
            }
        };
        tokio::join!(poll, download);
    }
}
