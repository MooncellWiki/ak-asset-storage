use crate::support::{self, TestEnv};
use ak_asset_storage::database::row::AssetMappingStatus;
use std::time::Duration;

const RES_VERSION: &str = "26-05-27-13-32-37_d44f28";

#[tokio::test]
#[ignore = "e2e: requires PostgreSQL, RustFS, rc and plocate; see e2e/README.md"]
async fn import_manifest_command_imports_asset_mappings() {
    let env = TestEnv::bootstrap_worker().await;
    let version_id = env
        .create_version_for_manifest_test(RES_VERSION, false)
        .await;
    env.copy_manifest_fixture(RES_VERSION);

    env.run_import_manifest(RES_VERSION).await;

    let database = support::connect_database().await;
    support::wait_for_asset_mapping_status(
        &database,
        RES_VERSION,
        AssetMappingStatus::Ready,
        Duration::from_secs(5),
    )
    .await
    .unwrap();

    // The worker can archive a version after its mappings are imported.
    let mut worker = support::spawn_worker(env.config_path(), None, 1);
    support::wait_for_ready_version(&database, Duration::from_mins(1))
        .await
        .unwrap();
    worker.kill().await.unwrap();

    support::assert_manifest_fixture_imported(&database, version_id).await;

    env.shutdown().await;
}
