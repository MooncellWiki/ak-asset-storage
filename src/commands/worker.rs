use crate::{
    AppResult,
    config::AppSettings,
    database::Database,
    external::{
        ak_api::AkApi, github::GithubClient, kubernetes::KubernetesClient,
        notification::NotificationClient, s3::S3Storage,
    },
    runtime,
    service::{
        asset_download::AssetDownloadService, asset_mapping_import::AssetMappingImportService,
        item_demand_import::ItemDemandImportService, launcher_archive::LauncherArchiveService,
        story_usage::StoryUsageImportService, version_check::VersionCheckService,
    },
    worker::{
        WatchTiming, gamedata_ready_watcher::GameDataReadyWatcher,
        item_demand_watcher::ItemDemandWatcher, manifest_watcher::ManifestWatcher,
        sync::SyncWorker,
    },
};
use std::{path::PathBuf, time::Duration};
use tracing::info;

fn launcher_service(
    settings: &AppSettings,
    database: &Database,
    storage: &S3Storage,
) -> AppResult<Option<(LauncherArchiveService, Duration)>> {
    let Some(config) = &settings.launcher else {
        return Ok(None);
    };
    let mut service = LauncherArchiveService::new(config, database.clone(), storage.clone())?;
    service.trigger_gamedata = !settings.gamedata_regions().is_empty();
    Ok(Some((
        service,
        Duration::from_secs(config.poll_interval_seconds),
    )))
}

pub async fn execute(
    settings: &AppSettings,
    concurrent: usize,
    poll_interval_seconds: u64,
    watch_timing: WatchTiming,
) -> AppResult<()> {
    info!("Starting worker...");
    let database = Database::connect(&settings.database).await?;
    let ak_api = AkApi::new(&settings.ak)?;
    let notification = NotificationClient::new(&settings.mailer)?;
    let s3 = S3Storage::new(&settings.s3)?;
    let launcher = launcher_service(settings, &database, &s3)?;

    let kubernetes = if let Some(kubernetes_config) = &settings.torappu.kubernetes {
        info!("Kubernetes configuration found, creating Job launcher");
        Some(KubernetesClient::new(kubernetes_config.clone()).await?)
    } else {
        info!("Kubernetes configuration not found, skipping Job launcher");
        None
    };

    let github = if let Some(github_config) = &settings.torappu.github {
        info!("GitHub configuration found, creating GitHub client");
        Some(GithubClient::new(github_config.clone())?)
    } else {
        info!("GitHub configuration not found, skipping GitHub service");
        None
    };

    let sync_worker = SyncWorker::new(
        VersionCheckService {
            database: database.clone(),
            ak_api: ak_api.clone(),
            notification: notification.clone(),
            schedule_extraction: kubernetes.is_some(),
        },
        AssetDownloadService {
            database: database.clone(),
            ak_api,
            notification,
            storage: s3,
            concurrent,
        },
        Duration::from_secs(poll_interval_seconds),
    );

    let gamedata_root = PathBuf::from(&settings.torappu.asset_base_path).join("gamedata");
    let import_service = AssetMappingImportService {
        database: database.clone(),
        gamedata_root: gamedata_root.clone(),
    };
    let manifest_watcher = ManifestWatcher::new(import_service, &gamedata_root, watch_timing)
        .map_err(crate::AppError::Application)?;

    let item_demand_path = PathBuf::from(&settings.torappu.asset_base_path)
        .join("raw")
        .join("itemDemand.json");
    let item_demand_service = ItemDemandImportService {
        database: database.clone(),
        file_path: item_demand_path.clone(),
    };
    let item_demand_watcher =
        ItemDemandWatcher::new(item_demand_service, &item_demand_path, watch_timing);

    let gamedata_ready_marker = gamedata_root.join("latest").join(".gamedata-ready.json");
    let story_usage_service = StoryUsageImportService {
        database: database.clone(),
        gamedata_root: gamedata_root.clone(),
    };
    let gamedata_ready_watcher = GameDataReadyWatcher::new(
        story_usage_service,
        github,
        &gamedata_ready_marker,
        watch_timing,
    );

    info!("Worker is running. Press Ctrl+C to stop.");
    let launcher_loop = async {
        if let Some((service, interval)) = &launcher {
            crate::worker::launcher::run(service, *interval).await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        () = crate::worker::torappu::run(&database, kubernetes.as_ref(), settings.gamedata_regions()) => {
            sync_worker.stop();
        }
        () = launcher_loop => {
            sync_worker.stop();
        }
        () = sync_worker.run() => {
            info!("Worker loop exited.");
        }
        () = runtime::shutdown_signal() => {
            info!("Shutdown signal received, stopping worker...");
            sync_worker.stop();
        }
    }

    drop(gamedata_ready_watcher);
    drop(item_demand_watcher);
    drop(manifest_watcher);
    info!("Worker has stopped.");
    Ok(())
}
