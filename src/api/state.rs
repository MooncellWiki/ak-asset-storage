use crate::{
    AppError, AppResult,
    config::AppSettings,
    database::Database,
    external::{kubernetes::KubernetesClient, plocate::PlocateIndex, torappu::TorappuClient},
};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, TryAcquireError};
use tracing::{info, warn};

#[derive(Debug, Clone)]
pub struct AppState {
    pub database: Database,
    pub settings: Arc<AppSettings>,
    pub torappu: TorappuClient,
    pub plocate: PlocateIndex,
    pub kubernetes: Option<KubernetesClient>,
    pub search_gate: SearchGate,
}

/// Caps how many asset searches execute at once (issue #177).
///
/// The gate is shared by the REST and MCP entry points.
/// Requests beyond the limit fail fast instead of queueing,
/// so a burst of expensive searches cannot exhaust worker threads or pile up
/// memory. Callers move the acquired permit into the blocking task so it is
/// held until the search actually finishes.
#[derive(Debug, Clone)]
pub struct SearchGate {
    permits: Arc<Semaphore>,
}

impl SearchGate {
    #[must_use]
    pub fn new(limit: usize) -> Self {
        Self {
            permits: Arc::new(Semaphore::new(limit)),
        }
    }

    /// Fails with `AppError::RateLimited` (429 at the REST layer, a
    /// retryable error over MCP) when all permits are taken.
    pub fn try_acquire(&self) -> AppResult<OwnedSemaphorePermit> {
        self.permits
            .clone()
            .try_acquire_owned()
            .map_err(|err| match err {
                TryAcquireError::NoPermits => {
                    AppError::RateLimited("search capacity is busy; retry shortly")
                }
                TryAcquireError::Closed => AppError::Application(err.into()),
            })
    }
}

impl AppState {
    pub async fn from_settings(settings: Arc<AppSettings>) -> AppResult<Self> {
        let database = Database::connect(&settings.database).await?;
        let kubernetes = if let Some(kubernetes_config) = &settings.torappu.kubernetes {
            info!("Kubernetes configuration found, creating Job launcher");
            Some(
                KubernetesClient::new(kubernetes_config.clone())
                    .await
                    .map_err(|err| {
                        warn!("Failed to create Kubernetes client: {err}");
                        err
                    })?,
            )
        } else {
            info!("Kubernetes configuration not found, skipping Job launcher");
            None
        };

        let search_gate = SearchGate::new(settings.torappu.search_concurrency);
        Ok(Self {
            database,
            torappu: TorappuClient {
                asset_base_path: PathBuf::from(&settings.torappu.asset_base_path),
            },
            plocate: PlocateIndex::new(
                std::path::Path::new(&settings.torappu.asset_base_path),
                &settings.torappu.plocate,
            )?,
            settings,
            kubernetes,
            search_gate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_rejects_beyond_the_limit_and_releases_on_drop() {
        let gate = SearchGate::new(2);
        let first = gate.try_acquire().expect("first permit");
        let second = gate.try_acquire().expect("second permit");
        let err = gate.try_acquire().unwrap_err();
        assert!(matches!(err, AppError::RateLimited(_)), "{err:?}");
        drop(first);
        assert!(gate.try_acquire().is_ok(), "dropped permit is reusable");
        drop(second);
    }
}
