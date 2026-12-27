use crate::service::launcher_archive::LauncherArchiveService;
use futures::future::join_all;
use std::time::Duration;
use tokio::time::{MissedTickBehavior, interval};
use tracing::error;

pub async fn run(service: &LauncherArchiveService, poll_interval: Duration) {
    // Each region has its own loop, so an unresponsive server only delays its
    // own next poll.
    let discovery = join_all(service.client.regions().iter().map(|&region| async move {
        let mut timer = interval(poll_interval);
        timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            if let Err(err) = service.discover(region).await {
                error!(?err, region = region.code(), "PC launcher discovery failed");
            }
        }
    }));
    let archival = async {
        let mut timer = interval(Duration::from_secs(5));
        timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
        // Wait for the startup reset before claiming files, including when the
        // database is temporarily unavailable.
        timer.tick().await;
        while let Err(err) = service.database.requeue_exhausted_launcher_blobs().await {
            error!(?err, "Failed to requeue exhausted PC launcher blobs");
            timer.tick().await;
        }
        loop {
            if let Err(err) = service.archive_pending().await {
                error!(?err, "PC launcher archival failed");
            }
            timer.tick().await;
        }
    };
    tokio::join!(discovery, archival);
}
