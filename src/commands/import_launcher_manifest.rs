use crate::{
    config::{AppSettings, LauncherRegion},
    database::Database,
    external::launcher::{LauncherClient, LauncherPublication},
    service::launcher_archive::import_publication,
};
use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use tracing::info;

#[derive(Deserialize)]
struct ManifestMetadata {
    region: Option<LauncherRegion>,
    version: String,
    client_version: String,
    file_path: String,
    game_files_md5: String,
    game_files_path: Option<PathBuf>,
}

pub(super) fn parse_region(value: &str) -> Result<LauncherRegion, String> {
    LauncherRegion::from_str(value, true)
        .ok()
        .filter(|region| region.uses_game_files())
        .ok_or_else(|| "game_files imports require CN or TW".to_owned())
}

pub async fn execute(
    settings: &AppSettings,
    region: Option<LauncherRegion>,
    metadata_paths: &[PathBuf],
) -> Result<()> {
    let database = Database::connect(&settings.database).await?;
    let config = settings.launcher.clone().unwrap_or_default();
    let client = LauncherClient::new(&config)?;
    for path in metadata_paths {
        import_metadata(&database, &client, region, path)
            .await
            .with_context(|| format!("import launcher metadata {}", path.display()))?;
    }
    Ok(())
}

async fn import_metadata(
    database: &Database,
    client: &LauncherClient,
    region: Option<LauncherRegion>,
    path: &Path,
) -> Result<()> {
    let bytes = tokio::fs::read(path).await?;
    let metadata: ManifestMetadata = serde_json::from_slice(&bytes)?;
    if let (Some(selected), Some(declared)) = (region, metadata.region) {
        ensure!(
            selected == declared,
            "--region {} conflicts with metadata region {}",
            selected.code(),
            declared.code()
        );
    }
    let region = region.or(metadata.region).unwrap_or(LauncherRegion::Cn);
    let publication = LauncherPublication {
        package_version: metadata.version,
        game_version: metadata.client_version,
        file_path: metadata.file_path,
        manifest_md5: metadata.game_files_md5.to_ascii_lowercase(),
    };
    publication.validate()?;
    let game_files_path = metadata
        .game_files_path
        .map(|file| path.with_file_name(file));
    if !import_publication(
        database,
        client,
        region,
        &publication,
        game_files_path.as_deref(),
    )
    .await?
    {
        info!(
            region = region.code(),
            package_version = publication.package_version,
            manifest_md5 = publication.manifest_md5,
            "PC launcher release already imported"
        );
    }
    Ok(())
}
