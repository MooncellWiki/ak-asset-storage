use crate::{
    AppResult,
    config::{AppSettings, Region},
    database::Database,
    external::{
        ak_api::AkApi, github::GithubClient, kubernetes::KubernetesClient,
        notification::NotificationClient, s3::S3Storage,
    },
    runtime,
    service::{
        asset_download::{AndroidArchive, AssetDownloadService},
        asset_mapping_import::AssetMappingImportService,
        item_demand_import::ItemDemandImportService,
        launcher_archive::LauncherArchiveService,
        story_usage::StoryUsageImportService,
        version_check::VersionCheckService,
    },
    worker::{
        WatchTiming, gamedata_ready_watcher::GameDataReadyWatcher,
        item_demand_watcher::ItemDemandWatcher, manifest_watcher::ManifestWatcher,
        sync::SyncWorker,
    },
};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tracing::info;

fn launcher_service(
    settings: &AppSettings,
    database: &Database,
    storage: &S3Storage,
) -> AppResult<Option<(LauncherArchiveService, Duration)>> {
    let Some(config) = &settings.launcher else {
        return Ok(None);
    };
    let service = LauncherArchiveService::new(config, database.clone(), storage.clone())?;
    Ok(Some((
        service,
        Duration::from_secs(config.poll_interval_seconds),
    )))
}

pub async fn execute(
    settings: &AppSettings,
    regions: &[Region],
    concurrent: usize,
    poll_interval_seconds: u64,
    watch_timing: WatchTiming,
) -> AppResult<()> {
    info!(android_regions = ?regions, "Starting worker...");
    let database = Database::connect(&settings.database).await?;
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

    let archive = Arc::new(AndroidArchive::new(database.clone(), s3, concurrent));
    let mut sync_workers = Vec::new();
    for &region in regions {
        let ak_api = AkApi::for_region(&settings.ak, region)?;
        let mailer = NotificationClient::for_region(settings.mailer.as_ref(), region)?;
        sync_workers.push(SyncWorker {
            version_check: VersionCheckService {
                database: database.clone(),
                ak_api: ak_api.clone(),
                notification: mailer.clone(),
                schedule_extraction: kubernetes.is_some(),
            },
            download: AssetDownloadService {
                archive: archive.clone(),
                ak_api,
                notification: mailer,
            },
            poll_interval: Duration::from_secs(poll_interval_seconds),
        });
    }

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
    let mut android = futures::future::join_all(sync_workers.iter().map(SyncWorker::run));
    tokio::select! {
        () = crate::worker::torappu::run(&database, kubernetes.as_ref(), regions) => {}
        () = launcher_loop => {}
        _ = &mut android => {}
        () = runtime::shutdown_signal() => {
            info!("Shutdown signal received, finishing active Android bundles...");
            archive.shutdown.cancel();
            android.await;
        }
    }

    drop(gamedata_ready_watcher);
    drop(item_demand_watcher);
    drop(manifest_watcher);
    info!("Worker has stopped.");
    Ok(())
}
