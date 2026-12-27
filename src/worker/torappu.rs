use crate::{
    AppError, AppResult, config::LauncherRegion, database::Database,
    external::kubernetes::KubernetesClient,
};
use std::time::Duration;
use tokio::time::{MissedTickBehavior, interval, timeout};
use tracing::{debug, error, info};

pub async fn run(
    database: &Database,
    kubernetes: Option<&KubernetesClient>,
    gamedata_regions: &[LauncherRegion],
) {
    let Some(kubernetes) = kubernetes else {
        return std::future::pending().await;
    };
    // Always service the legacy Android queue, even without PC tracking.
    let regions = std::iter::once(LauncherRegion::Cn).chain(
        gamedata_regions
            .iter()
            .copied()
            .filter(|region| *region != LauncherRegion::Cn),
    );
    futures::future::join_all(regions.map(|region| async move {
        let mut timer = interval(Duration::from_secs(5));
        timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            if let Err(err) = dispatch(
                database,
                kubernetes,
                region,
                gamedata_regions.contains(&region),
            )
            .await
            {
                error!(
                    ?err,
                    ?region,
                    "Torappu submission failed; will retry after the lease expires"
                );
            }
        }
    }))
    .await;
}

pub async fn dispatch(
    database: &Database,
    kubernetes: &KubernetesClient,
    region: LauncherRegion,
    gamedata: bool,
) -> AppResult<()> {
    let Some(job) = database.claim_torappu_job(region, gamedata).await? else {
        return Ok(());
    };
    // Bound the whole API exchange to less than the two-minute claim lease.
    match timeout(Duration::from_secs(60), kubernetes.submit_queued(&job))
        .await
        .map_err(|_| anyhow::anyhow!("Timed out submitting Torappu job {}", job.id))?
    {
        Ok(name) => {
            info!(?region, queue_id = %job.id, %name, "Kubernetes accepted Torappu job");
            database.acknowledge_torappu_job(&job).await
        }
        Err(AppError::JobAlreadyRunning(name)) => {
            debug!(?region, queue_id = %job.id, %name, "Waiting for active Torappu job");
            database.defer_torappu_job(&job).await
        }
        Err(err) => Err(err),
    }
}
