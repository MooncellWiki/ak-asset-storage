use crate::{
    AppError, AppResult, config::Region, database::Database, external::kubernetes::KubernetesClient,
};
use std::time::Duration;
use tokio::time::{MissedTickBehavior, interval, timeout};
use tracing::{debug, error, info};

pub async fn run(database: &Database, kubernetes: Option<&KubernetesClient>, regions: &[Region]) {
    let Some(kubernetes) = kubernetes else {
        return std::future::pending().await;
    };
    let mut timer = interval(Duration::from_secs(5));
    timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        timer.tick().await;
        if let Err(err) = dispatch(database, kubernetes, regions).await {
            error!(
                ?err,
                "Torappu submission failed; will retry after the lease expires"
            );
        }
    }
}

pub async fn dispatch(
    database: &Database,
    kubernetes: &KubernetesClient,
    regions: &[Region],
) -> AppResult<()> {
    let Some(job) = database.claim_torappu_job(regions).await? else {
        return Ok(());
    };
    let region = job.region;
    // Bound the whole API exchange to less than the two-minute claim lease.
    match timeout(
        Duration::from_secs(60),
        kubernetes.submit_queued(database, &job),
    )
    .await
    .map_err(|_| anyhow::anyhow!("Timed out submitting Torappu job {}", job.id))?
    {
        Ok(Some(name)) => {
            info!(?region, queue_id = %job.id, %name, "Kubernetes accepted Torappu job");
            database.acknowledge_torappu_job(job.id).await
        }
        Ok(None) => Ok(()),
        Err(AppError::JobAlreadyRunning(name)) => {
            debug!(?region, queue_id = %job.id, %name, "Waiting for active Torappu job");
            database.defer_torappu_job(&job).await
        }
        Err(err) => Err(err),
    }
}
