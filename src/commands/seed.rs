use crate::{
    AppError, AppResult,
    config::{AppSettings, Region},
    database::Database,
    external::{ak_api::AkApi, gamedata::is_version_name, notification::NotificationClient},
    service::{types::RemoteVersion, version_check::VersionCheckService},
};
use std::{fs, path::Path};
use tracing::info;

fn parse_versions(content: &str) -> AppResult<Vec<RemoteVersion>> {
    content
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(index, line)| {
            let mut fields = line.split(',').map(str::trim);
            match (fields.next(), fields.next(), fields.next()) {
                (Some(res), Some(client), None) if is_version_name(res) && !client.is_empty() => {
                    Ok(RemoteVersion {
                        res_version: res.to_owned(),
                        client_version: client.to_owned(),
                    })
                }
                _ => Err(AppError::InvalidInput(format!(
                    "Expected res,client on CSV line {}",
                    index + 1
                ))),
            }
        })
        .collect()
}

pub async fn execute(settings: &AppSettings, region: Region, csv_path: &Path) -> AppResult<()> {
    info!(region = region.code(), path = %csv_path.display(), "Seeding Android versions");
    let versions = parse_versions(&fs::read_to_string(csv_path)?)?;
    let version_check = VersionCheckService {
        database: Database::connect(&settings.database).await?,
        ak_api: AkApi::for_region(&settings.ak, region)?,
        notification: NotificationClient::for_region(settings.mailer.as_ref(), region)?,
        schedule_extraction: false,
    };

    let total = versions.len();
    let mut inserted = 0;
    for remote in versions {
        if version_check.check_and_save(remote).await? {
            inserted += 1;
        }
    }

    let code = region.code();
    println!(
        "{code} Android versions — {inserted} imported, {} already present. \
         The worker archives bundles asynchronously. Check isReady at /api/v1/version?region={code}",
        total - inserted
    );
    if !settings.ak.regions.contains(&region) {
        eprintln!(
            "{code} is absent from ak.regions in this config. Downloads wait until the worker includes {code}."
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_rejects_paths_and_ambiguous_rows_before_import() {
        for row in ["JP/v2,2", "../v2,2", "latest,2", "v2", "v2,", "v2,2,JP"] {
            let error = parse_versions(&format!("v1,1\n{row}")).unwrap_err();
            assert!(error.to_string().contains("line 2"), "{row}");
        }
    }
}
