use crate::support::{self, TestEnv};
use ak_asset_storage::{
    config::{AkApiConfig, AppSettings, Region},
    database::{
        Database,
        row::{AssetMappingStatus, VersionRow},
    },
    external::{ak_api::AkApi, notification::NotificationClient, s3::S3Storage},
    service::asset_download::{AndroidArchive, AssetDownloadService},
};
use md5::{Digest, Md5};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tokio::{net::TcpListener, task::JoinHandle};
use tower_http::services::ServeDir;
use zip::{ZipWriter, write::SimpleFileOptions};

fn ab_info(name: &str, bytes: &[u8]) -> Value {
    json!({
        "name": name,
        "hash": "same-game-hash",
        "md5": hex::encode(Md5::digest(bytes)),
        "abSize": bytes.len(),
        "totalSize": bytes.len(),
    })
}

async fn create_version(database: &Database, res: &str, ab_infos: Vec<Value>) -> i32 {
    database
        .create_version(VersionRow {
            region: Region::Cn,
            id: None,
            res: res.to_string(),
            client: "2.7.91".to_string(),
            is_ready: false,
            asset_mapping_status: AssetMappingStatus::Pending,
            hot_update_list: json!({ "abInfos": ab_infos }).to_string(),
        })
        .await
        .unwrap()
}

/// `short.ab` gets a short MD5, which is never reused.
fn asset_infos(assets: &[(&str, &[u8])]) -> Vec<Value> {
    assets
        .iter()
        .map(|&(name, bytes)| {
            let mut info = ab_info(name, bytes);
            if name == "short.ab" {
                info["md5"] = json!("1234");
            }
            info
        })
        .collect()
}

/// A download service whose asset CDN serves `directory`.
async fn download_service(
    env: &TestEnv,
    database: &Database,
    directory: PathBuf,
    concurrent: usize,
) -> (AssetDownloadService, JoinHandle<()>) {
    let mut settings: AppSettings =
        toml::from_str(&fs::read_to_string(env.config_path()).unwrap()).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    settings.ak.cn.asset_url = format!("http://{}", listener.local_addr().unwrap());
    let download = AssetDownloadService {
        archive: AndroidArchive::new(
            database.clone(),
            S3Storage::new(&settings.s3).unwrap(),
            concurrent,
        )
        .into(),
        ak_api: AkApi::for_region(&settings.ak, Region::Cn).unwrap(),
        notification: NotificationClient::Empty,
    };
    let cdn_task = tokio::spawn(async move {
        axum::serve(
            listener,
            axum::Router::new().fallback_service(ServeDir::new(directory)),
        )
        .await
        .unwrap();
    });
    (download, cdn_task)
}

fn write_asset(directory: &Path, name: &str, bytes: &[u8]) {
    let path = directory.join(name).with_extension("dat");
    let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
    zip.start_file(name, SimpleFileOptions::default()).unwrap();
    zip.write_all(bytes).unwrap();
    zip.finish().unwrap();
}

async fn bundle_file_ids(database: &Database, version_id: i32) -> HashMap<String, i32> {
    database
        .query_bundles_by_version_id(version_id)
        .await
        .unwrap()
        .into_iter()
        .map(|bundle| (bundle.path, bundle.file_id))
        .collect()
}

#[tokio::test]
#[ignore = "e2e: requires PostgreSQL, RustFS, rc and plocate; see e2e/README.md"]
async fn reuses_unchanged_bundle_before_download_and_retries_missing_assets() {
    let env = TestEnv::bootstrap_worker().await;
    let database = support::connect_database().await;

    let old_assets: &[(&str, &[u8])] = &[
        ("unchanged.ab", b"unchanged"),
        ("changed.ab", b"before"),
        ("short.ab", b"short0"),
        ("deleted.ab", b"old only"),
    ];
    let new_assets: &[(&str, &[u8])] = &[
        ("unchanged.ab", b"unchanged"),
        ("changed.ab", b"after!"),
        ("short.ab", b"short1"),
        ("new.ab", b"new only"),
    ];
    // A shared timestamp exercises ordering by the full resource name.
    let old_res = "26-05-20-12-59-09-ffaabb";
    let new_res = "26-05-20-12-59-09_001122";
    let new_id = create_version(&database, new_res, asset_infos(new_assets)).await;
    let old_id = create_version(&database, old_res, asset_infos(old_assets)).await;
    assert!(old_id > new_id);

    let cdn = env.runtime_dir().join("cdn");
    let old_dir = cdn.join(old_res);
    let new_dir = cdn.join(new_res);
    fs::create_dir_all(&old_dir).unwrap();
    fs::create_dir_all(&new_dir).unwrap();
    for &(name, bytes) in old_assets {
        write_asset(&old_dir, name, bytes);
    }
    // The CDN has neither the unchanged AB nor the new one on the first try.
    for &(name, bytes) in &new_assets[1..3] {
        write_asset(&new_dir, name, bytes);
    }
    // All four paths are in flight when new.ab fails. The other three must
    // finish and save their progress before the error reaches the caller.
    let (download, cdn_task) = download_service(&env, &database, cdn, 4).await;

    assert!(download.perform_download().await.unwrap());
    let old_files = bundle_file_ids(&database, old_id).await;
    assert_eq!(old_files.len(), old_assets.len());

    assert!(download.perform_download().await.is_err());
    let partial = bundle_file_ids(&database, new_id).await;
    assert_eq!(
        partial.get("unchanged.ab"),
        old_files.get("unchanged.ab"),
        "the unchanged AB must reuse its file_id even without a new CDN object"
    );
    assert_ne!(partial["changed.ab"], old_files["changed.ab"]);
    assert_ne!(partial["short.ab"], old_files["short.ab"]);
    assert_eq!(partial.len(), 3);
    assert!(
        !database
            .get_version_by_id(new_id)
            .await
            .unwrap()
            .unwrap()
            .is_ready
    );

    // Make any re-download of the completed entries fail during the retry.
    fs::remove_file(new_dir.join("changed.dat")).unwrap();
    fs::remove_file(new_dir.join("short.dat")).unwrap();
    write_asset(&new_dir, "new.ab", b"new only");
    assert!(download.perform_download().await.unwrap());
    assert!(!download.perform_download().await.unwrap());

    let mut new_files = bundle_file_ids(&database, new_id).await;
    assert!(new_files.remove("new.ab").is_some());
    assert_eq!(new_files, partial);
    assert_eq!(bundle_file_ids(&database, old_id).await, old_files);
    env.assert_s3_state().await;
    cdn_task.abort();
    env.shutdown().await;
}

#[tokio::test]
#[ignore = "e2e: requires PostgreSQL, RustFS, rc and plocate; see e2e/README.md"]
async fn rejects_downloads_that_do_not_match_the_manifest() {
    let env = TestEnv::bootstrap_worker().await;
    let database = support::connect_database().await;

    // An IGNORE_MD5 entry carries a short signature and is checked by size.
    let mut anon = ab_info("anon.ab", b"anon");
    anon["md5"] = json!("155c");
    anon["meta"] = json!(1);
    let version_id =
        create_version(&database, "verify", vec![ab_info("full.ab", b"full"), anon]).await;

    let cdn = env.runtime_dir().join("cdn");
    let dir = cdn.join("verify");
    fs::create_dir_all(&dir).unwrap();
    write_asset(&dir, "full.ab", b"fulL");
    write_asset(&dir, "anon.ab", b"anon!");
    let (download, cdn_task) = download_service(&env, &database, cdn, 1).await;

    let error = download.perform_download().await.unwrap_err();
    assert!(format!("{error:?}").contains("full.ab"), "{error:?}");
    assert!(bundle_file_ids(&database, version_id).await.is_empty());

    write_asset(&dir, "full.ab", b"full");
    let error = download.perform_download().await.unwrap_err();
    assert!(format!("{error:?}").contains("anon.ab"), "{error:?}");
    let partial = bundle_file_ids(&database, version_id).await;
    assert_eq!(partial.keys().collect::<Vec<_>>(), ["full.ab"]);
    assert!(
        !database
            .get_version_by_id(version_id)
            .await
            .unwrap()
            .unwrap()
            .is_ready
    );

    write_asset(&dir, "anon.ab", b"anon");
    assert!(download.perform_download().await.unwrap());
    assert!(!download.perform_download().await.unwrap());
    assert_eq!(bundle_file_ids(&database, version_id).await.len(), 2);
    env.assert_s3_state().await;
    cdn_task.abort();
    env.shutdown().await;
}

#[tokio::test]
#[ignore = "e2e: requires PostgreSQL, RustFS, rc and plocate; see e2e/README.md"]
async fn android_regions_archive_all_bundles_and_extract_only_subsequent_versions() {
    use ak_asset_storage::config::Region::{Cn, En, Jp, Kr, Tw};
    use std::time::Duration;
    const FIRST: &str = "26-05-27-13-32-37_d44f28"; // Also the CN fixture's current version.
    const NEXT: &str = "26-05-28-13-32-37-12345678";
    let env = TestEnv::bootstrap_worker_with_kubernetes().await;
    let db = support::connect_database().await;
    let cdn = env.runtime_dir().join("android");
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let mut settings: AppSettings =
        toml::from_str(&fs::read_to_string(env.config_path()).unwrap()).unwrap();
    assert!(settings.launcher.is_none());
    let advertise = |region: &str, res: &str, client: &str| {
        fs::write(
            cdn.join(region).join("version"),
            json!({
                "resVersion": res, "clientVersion": client
            })
            .to_string(),
        )
        .unwrap();
    };
    settings.ak.regions = vec![Cn, Tw, Kr, Jp, En];
    for region in [Tw, Kr, Jp, En] {
        let code = region.code();
        settings.ak.endpoints.insert(
            region,
            AkApiConfig {
                conf_url: format!("{base}/{code}"),
                asset_url: format!("{base}/{code}/assets"),
            },
        );
        let dir = cdn.join(code).join("assets").join(FIRST);
        fs::create_dir_all(&dir).unwrap();
        let list = json!({
            "versionId": FIRST,
            "abInfos": [
                ab_info("arts/icon#1.ab", code.as_bytes()),
                ab_info("anon/shared.bin", b"shared"),
                ab_info("manifest.idx", b"index")
            ]
        });
        fs::write(dir.join("hot_update_list.json"), list.to_string()).unwrap();
        write_asset(&dir, "arts_icon__1.ab", code.as_bytes());
        write_asset(&dir, "anon_shared.bin", b"shared");
        write_asset(&dir, "manifest.idx", b"index");
        advertise(code, FIRST, &format!("client-{code}"));
    }
    fs::write(env.config_path(), toml::to_string(&settings).unwrap()).unwrap();
    let router = axum::Router::new().fallback_service(ServeDir::new(&cdn));
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let start =
        || support::spawn_worker_with_concurrency(env.config_path(), env.kubeconfig(), 1, 5);
    let mut worker = start();

    let wait_ready = |count: i64| {
        let db = &db;
        support::wait_for(
            Duration::from_secs(30),
            Duration::from_millis(100),
            move || async move {
                sqlx::query_scalar!("SELECT count(*) FROM versions WHERE is_ready")
                    .fetch_one(db.pool())
                    .await
                    .unwrap()
                    == Some(count)
            },
        )
    };
    wait_ready(5).await.unwrap();
    assert_eq!(env.created_job_count(), 0);
    assert_eq!(
        sqlx::query_scalar!("SELECT count(*) FROM torappu_jobs")
            .fetch_one(db.pool())
            .await
            .unwrap(),
        Some(0)
    );
    assert_eq!(db.query_versions().await.unwrap().len(), 1);
    let mut icons = std::collections::HashSet::new();
    let mut shared = std::collections::HashSet::new();
    for region in [Tw, Kr, Jp, En] {
        let versions = db.query_region_versions(region).await.unwrap();
        assert_eq!(versions.len(), 1);
        let files = bundle_file_ids(&db, versions[0].id).await;
        assert_eq!(files.len(), 3);
        icons.insert(files["arts/icon#1.ab"]);
        shared.insert(files["anon/shared.bin"]);
    }
    assert_eq!(icons.len(), 4);
    assert_eq!(shared.len(), 1);

    // TW's CDN still serves the old list and EN has a client-only bump.
    // Neither should publish a version or block the valid JP update.
    let stale = cdn.join("TW/assets").join(NEXT);
    fs::create_dir_all(&stale).unwrap();
    fs::copy(
        cdn.join("TW/assets")
            .join(FIRST)
            .join("hot_update_list.json"),
        stale.join("hot_update_list.json"),
    )
    .unwrap();
    advertise("TW", NEXT, "37.7.41");
    advertise("EN", FIRST, "38.7.61");

    // Torappu must start before a missing new CDN object
    // becomes available. The unchanged bundle has no object in this release.
    let dir = cdn.join("JP/assets").join(NEXT);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("hot_update_list.json"),
        json!({
            "versionId": NEXT, "abInfos": [
                ab_info("anon/shared.bin", b"shared"),
                ab_info("arts/new.ab", b"new")
            ]
        })
        .to_string(),
    )
    .unwrap();
    advertise("JP", NEXT, "38.7.61");
    let job = env
        .wait_for_created_job(Duration::from_secs(20))
        .await
        .unwrap();
    assert_eq!(
        job.args,
        [
            "38.7.61",
            NEXT,
            "--region",
            "JP",
            "-c",
            "client-JP",
            "-r",
            FIRST
        ]
    );
    let jp = db.query_region_versions(Jp).await.unwrap();
    assert_eq!(jp.len(), 2);
    assert!(!jp[1].is_ready);
    assert_eq!(db.query_region_versions(Tw).await.unwrap().len(), 1);
    assert_eq!(db.query_region_versions(En).await.unwrap().len(), 1);
    worker.kill().await.unwrap();

    // Restart after the failed download. No further hot update is needed.
    write_asset(&dir, "arts_new.ab", b"new");
    let mut worker = start();
    wait_ready(6).await.unwrap();
    worker.kill().await.unwrap();
    let files = bundle_file_ids(&db, jp[1].id).await;
    assert_eq!(files.len(), 2);
    assert!(shared.contains(&files["anon/shared.bin"]));
    assert!(files.contains_key("arts/new.ab"));
    assert_eq!(env.created_job_count(), 1);
    env.assert_s3_state().await;
    server.abort();
    env.shutdown().await;
}

#[tokio::test]
#[ignore = "e2e: requires PostgreSQL, RustFS, rc and plocate; see e2e/README.md"]
async fn cli_region_scopes_backfill_manifest_and_worker_to_jp() {
    use std::time::Duration;
    const OLD: &str = "26-05-20-12-59-09_e8f456";
    const CURRENT: &str = "26-05-27-13-32-37_d44f28";
    const NEXT: &str = "26-05-28-13-32-37-12345678";
    let env = TestEnv::bootstrap_worker_with_kubernetes().await;
    let db = support::connect_database().await;
    let cn_id = env.create_version_for_manifest_test(CURRENT, false).await;

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let mut settings: AppSettings =
        toml::from_str(&fs::read_to_string(env.config_path()).unwrap()).unwrap();
    assert_eq!(settings.ak.regions, [Region::Cn]);
    settings.ak.endpoints.insert(
        Region::Jp,
        AkApiConfig {
            conf_url: base.clone(),
            asset_url: base,
        },
    );
    fs::write(env.config_path(), toml::to_string(&settings).unwrap()).unwrap();
    let cdn = env.runtime_dir().join("jp");
    for res in [OLD, CURRENT, NEXT] {
        let dir = cdn.join(res);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("hot_update_list.json"),
            json!({
                "versionId": res, "abInfos": [ab_info("jp.ab", res.as_bytes())]
            })
            .to_string(),
        )
        .unwrap();
        if res != CURRENT {
            write_asset(&dir, "jp.ab", res.as_bytes());
        }
    }
    fs::write(
        cdn.join("version"),
        json!({"resVersion":NEXT, "clientVersion":"3.0.0"}).to_string(),
    )
    .unwrap();
    let router = axum::Router::new().fallback_service(ServeDir::new(&cdn));
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let command = |name: &str| {
        let mut cmd = support::build_binary_command();
        cmd.args([name, "--region", "jp", "-c"])
            .arg(env.config_path());
        cmd
    };

    // A missing list fails the import but leaves earlier rows committed.
    let csv = env.runtime_dir().join("jp.csv");
    fs::write(&csv, format!("{OLD},1.0.0\r\nmissing,2.0.0\r\n")).unwrap();
    let seed = || {
        let mut cmd = command("seed");
        cmd.arg("--csv-path").arg(&csv);
        cmd
    };
    let failed = seed().output().await.unwrap();
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("404 Not Found"));
    assert_eq!(db.query_region_versions(Region::Jp).await.unwrap().len(), 1);

    // JP is disabled and CURRENT has no AB on the CDN. Neither condition
    // prevents importing the lists or makes seed start a download.
    fs::write(&csv, format!("{OLD},1.0.0\r\n{CURRENT},2.0.0\r\n")).unwrap();
    let imported = seed().output().await.unwrap();
    assert!(imported.status.success());
    let summary = String::from_utf8_lossy(&imported.stdout);
    assert!(summary.contains("1 imported, 1 already present"));
    assert!(summary.contains("/api/v1/version?region=JP"));
    assert!(String::from_utf8_lossy(&imported.stderr).contains("ak.regions"));
    let versions = db.query_region_versions(Region::Jp).await.unwrap();
    assert_eq!(versions.len(), 2);
    assert!(versions.iter().all(|v| !v.is_ready));
    assert!(bundle_file_ids(&db, versions[0].id).await.is_empty());
    assert_eq!(
        sqlx::query_scalar!("SELECT count(*) FROM torappu_jobs")
            .fetch_one(db.pool())
            .await
            .unwrap(),
        Some(0)
    );
    // The override must reach Android polling, downloads and the Torappu
    // queue. Only the new online version should trigger extraction.
    write_asset(&cdn.join(CURRENT), "jp.ab", CURRENT.as_bytes());
    let mut worker = command("worker")
        .env("KUBECONFIG", env.kubeconfig().unwrap())
        .spawn()
        .unwrap();
    let job = env
        .wait_for_created_job(Duration::from_secs(20))
        .await
        .unwrap();
    assert_eq!(
        job.args,
        [
            "3.0.0", NEXT, "--region", "JP", "-c", "2.0.0", "-r", CURRENT
        ]
    );
    support::wait_for(
        Duration::from_secs(20),
        Duration::from_millis(100),
        || async {
            let jp = db.query_region_versions(Region::Jp).await.unwrap();
            jp.len() == 3 && jp.iter().all(|v| v.is_ready)
        },
    )
    .await
    .unwrap();
    worker.kill().await.unwrap();
    assert_eq!(env.created_job_count(), 1);
    let jp_id = versions[1].id;
    assert!(db.get_version_by_id(jp_id).await.unwrap().unwrap().is_ready);
    assert!(bundle_file_ids(&db, jp_id).await.contains_key("jp.ab"));
    env.assert_s3_state().await;

    // The CN row has the same resVersion. Only the regional manifest exists.
    let dir = env.runtime_dir().join("asset/gamedata/JP").join(CURRENT);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("resource_manifest_idx.json"),
        json!({
            "bundles": [{"name": "jp.ab"}],
            "assetToBundleList": [{"assetName": "arts/jp", "bundleIndex": 0}]
        })
        .to_string(),
    )
    .unwrap();
    assert!(
        command("import-manifest")
            .args(["--res-version", CURRENT])
            .status()
            .await
            .unwrap()
            .success()
    );
    let mapping = db
        .get_asset_mapping_detail(jp_id, "arts/jp")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(mapping.bundle_path, "jp.ab");
    assert!(mapping.bundle_size.is_some());

    let cn = db.get_version_by_id(cn_id).await.unwrap().unwrap();
    assert!(!cn.is_ready);
    assert_eq!(cn.asset_mapping_status, AssetMappingStatus::Pending);
    server.abort();
    env.shutdown().await;
}
