use ak_asset_storage::{
    config::{DatabaseConfig, LauncherConfig},
    database::{
        Database,
        launcher::{LauncherEntry, LauncherFile},
    },
    external::launcher::{decrypt_manifest, file_url, parse_latest, parse_manifest},
};
use md5::{Digest, Md5};
use sqlx::PgPool;

const OLD: &str = include_str!("fixtures/launcher/old.jsonl");
const NEW: &str = include_str!("fixtures/launcher/new.jsonl");

#[tokio::test]
#[ignore = "reads the public official-launcher API and encrypted manifest only"]
async fn validates_live_official_manifest() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let client =
        ak_asset_storage::external::launcher::LauncherClient::new(&LauncherConfig::default())
            .unwrap();
    let publication = client.latest().await.unwrap();
    let (_, entries) = client.manifest(&publication).await.unwrap();
    assert!(entries.len() > 1000);
    for extension in ["dll", "exe"] {
        assert!(entries.iter().any(|entry| {
            std::path::Path::new(&entry.path)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        }));
    }
    println!(
        "package={} game={} files={} bytes={}",
        publication.package_version,
        publication.game_version,
        entries.len(),
        entries.iter().map(|e| e.size).sum::<i64>()
    );
}

#[test]
fn launcher_protocol_and_ciphertext_validation() {
    let publication =
        parse_latest(serde_json::from_str(include_str!("fixtures/launcher/latest.json")).unwrap())
            .unwrap();
    assert_eq!(publication.package_version, "79.0.0");
    assert_eq!(publication.game_version, "2.7.91");
    let config = LauncherConfig::default();
    // Generated independently with OpenSSL AES-256-CBC, with PKCS7 padding.
    let encrypted = include_bytes!("fixtures/launcher/game_files");
    let md5 = hex::encode(Md5::digest(encrypted));
    assert_eq!(
        decrypt_manifest(encrypted, &md5, &config.aes_key, &config.aes_iv).unwrap(),
        parse_manifest(OLD).unwrap()
    );
    assert!(decrypt_manifest(encrypted, &"0".repeat(32), &config.aes_key, &config.aes_iv).is_err());
    let mut truncated = encrypted.to_vec();
    truncated.pop();
    assert!(
        decrypt_manifest(
            &truncated,
            &hex::encode(Md5::digest(&truncated)),
            &config.aes_key,
            &config.aes_iv
        )
        .is_err()
    );
    assert!(parse_latest(serde_json::json!({"proxy_rsps": []})).is_err());
}

#[test]
fn rejects_invalid_manifests_and_preserves_literal_paths() {
    assert!(parse_manifest("").is_err());
    assert!(parse_manifest(&format!("{OLD}{OLD}")).is_err());
    for path in [
        "../escape",
        "/absolute",
        "bad/../file",
        "bad\\file",
        "bad//file",
    ] {
        let line = serde_json::json!({"path": path, "md5": "0".repeat(32), "size": 1}).to_string();
        assert!(parse_manifest(&line).is_err(), "{path}");
    }
    let url = file_url("https://example.com/files/", "目录/a #%.dll").unwrap();
    assert_eq!(
        url.as_str(),
        "https://example.com/files/%E7%9B%AE%E5%BD%95/a%20%23%25.dll"
    );
    assert!(parse_manifest(r#"{"path":"x","md5":"invalid","size":1}"#).is_err());
    assert!(
        parse_manifest(&serde_json::json!({"path":"x","md5":"0".repeat(32),"size":-1}).to_string())
            .is_err()
    );
}

async fn database(pool: &PgPool) -> Database {
    let mut url = reqwest::Url::parse(
        &std::env::var("DATABASE_URL").expect("DATABASE_URL for launcher database tests"),
    )
    .unwrap();
    url.set_path(pool.connect_options().get_database().unwrap());
    Database::connect(&DatabaseConfig {
        uri: url.to_string(),
        max_connections: Some(10),
        connection_timeout_seconds: Some(5),
    })
    .await
    .unwrap()
}

async fn listed_file(database: &Database, release: i64, path: &str) -> LauncherFile {
    database
        .launcher_files(release, "", path, 100)
        .await
        .unwrap()
        .into_iter()
        .find(|file| file.path == path)
        .unwrap()
}

async fn import(database: &Database, version: &str, manifest: &str) -> i64 {
    database
        .import_launcher_release(
            version,
            "2.7.91",
            "https://example.com/files",
            &hex::encode(Md5::digest(manifest)),
            manifest.as_bytes(),
            &parse_manifest(manifest).unwrap(),
        )
        .await
        .unwrap()
}

#[sqlx::test]
async fn regional_publications_share_content_but_keep_their_own_manifests(pool: PgPool) {
    use ak_asset_storage::{
        config::LauncherRegion::{En, Jp, Kr},
        database::launcher::LauncherImport,
        external::launcher::yostar,
    };
    let db = database(&pool).await;
    let raw = br#"{"source":"/game","file":[{"path":"//file","hash":"11051210869376104954","size":"9"}]}"#;
    let (_, entries) = yostar::parse_manifest(raw).unwrap();
    let digest = hex::encode(Md5::digest(raw));
    let mut ids = Vec::new();
    for region in [En, Jp, Kr] {
        let release = LauncherImport {
            region,
            package_version: "43.0.0",
            game_version: "43.0.0",
            file_path: "https://primary.example/game",
            backup_file_path: Some("https://backup.example/game"),
            manifest_md5: &digest,
            raw_manifest: raw,
            entries: &entries,
        };
        let id = db.import_regional_release(&release).await.unwrap();
        assert_eq!(db.import_regional_release(&release).await.unwrap(), id);
        assert_eq!(
            db.launcher_manifest_download(id).await.unwrap().unwrap(),
            (region.code().to_string(), raw.to_vec())
        );
        let page = db
            .list_regional_releases(Some(region), None, true, 1)
            .await
            .unwrap();
        assert_eq!(page[0].id, id);
        assert!(
            db.list_regional_releases(Some(region), Some(id), false, 1)
                .await
                .unwrap()
                .is_empty()
        );
        ids.push(id);
    }
    assert!(!db.launcher_release_exists("43.0.0", &digest).await.unwrap());
    assert_eq!(
        db.list_launcher_releases(None, false, 10)
            .await
            .unwrap()
            .len(),
        3
    );
    let job = db.claim_launcher_blob(60).await.unwrap().unwrap();
    let sources = job.sources().await.unwrap();
    assert_eq!(sources.len(), 2);
    assert_eq!(sources[0].file_path, "https://primary.example/game");
    assert_eq!(sources[1].file_path, "https://backup.example/game");
    assert!(db.claim_launcher_blob(60).await.unwrap().is_none());
    job.complete(&sha256::digest("123456789")).await.unwrap();
    db.refresh_launcher_ready().await.unwrap();
    for id in &ids {
        assert!(
            db.get_launcher_release(*id)
                .await
                .unwrap()
                .unwrap()
                .ready_at
                .is_some()
        );
        let file = listed_file(&db, *id, "file").await;
        assert_eq!(file.md5, None);
        assert_eq!(file.crc64.as_deref(), Some("11051210869376104954"));
    }
    let diff = db.launcher_diff_files(ids[0], ids[1]).await.unwrap();
    assert_eq!(diff[0].change, "unchanged");
    assert_eq!(diff[0].old_crc64.as_deref(), Some("11051210869376104954"));
    assert_eq!(diff[0].old_crc64, diff[0].new_crc64);
    assert_eq!(diff[0].old_md5, None);

    let cn = import(
        &db,
        "43.0.0",
        r#"{"path":"file","size":9,"md5":"25f9e794323b453885f5181f1b624d0b"}"#,
    )
    .await;
    // Only one side is archived: MD5 and CRC64 of equal bytes never match.
    for (from, to) in [(cn, ids[0]), (ids[0], cn)] {
        let page = db.launcher_diff(from, to, "", 10).await.unwrap();
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].change, "unknown");
        let files = db.launcher_diff_files(from, to).await.unwrap();
        assert_eq!(files[0].change, "unknown");
    }
    let cn_job = db.claim_launcher_blob(60).await.unwrap().unwrap();
    cn_job.complete(&sha256::digest("123456789")).await.unwrap();
    assert!(
        db.launcher_diff(cn, ids[0], "", 10)
            .await
            .unwrap()
            .is_empty()
    );
    let files = db.launcher_diff_files(cn, ids[0]).await.unwrap();
    assert_eq!(files[0].change, "unchanged");
    assert!(files[0].old_md5.is_some() && files[0].new_crc64.is_some());

    // A different size is a change whatever the checksums are.
    let resized = import(
        &db,
        "44.0.0",
        r#"{"path":"file","size":8,"md5":"25d55ad283aa400af464c76d713c07ad"}"#,
    )
    .await;
    let files = db.launcher_diff_files(resized, ids[0]).await.unwrap();
    assert_eq!(files[0].change, "modified");
    // So is different content, once both sides are archived.
    let other = import(
        &db,
        "45.0.0",
        r#"{"path":"file","size":9,"md5":"6ebe76c9fb411be97b3b0d48b791a7c9"}"#,
    )
    .await;
    while let Some(job) = db.claim_launcher_blob(60).await.unwrap() {
        job.complete(&sha256::digest("987654321")).await.unwrap();
    }
    let files = db.launcher_diff_files(other, ids[0]).await.unwrap();
    assert_eq!(files[0].change, "modified");
}

#[sqlx::test]
async fn a_known_release_follows_its_cdn_and_retries_failed_files(pool: PgPool) {
    use ak_asset_storage::{config::LauncherRegion::Jp, database::launcher::LauncherImport};
    let db = database(&pool).await;
    let entry = |path: &str, crc: &str| LauncherEntry {
        path: path.into(),
        checksum: format!("crc64:{crc}"),
        size: 9,
    };
    let entries = [entry("archived", "1"), entry("failed", "2")];
    let release = LauncherImport {
        region: Jp,
        package_version: "43.0.0",
        game_version: "43.0.0",
        file_path: "https://old.example/game",
        backup_file_path: None,
        manifest_md5: &"a".repeat(32),
        raw_manifest: b"manifest",
        entries: &entries,
    };
    let id = db.import_regional_release(&release).await.unwrap();
    while let Some(job) = db.claim_launcher_blob(60).await.unwrap() {
        if job.checksum == entries[0].checksum {
            job.complete(&"b".repeat(64)).await.unwrap();
        } else {
            job.fail("CDN gone", 3600, 0).await.unwrap();
        }
    }
    let state = async || {
        let file = listed_file(&db, id, "failed").await;
        (file.attempts, file.retries_exhausted)
    };

    // The same addresses change nothing, so every poll cannot reset retries.
    assert!(!db.update_launcher_sources(&release).await.unwrap());
    assert_eq!(state().await, (1, true));

    let moved = LauncherImport {
        file_path: "https://new.example/game",
        backup_file_path: Some("https://backup.example/game"),
        ..release
    };
    assert!(db.update_launcher_sources(&moved).await.unwrap());
    assert_eq!(state().await, (0, false));
    let archived = listed_file(&db, id, "archived").await;
    assert_eq!(archived.sha256.as_deref(), Some("b".repeat(64).as_str()));
    let job = db.claim_launcher_blob(60).await.unwrap().unwrap();
    let sources: Vec<_> = job
        .sources()
        .await
        .unwrap()
        .into_iter()
        .map(|source| source.file_path)
        .collect();
    assert_eq!(
        sources,
        ["https://new.example/game", "https://backup.example/game"]
    );
    assert!(db.claim_launcher_blob(60).await.unwrap().is_none());

    // A backup missing from one response keeps the known one.
    let without_backup = LauncherImport {
        backup_file_path: None,
        ..moved
    };
    assert!(!db.update_launcher_sources(&without_backup).await.unwrap());
    assert_eq!(job.sources().await.unwrap().len(), 2);
}

#[sqlx::test]
async fn pending_releases_are_filtered_before_pagination(pool: PgPool) {
    let db = database(&pool).await;
    let ready = import(&db, "3.0.0", OLD.lines().next().unwrap()).await;
    let job = db.claim_launcher_blob(60).await.unwrap().unwrap();
    job.complete(&"a".repeat(64)).await.unwrap();
    let newer = import(&db, "2.0.0", NEW).await;
    let older = import(&db, "1.0.0", OLD).await;

    assert_eq!(
        db.list_launcher_releases(None, false, 1).await.unwrap()[0].id,
        ready
    );
    for (before, expected) in [(None, newer), (Some(newer), older)] {
        let page = db.list_launcher_releases(before, true, 1).await.unwrap();
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].id, expected);
        assert!(page[0].ready_at.is_none());
    }
    assert!(
        db.list_launcher_releases(Some(older), true, 1)
            .await
            .unwrap()
            .is_empty()
    );
}

#[sqlx::test]
async fn publications_diffs_reuse_and_interrupted_claims(pool: PgPool) {
    let db = database(&pool).await;
    let old = import(&db, "78.0.0", OLD).await;
    assert_eq!(import(&db, "78.0.0", OLD).await, old);
    let new = import(&db, "79.0.0", NEW).await;
    let reissue = import(&db, "79.0.0", OLD).await;
    assert_ne!(reissue, new);
    assert_eq!(
        db.list_launcher_releases(None, false, 100)
            .await
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        db.list_launcher_releases(None, false, 100).await.unwrap()[0].id,
        reissue
    );
    let changes = db.launcher_diff(old, new, "", 100).await.unwrap();
    assert_eq!(
        changes
            .iter()
            .map(|c| (c.path.as_str(), c.change.as_str()))
            .collect::<Vec<_>>(),
        [
            ("added.exe", "added"),
            ("changed.ab", "modified"),
            ("new-name.dll", "added"),
            ("old-name.dll", "deleted"),
            ("removed.exe", "deleted"),
        ]
    );
    let first_page = db.launcher_diff(old, new, "", 2).await.unwrap();
    assert_eq!(
        db.launcher_diff(old, new, &first_page.last().unwrap().path, 100)
            .await
            .unwrap()
            .len(),
        3
    );
    let files = db.launcher_diff_files(old, new).await.unwrap();
    assert_eq!(files.len(), changes.len() + 1);
    let unchanged = files.last().unwrap();
    assert_eq!(unchanged.path, "unchanged.ab");
    assert_eq!(unchanged.change, "unchanged");
    assert_eq!(unchanged.old_md5, unchanged.new_md5);
    assert_eq!(unchanged.old_size, unchanged.new_size);
    assert!(
        db.get_launcher_release(new)
            .await
            .unwrap()
            .unwrap()
            .ready_at
            .is_none()
    );
    // Historical imports list by package version, not by insertion order.
    let backfilled = import(&db, "9.1.0", OLD.lines().next().unwrap()).await;
    let listed = db.list_launcher_releases(None, false, 100).await.unwrap();
    assert_eq!(
        listed.iter().map(|r| r.id).collect::<Vec<_>>(),
        [reissue, new, old, backfilled]
    );
    let page = db
        .list_launcher_releases(Some(new), false, 100)
        .await
        .unwrap();
    assert_eq!(
        page.iter().map(|r| r.id).collect::<Vec<_>>(),
        [old, backfilled]
    );
    assert!(db.launcher_release_id_exists(old).await.unwrap());
    assert!(!db.launcher_release_id_exists(i64::MAX).await.unwrap());
    // A claim is a lease, not an open transaction: parallel claims receive
    // different blobs, and an interrupted one is reusable once it expires.
    let interrupted = db.claim_launcher_blob(1).await.unwrap().unwrap();
    let parallel = db.claim_launcher_blob(60).await.unwrap().unwrap();
    assert_ne!(parallel.checksum, interrupted.checksum);
    let mut renewed = db.claim_launcher_blob(60).await.unwrap().unwrap();
    renewed.renew(1).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let mut reclaimed = Vec::new();
    while let Some(job) = db.claim_launcher_blob(60).await.unwrap() {
        reclaimed.push(job.checksum.clone());
        job.complete(&"a".repeat(64)).await.unwrap();
    }
    assert!(reclaimed.contains(&interrupted.checksum) && reclaimed.contains(&renewed.checksum));
    assert!(!reclaimed.contains(&parallel.checksum));
    let mut count = reclaimed.len();
    parallel.complete(&"a".repeat(64)).await.unwrap();
    count += 1;
    while let Some(job) = db.claim_launcher_blob(60).await.unwrap() {
        job.complete(&"a".repeat(64)).await.unwrap();
        count += 1;
    }
    assert_eq!(
        count, 6,
        "unchanged and renamed content have one blob across all releases"
    );
    db.refresh_launcher_ready().await.unwrap();
    for id in [old, new, reissue, backfilled] {
        let release = db.get_launcher_release(id).await.unwrap().unwrap();
        assert!(release.ready_at.is_some());
        assert_eq!(release.total_files, release.archived_files);
        assert_eq!(release.total_bytes, release.archived_bytes);
    }
    assert_eq!(
        listed_file(&db, old, "old-name.dll").await.md5,
        listed_file(&db, new, "new-name.dll").await.md5
    );
    assert_eq!(
        db.launcher_manifest(old).await.unwrap().unwrap(),
        OLD.as_bytes()
    );
    // A failed transaction cannot expose a partial manifest or orphan release.
    let mut duplicate: Vec<LauncherEntry> = parse_manifest(OLD).unwrap();
    duplicate.push(duplicate[0].clone());
    let md5 = "b".repeat(32);
    assert!(
        db.import_launcher_release(
            "broken",
            "game",
            "https://example.com",
            &md5,
            b"ciphertext",
            &duplicate
        )
        .await
        .is_err()
    );
    assert!(!db.launcher_release_exists("broken", &md5).await.unwrap());
}

#[sqlx::test]
async fn retries_back_off_from_each_failure_up_to_the_limit(pool: PgPool) {
    let db = database(&pool).await;
    let entry = parse_manifest(OLD).unwrap().remove(0);
    let manifest = serde_json::to_string(&entry).unwrap();
    let release = import(&db, "79.0.0", &manifest).await;
    let job = db.claim_launcher_blob(60).await.unwrap().unwrap();

    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    job.fail("slow download failed", 1, 2).await.unwrap();
    assert!(
        db.claim_launcher_blob(60).await.unwrap().is_none(),
        "the retry interval starts at failure, not when the blob was claimed"
    );
    let file = listed_file(&db, release, &entry.path).await;
    assert_eq!(file.attempts, 1);
    assert_eq!(file.last_error.as_deref(), Some("Archive attempt failed"));
    assert!(file.sha256.is_none());
    assert!(!file.retries_exhausted);

    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let retry = db.claim_launcher_blob(60).await.unwrap().unwrap();
    assert_eq!(retry.checksum, entry.checksum);
    // Each further failure doubles the delay.
    retry.fail("still failing", 1, 2).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert!(db.claim_launcher_blob(60).await.unwrap().is_none());
    tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
    let last = db.claim_launcher_blob(60).await.unwrap().unwrap();

    // After the last retry fails, the content waits for a new source.
    last.fail("still failing", 1, 2).await.unwrap();
    let file = listed_file(&db, release, &entry.path).await;
    assert_eq!(file.attempts, 3);
    assert!(file.retries_exhausted);
    assert!(db.claim_launcher_blob(60).await.unwrap().is_none());
}

#[sqlx::test]
async fn a_new_publication_retries_content_that_failed_before(pool: PgPool) {
    let db = database(&pool).await;
    let manifest = |entries: &[&LauncherEntry]| {
        entries
            .iter()
            .map(|entry| serde_json::to_string(entry).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut entries = parse_manifest(OLD).unwrap().into_iter();
    let waiting = entries.next().unwrap();
    let unlisted = entries.next().unwrap();
    let old = import(&db, "78.0.0", &manifest(&[&waiting, &unlisted])).await;
    // Every source of both blobs is gone: one has run out of retries, the
    // other backs off for an hour.
    while let Some(job) = db.claim_launcher_blob(60).await.unwrap() {
        let max_retries = if job.checksum == waiting.checksum {
            0
        } else {
            3
        };
        job.fail("source gone", 3600, max_retries).await.unwrap();
    }
    assert!(listed_file(&db, old, &waiting.path).await.retries_exhausted);
    assert!(db.claim_launcher_blob(60).await.unwrap().is_none());

    // The next publication lists one of them, under another path.
    let moved = LauncherEntry {
        path: format!("moved/{}", waiting.path),
        ..waiting.clone()
    };
    let next = import(&db, "79.0.0", &manifest(&[&moved])).await;
    let file = listed_file(&db, next, &moved.path).await;
    assert_eq!((file.attempts, file.last_error), (0, None));
    assert!(!file.retries_exhausted);
    let job = db.claim_launcher_blob(60).await.unwrap().unwrap();
    assert_eq!(
        (job.checksum.as_str(), job.size),
        (waiting.checksum.as_str(), waiting.size)
    );
    // Content the publication does not list keeps its backoff.
    assert!(db.claim_launcher_blob(60).await.unwrap().is_none());

    // A first attempt in flight has no failure to forgive: its lease holds.
    import(&db, "80.0.0", &manifest(&[&waiting])).await;
    assert!(db.claim_launcher_blob(60).await.unwrap().is_none());
    job.complete(&"a".repeat(64)).await.unwrap();
}

#[sqlx::test]
async fn a_superseded_attempt_cannot_overwrite_newer_state(pool: PgPool) {
    let db = database(&pool).await;
    let entry = parse_manifest(OLD).unwrap().remove(0);
    import(&db, "78.0.0", &serde_json::to_string(&entry).unwrap()).await;
    let first = db.claim_launcher_blob(60).await.unwrap().unwrap();
    first.fail("source gone", 0, 3).await.unwrap();

    // A retry is still trying the old sources when a new publication lists
    // the content. Its failure must not undo the reset.
    let mut stale = db.claim_launcher_blob(60).await.unwrap().unwrap();
    let moved = LauncherEntry {
        path: format!("moved/{}", entry.path),
        ..entry.clone()
    };
    let next = import(&db, "79.0.0", &serde_json::to_string(&moved).unwrap()).await;
    assert!(stale.renew(60).await.is_err());
    stale.fail("old source gone", 3600, 3).await.unwrap();
    let file = listed_file(&db, next, &moved.path).await;
    assert_eq!((file.attempts, file.last_error), (0, None));

    // Neither may an attempt whose lease expired and was claimed again.
    let mut expired = db.claim_launcher_blob(1).await.unwrap().unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let current = db.claim_launcher_blob(60).await.unwrap().unwrap();
    assert!(expired.renew(60).await.is_err());
    expired.fail("timed out", 0, 3).await.unwrap();
    assert!(db.claim_launcher_blob(60).await.unwrap().is_none());
    current.fail("source gone", 3600, 3).await.unwrap();
    let file = listed_file(&db, next, &moved.path).await;
    assert_eq!(file.attempts, 1);
    assert_eq!(file.last_error.as_deref(), Some("Archive attempt failed"));
}

mod archival {
    use super::*;
    use aes::cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
    use ak_asset_storage::{
        api::{AppState, build_router},
        config::{AppSettings, LauncherRegion, S3Config},
        external::{launcher::LauncherClient, s3::S3Storage},
        service::launcher_archive::LauncherArchiveService,
    };
    use axum::{
        Json, Router,
        extract::{Path, State},
        http::{
            StatusCode,
            header::{ACCEPT_ENCODING, CONTENT_ENCODING, ETAG},
        },
        response::{IntoResponse, Response},
        routing::{get, post, put},
    };
    use object_store::{ObjectStoreExt, aws::AmazonS3Builder};
    use sqlx::ConnectOptions;
    use std::{
        collections::HashMap,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        },
        time::Duration,
    };
    use tokio::{
        net::TcpListener,
        task::{JoinHandle, JoinSet},
    };

    struct Upstream {
        latest: Mutex<serde_json::Value>,
        files: HashMap<String, Vec<u8>>,
        requests: Mutex<HashMap<String, usize>>,
        corrupt: AtomicBool,
        stall: AtomicBool,
    }

    async fn latest(
        State(state): State<Arc<Upstream>>,
        Json(request): Json<serde_json::Value>,
    ) -> Json<serde_json::Value> {
        assert_eq!(
            request["proxy_reqs"][0]["get_latest_game_req"]["version"],
            ""
        );
        Json(state.latest.lock().unwrap().clone())
    }

    async fn file(State(state): State<Arc<Upstream>>, Path(path): Path<String>) -> Response {
        *state
            .requests
            .lock()
            .unwrap()
            .entry(path.clone())
            .or_default() += 1;
        if path == "new/changed.ab" {
            if state.stall.load(Ordering::SeqCst) {
                return std::future::pending().await;
            }
            if state.corrupt.load(Ordering::SeqCst) {
                return b"wrong".to_vec().into_response();
            }
        }
        state.files.get(&path).map_or_else(
            || StatusCode::NOT_FOUND.into_response(),
            |data| data.clone().into_response(),
        )
    }

    async fn serve(router: Router) -> (String, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        (address, task)
    }

    fn encrypt(manifest: &str) -> Vec<u8> {
        let config = LauncherConfig::default();
        cbc::Encryptor::<aes::Aes256>::new_from_slices(
            &hex::decode(config.aes_key).unwrap(),
            &hex::decode(config.aes_iv).unwrap(),
        )
        .unwrap()
        .encrypt_padded_vec::<Pkcs7>(manifest.as_bytes())
    }

    fn publication(
        base: &str,
        version: &str,
        directory: &str,
        ciphertext: &[u8],
    ) -> serde_json::Value {
        serde_json::json!({"proxy_rsps":[{"kind":"get_latest_game","get_latest_game_rsp":{
            "version":version,"client_version":"2.7.91","pkg":{"file_path":format!("{base}/{directory}"),"game_files_md5":hex::encode(Md5::digest(ciphertext))}
        }}]})
    }

    fn storage_config() -> S3Config {
        S3Config {
            endpoint: "http://127.0.0.1:31000".into(),
            bucket_name: std::env::var("LAUNCHER_TEST_BUCKET")
                .unwrap_or_else(|_| "arknights-assets".into()),
            access_key_id: "torappu".into(),
            secret_access_key: "torappu123".into(),
            with_virtual_hosted_style_request: false,
        }
    }

    /// Reads an archived blob straight from the test bucket.
    async fn stored_blob(hash: &str) -> Vec<u8> {
        let config = storage_config();
        let store = AmazonS3Builder::new()
            .with_allow_http(true)
            .with_endpoint(config.endpoint)
            .with_bucket_name(config.bucket_name)
            .with_access_key_id(config.access_key_id)
            .with_secret_access_key(config.secret_access_key)
            .build()
            .unwrap();
        let key = format!(
            "launcher/blobs/{}/{}/{}",
            &hash[..2],
            &hash[2..4],
            &hash[4..]
        );
        store
            .get(&object_store::path::Path::from(key))
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap()
            .to_vec()
    }

    #[sqlx::test]
    #[ignore = "requires development S3 on localhost:31000 (arknights-assets, torappu/torappu123)"]
    async fn archives_raw_bytes_from_available_sources_after_backfill(pool: PgPool) {
        let db = database(&pool).await;
        let bytes = b"launcher historical source fallback";
        let upstream = Arc::new(Upstream {
            latest: Mutex::new(serde_json::Value::Null),
            files: HashMap::from([
                ("current/new-name.dll".into(), bytes.to_vec()),
                ("corrupt/old-name.dll".into(), vec![0; bytes.len()]),
            ]),
            requests: Mutex::new(HashMap::new()),
            corrupt: AtomicBool::new(false),
            stall: AtomicBool::new(false),
        });
        let (base, upstream_task) = serve(
            Router::new()
                .route("/{*path}", get(file))
                .with_state(upstream.clone()),
        )
        .await;
        // Sources are tried newest package version first, whatever the import
        // order. The two expired releases reuse one URL; the only working
        // source is the oldest release, imported last under another name.
        for (version, directory, path) in [
            ("79.0.0", "corrupt", "old-name.dll"),
            ("77.0.0", "expired", "old-name.dll"),
            ("76.0.0", "expired", "old-name.dll"),
            ("75.0.0", "current", "new-name.dll"),
        ] {
            let entry = LauncherEntry {
                path: path.into(),
                checksum: hex::encode(Md5::digest(bytes)),
                size: i64::try_from(bytes.len()).unwrap(),
            };
            let ciphertext = encrypt(&serde_json::to_string(&entry).unwrap());
            db.import_launcher_release(
                version,
                "2.7.91",
                &format!("{base}/{directory}"),
                &hex::encode(Md5::digest(&ciphertext)),
                &ciphertext,
                &[entry],
            )
            .await
            .unwrap();
        }
        let service = LauncherArchiveService::new(
            &LauncherConfig::default(),
            db.clone(),
            S3Storage::new(&storage_config()).unwrap(),
        )
        .unwrap();
        service.archive_pending().await.unwrap();
        let requests = upstream.requests.lock().unwrap().clone();
        assert_eq!(requests.get("expired/old-name.dll"), Some(&1));
        assert_eq!(requests.get("corrupt/old-name.dll"), Some(&1));
        assert_eq!(requests.get("current/new-name.dll"), Some(&1));
        for release in db.list_launcher_releases(None, false, 100).await.unwrap() {
            assert!(release.ready_at.is_some());
            assert_eq!(release.archived_files, 1);
        }
        assert_eq!(stored_blob(&sha256::digest(bytes)).await, bytes);
        upstream_task.abort();
    }

    #[sqlx::test]
    async fn cn_and_tw_discover_the_same_package_independently(pool: PgPool) {
        use ak_asset_storage::config::LauncherRegion::{Cn, Tw};

        let db = database(&pool).await;
        let ciphertext = encrypt(OLD);
        let state = Arc::new(Upstream {
            latest: Mutex::new(serde_json::Value::Null),
            files: HashMap::from([("shared/game_files".into(), ciphertext.clone())]),
            requests: Mutex::new(HashMap::new()),
            corrupt: AtomicBool::new(false),
            stall: AtomicBool::new(false),
        });
        let tw = |State(state): State<Arc<Upstream>>, Json(body): Json<serde_json::Value>| async move {
            let request = &body["proxy_reqs"][0];
            assert_eq!(request["kind"], "get_latest_game");
            assert_eq!(
                request["get_latest_game_req"],
                serde_json::json!({
                    "appcode": "uiCaUeGDB2htwXSv", "launcher_appcode": "TiaytKBUIEdoEwRT",
                    "channel": "6", "sub_channel": "6", "version": ""
                })
            );
            Json(state.latest.lock().unwrap().clone())
        };
        let (base, task) = serve(
            Router::new()
                .route("/cn", post(latest))
                .route("/tw", post(tw))
                .route("/{*path}", get(file))
                .with_state(state.clone()),
        )
        .await;
        *state.latest.lock().unwrap() = publication(&base, "74.0.1", "shared", &ciphertext);
        let config = LauncherConfig {
            regions: vec![Cn, Tw],
            latest_url: format!("{base}/cn"),
            tw_latest_url: format!("{base}/tw"),
            ..LauncherConfig::default()
        };
        let service = LauncherArchiveService::new(
            &config,
            db.clone(),
            S3Storage::new(&storage_config()).unwrap(),
        )
        .unwrap();
        for region in [Cn, Tw, Cn, Tw] {
            service.discover(region).await.unwrap();
        }
        assert_eq!(state.requests.lock().unwrap()["shared/game_files"], 2);
        assert_eq!(
            sqlx::query_scalar!("SELECT count(*) FROM torappu_jobs")
                .fetch_one(&pool)
                .await
                .unwrap(),
            Some(0)
        );
        let mut ids = Vec::new();
        for region in config.regions {
            let page = db
                .list_regional_releases(Some(region), None, false, 10)
                .await
                .unwrap();
            assert_eq!(page.len(), 1);
            assert_eq!(page[0].region, region.code());
            assert_eq!(
                db.launcher_manifest(page[0].id).await.unwrap().unwrap(),
                ciphertext
            );
            ids.push(page[0].id);
        }
        assert_ne!(ids[0], ids[1]);
        assert!(
            db.launcher_diff(ids[0], ids[1], "", 100)
                .await
                .unwrap()
                .is_empty()
        );
        task.abort();
    }

    #[sqlx::test]
    async fn an_unresponsive_region_does_not_delay_the_others(pool: PgPool) {
        use ak_asset_storage::config::LauncherRegion::{Cn, Tw};

        let db = database(&pool).await;
        let old = encrypt(OLD);
        let new = encrypt(NEW);
        let state = Arc::new(Upstream {
            latest: Mutex::new(serde_json::Value::Null),
            files: HashMap::from([
                ("old/game_files".into(), old.clone()),
                ("new/game_files".into(), new.clone()),
            ]),
            requests: Mutex::new(HashMap::new()),
            corrupt: AtomicBool::new(false),
            stall: AtomicBool::new(false),
        });
        let cn_requests = Arc::new(AtomicUsize::new(0));
        let hang = {
            let cn_requests = cn_requests.clone();
            move || {
                cn_requests.fetch_add(1, Ordering::SeqCst);
                std::future::pending::<StatusCode>()
            }
        };
        let (base, upstream) = serve(
            Router::new()
                .route("/cn", post(hang))
                .route("/tw", post(latest))
                .route("/{*path}", get(file))
                .with_state(state.clone()),
        )
        .await;
        *state.latest.lock().unwrap() = publication(&base, "78.0.0", "old", &old);
        let config = LauncherConfig {
            regions: vec![Cn, Tw],
            latest_url: format!("{base}/cn"),
            tw_latest_url: format!("{base}/tw"),
            ..LauncherConfig::default()
        };
        let service = LauncherArchiveService::new(
            &config,
            db.clone(),
            S3Storage::new(&storage_config()).unwrap(),
        )
        .unwrap();
        let mut worker = JoinSet::new();
        worker.spawn(async move {
            ak_asset_storage::worker::launcher::run(&service, Duration::from_millis(50)).await;
        });
        let releases = async |count: usize| {
            tokio::time::timeout(Duration::from_secs(10), async {
                while db
                    .list_regional_releases(Some(Tw), None, false, 10)
                    .await
                    .unwrap()
                    .len()
                    < count
                {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("TW should keep polling while CN hangs");
        };
        releases(1).await;
        // Published after the first round, so only a later poll can find it.
        *state.latest.lock().unwrap() = publication(&base, "79.0.0", "new", &new);
        releases(2).await;
        assert_eq!(cn_requests.load(Ordering::SeqCst), 1);
        worker.shutdown().await;
        upstream.abort();
    }

    #[sqlx::test]
    #[ignore = "reads the live GRYPHLINK TW manifest and small client files"]
    async fn validates_live_tw_manifest(pool: PgPool) {
        use ak_asset_storage::config::LauncherRegion::Tw;
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let db = database(&pool).await;
        let config = LauncherConfig {
            regions: vec![Tw],
            ..LauncherConfig::default()
        };
        let service = LauncherArchiveService::new(
            &config,
            db.clone(),
            S3Storage::new(&storage_config()).unwrap(),
        )
        .unwrap();
        service.discover(Tw).await.unwrap();
        let page = db.list_launcher_releases(None, false, 2).await.unwrap();
        assert_eq!(page.len(), 1);
        let release = &page[0];
        assert_eq!(release.region, "TW");
        assert!(release.file_path.starts_with("https://ak-tw.hg-cdn.com/"));
        let bytes = db.launcher_manifest(release.id).await.unwrap().unwrap();
        let entries = decrypt_manifest(
            &bytes,
            &release.manifest_md5,
            &config.aes_key,
            &config.aes_iv,
        )
        .unwrap();
        assert_eq!(i64::try_from(entries.len()).unwrap(), release.total_files);
        for path in ["Arknights_Data/app.info", "Arknights_Data/boot.config"] {
            let entry = entries
                .iter()
                .find(|e| e.path == path && e.size < 8192)
                .unwrap();
            service
                .client
                .download(&release.file_path, entry)
                .await
                .unwrap();
        }
        println!(
            "TW package={} game={} files={} bytes={}",
            release.package_version, release.game_version, release.total_files, release.total_bytes
        );
    }

    #[sqlx::test]
    async fn imports_historical_manifests_in_batch(pool: PgPool) {
        let db = database(&pool).await;
        let local_ciphertext = include_bytes!("fixtures/launcher/game_files");
        let remote_ciphertext = encrypt(NEW);
        let served_ciphertext = remote_ciphertext.clone();
        let (base, upstream) = serve(
            Router::new().route("/game_files", get(move || async move { served_ciphertext })),
        )
        .await;

        let temp = tempfile::tempdir().unwrap();
        let config = temp.path().join("config.toml");
        let local_metadata = temp.path().join("old.meta.json");
        let remote_metadata = temp.path().join("new.meta.json");
        let local_game_files = temp.path().join("game_files");
        std::fs::write(
            &config,
            include_str!("../example.toml").replace(
                "https://your-sentry-dsn@sentry.io/project-id",
                "https://test@127.0.0.1:9/1",
            ),
        )
        .unwrap();
        std::fs::write(&local_game_files, local_ciphertext).unwrap();
        let metadata = |version: &str, md5: &str| {
            serde_json::json!({
                "version": version,
                "client_version": "2.7.91",
                "file_path": base,
                "game_files_md5": md5,
            })
        };
        let mut local = metadata("78.0.0", &hex::encode_upper(Md5::digest(local_ciphertext)));
        local["game_files_path"] = "game_files".into();
        std::fs::write(&local_metadata, local.to_string()).unwrap();
        let run = || {
            let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_ak-asset-storage"));
            command
                .env(
                    "DATABASE_URI",
                    db.pool().connect_options().to_url_lossy().as_str(),
                )
                .args(["import-launcher-manifest", "-c"])
                .args([&config, &local_metadata, &remote_metadata]);
            command
        };

        std::fs::write(
            &remote_metadata,
            metadata("79.0.0", &"0".repeat(32)).to_string(),
        )
        .unwrap();
        let failed = run().output().await.unwrap();
        assert!(!failed.status.success());
        assert!(String::from_utf8_lossy(&failed.stderr).contains("launcher manifest MD5 mismatch"));
        let releases = db.list_launcher_releases(None, false, 100).await.unwrap();
        assert_eq!(releases.len(), 1);
        let old = &releases[0];
        assert_eq!(old.package_version, "78.0.0");
        assert_eq!(
            db.launcher_manifest(old.id).await.unwrap().unwrap(),
            local_ciphertext
        );

        std::fs::remove_file(&local_game_files).unwrap();
        let mut remote = metadata("79.0.0", &hex::encode(Md5::digest(&remote_ciphertext)));
        remote["region"] = "TW".into();
        std::fs::write(&remote_metadata, remote.to_string()).unwrap();
        let conflict = run().args(["--region", "CN"]).output().await.unwrap();
        assert!(!conflict.status.success());
        assert!(
            String::from_utf8_lossy(&conflict.stderr)
                .contains("--region CN conflicts with metadata region TW")
        );
        assert_eq!(
            db.list_launcher_releases(None, false, 100)
                .await
                .unwrap()
                .len(),
            1
        );
        let resumed = run().output().await.unwrap();
        assert!(
            resumed.status.success(),
            "{}",
            String::from_utf8_lossy(&resumed.stderr)
        );
        let releases = db.list_launcher_releases(None, false, 100).await.unwrap();
        assert_eq!(releases.len(), 2);
        let new = &releases[0];
        assert_eq!(old.region, "CN");
        assert_eq!(new.region, "TW");
        assert_eq!(new.package_version, "79.0.0");
        assert_eq!(new.total_files, 4);
        assert_eq!(new.archived_files, 0);
        assert_eq!(
            sqlx::query_scalar!("SELECT count(*) FROM torappu_jobs")
                .fetch_one(&pool)
                .await
                .unwrap(),
            Some(0)
        );
        assert_eq!(
            db.launcher_manifest(new.id).await.unwrap().unwrap(),
            remote_ciphertext
        );

        // The old metadata has no region. Reuse it for TW alongside a declared TW release.
        std::fs::write(&local_game_files, local_ciphertext).unwrap();
        let tw = run().args(["--region", "tw"]).output().await.unwrap();
        assert!(
            tw.status.success(),
            "{}",
            String::from_utf8_lossy(&tw.stderr)
        );
        let releases = db.list_launcher_releases(None, false, 100).await.unwrap();
        assert_eq!(releases.len(), 3);
        assert!(
            releases
                .iter()
                .any(|release| release.region == "TW" && release.package_version == "78.0.0")
        );
        upstream.abort();
    }

    #[sqlx::test]
    async fn worker_retries_exhausted_upload_after_restart(pool: PgPool) {
        let db = database(&pool).await;
        let storage_available = Arc::new(AtomicBool::new(false));
        let available = storage_available.clone();
        let (base, upstream) = serve(
            Router::new()
                .route("/latest", post(|| async { StatusCode::NOT_FOUND }))
                .route("/empty", get(|| async { "" }))
                .route(
                    "/review/{*key}",
                    put(move || async move {
                        if available.load(Ordering::SeqCst) {
                            [(ETAG, "\"uploaded\"")].into_response()
                        } else {
                            StatusCode::FORBIDDEN.into_response()
                        }
                    }),
                ),
        )
        .await;

        let entries = parse_manifest(OLD).unwrap();
        let previous = db
            .import_launcher_release(
                "78.0.0",
                "2.7.91",
                &base,
                &"a".repeat(32),
                b"previous",
                &entries[..3],
            )
            .await
            .unwrap();
        let archived = db.claim_launcher_blob(600).await.unwrap().unwrap();
        let archived_path = &entries
            .iter()
            .find(|entry| entry.checksum == archived.checksum)
            .unwrap()
            .path;
        let archived_hash = "b".repeat(64);
        archived.complete(&archived_hash).await.unwrap();
        let backoff = db.claim_launcher_blob(600).await.unwrap().unwrap();
        let backoff_path = &entries
            .iter()
            .find(|entry| entry.checksum == backoff.checksum)
            .unwrap()
            .path;
        backoff.fail("waiting", 600, 1).await.unwrap();
        let mut leased = db.claim_launcher_blob(600).await.unwrap().unwrap();

        // The empty file uses a single S3 PUT, which the local stub can reject.
        let empty = LauncherEntry {
            path: "empty".into(),
            checksum: hex::encode(Md5::digest(b"")),
            size: 0,
        };
        let release = db
            .import_launcher_release(
                "79.0.0",
                "2.7.91",
                &base,
                &"c".repeat(32),
                b"manifest",
                &[empty],
            )
            .await
            .unwrap();
        let config = LauncherConfig {
            latest_url: format!("{base}/latest"),
            // Exhaust the budget on the first failure.
            max_retries: 0,
            ..LauncherConfig::default()
        };
        let storage = S3Storage::new(&S3Config {
            endpoint: base,
            bucket_name: "review".into(),
            ..storage_config()
        })
        .unwrap();
        let service = LauncherArchiveService::new(&config, db.clone(), storage).unwrap();
        service.archive_pending().await.unwrap();
        let exhausted = listed_file(&db, release, "empty").await;
        assert_eq!(exhausted.attempts, 1);
        assert!(exhausted.retries_exhausted);
        assert!(exhausted.sha256.is_none());

        storage_available.store(true, Ordering::SeqCst);
        let mut worker = JoinSet::new();
        worker.spawn(async move {
            ak_asset_storage::worker::launcher::run(&service, Duration::from_secs(300)).await;
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            while db
                .get_launcher_release(release)
                .await
                .unwrap()
                .unwrap()
                .ready_at
                .is_none()
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("restarted worker should archive the exhausted file");
        let recovered = listed_file(&db, release, "empty").await;
        assert_eq!(
            recovered.sha256.as_deref(),
            Some(sha256::digest(b"").as_str())
        );
        assert_eq!(recovered.attempts, 1);

        leased.renew(600).await.unwrap();
        let archived = listed_file(&db, previous, archived_path).await;
        assert_eq!(archived.sha256.as_deref(), Some(archived_hash.as_str()));
        assert_eq!(archived.attempts, 1);
        let backing_off = listed_file(&db, previous, backoff_path).await;
        assert_eq!(
            backing_off.last_error.as_deref(),
            Some("Archive attempt failed")
        );
        assert_eq!(backing_off.attempts, 1);
        assert!(db.claim_launcher_blob(60).await.unwrap().is_none());
        worker.shutdown().await;
        upstream.abort();
    }

    /// This test uses a disposable `SQLx` database, a fake launcher, and the
    /// existing local development S3 bucket; no real game files are downloaded.
    #[sqlx::test]
    #[ignore = "requires development S3 on localhost:31000 (arknights-assets, torappu/torappu123)"]
    async fn archives_raw_bytes_and_resumes_only_missing_files(pool: PgPool) {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let db = database(&pool).await;
        let old_ciphertext = encrypt(OLD);
        let new_ciphertext = encrypt(NEW);
        let mut files = HashMap::from([
            ("old/game_files".into(), old_ciphertext.clone()),
            ("new/game_files".into(), new_ciphertext.clone()),
            ("old/unchanged.ab".into(), b"shared".to_vec()),
            ("old/old-name.dll".into(), b"renamed".to_vec()),
            ("old/removed.exe".into(), b"deleted".to_vec()),
            ("old/changed.ab".into(), b"before".to_vec()),
            ("new/unchanged.ab".into(), b"shared".to_vec()),
            ("new/new-name.dll".into(), b"renamed".to_vec()),
            ("new/added.exe".into(), b"added".to_vec()),
            ("new/changed.ab".into(), b"after".to_vec()),
        ]);
        // Exercise URL encoding and zero-byte objects as well.
        let extra = format!(
            "{NEW}{{\"path\":\"目录/a #%.dll\",\"md5\":\"d41d8cd98f00b204e9800998ecf8427e\",\"size\":0}}\n"
        );
        let next_ciphertext = encrypt(&extra);
        files.insert("next/game_files".into(), next_ciphertext.clone());
        files.insert("next/目录/a #%.dll".into(), Vec::new());
        files.insert("next/changed.ab".into(), b"after".to_vec());
        let upstream = Arc::new(Upstream {
            latest: Mutex::new(serde_json::Value::Null),
            files,
            requests: Mutex::new(HashMap::new()),
            corrupt: AtomicBool::new(false),
            stall: AtomicBool::new(false),
        });
        let (base, upstream_task) = serve(
            Router::new()
                .route("/latest", post(latest))
                .route("/{*path}", get(file))
                .with_state(upstream.clone()),
        )
        .await;
        *upstream.latest.lock().unwrap() = publication(&base, "78.0.0", "old", &old_ciphertext);
        let config = LauncherConfig {
            latest_url: format!("{base}/latest"),
            retry_interval_seconds: 1,
            ..LauncherConfig::default()
        };
        let service = LauncherArchiveService {
            database: db.clone(),
            client: LauncherClient::new(&config).unwrap(),
            storage: S3Storage::new(&storage_config()).unwrap(),
            concurrency: 2,
            retry_interval_seconds: 1,
            max_retries: 3,
            claim_lease_seconds: 2,
        };
        service.discover(LauncherRegion::Cn).await.unwrap();
        service.discover(LauncherRegion::Cn).await.unwrap();
        assert!(
            db.query_versions().await.unwrap().is_empty(),
            "PC discovery must not create Android versions"
        );
        let old = db.list_launcher_releases(None, false, 100).await.unwrap()[0].id;
        assert_eq!(upstream.requests.lock().unwrap()["old/game_files"], 1);
        service.archive_pending().await.unwrap();
        assert!(
            db.get_launcher_release(old)
                .await
                .unwrap()
                .unwrap()
                .ready_at
                .is_some()
        );
        *upstream.latest.lock().unwrap() = publication(&base, "79.0.0", "new", &new_ciphertext);
        upstream.corrupt.store(true, Ordering::SeqCst);
        service.discover(LauncherRegion::Cn).await.unwrap();
        let new = db.list_launcher_releases(None, false, 100).await.unwrap()[0].id;
        assert_eq!(db.launcher_diff(old, new, "", 100).await.unwrap().len(), 5);
        service.archive_pending().await.unwrap();
        let progress = db.get_launcher_release(new).await.unwrap().unwrap();
        assert_eq!(progress.archived_files, 3);
        assert!(progress.ready_at.is_none());
        // An in-flight download cannot block discovery of another release.
        tokio::time::sleep(Duration::from_millis(1100)).await;
        upstream.stall.store(true, Ordering::SeqCst);
        let running_service = service.clone();
        let running = tokio::spawn(async move { running_service.archive_pending().await });
        tokio::time::timeout(Duration::from_secs(5), async {
            while upstream
                .requests
                .lock()
                .unwrap()
                .get("new/changed.ab")
                .copied()
                .unwrap_or(0)
                < 2
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        *upstream.latest.lock().unwrap() = publication(&base, "80.0.0", "next", &next_ciphertext);
        service.discover(LauncherRegion::Cn).await.unwrap();
        assert_eq!(
            db.list_launcher_releases(None, false, 100)
                .await
                .unwrap()
                .len(),
            3
        );
        running.abort();
        assert!(running.await.unwrap_err().is_cancelled());
        upstream.stall.store(false, Ordering::SeqCst);
        upstream.corrupt.store(false, Ordering::SeqCst);

        let mut settings: AppSettings = toml::from_str(include_str!("../example.toml")).unwrap();
        settings.database.uri = db.pool().connect_options().to_url_lossy().to_string();
        settings.torappu.kubernetes = None;
        let temp = tempfile::tempdir().unwrap();
        settings.torappu.asset_base_path = temp.path().to_str().unwrap().into();
        settings.torappu.plocate.database_path =
            Some(temp.path().with_extension("db").to_str().unwrap().into());
        let state = AppState::from_settings(Arc::new(settings)).await.unwrap();
        let (api, api_task) = serve(build_router(state)).await;
        let http = reqwest::Client::new();
        let page: serde_json::Value = http
            .get(format!("{api}/api/v1/launcher/releases/{new}/files"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        let files = page["files"].as_array().unwrap();
        assert!(files.iter().any(|file| {
            file["path"] == "changed.ab" && file.get("sha256") == Some(&serde_json::Value::Null)
        }));
        assert!(files.iter().any(|file| {
            file["path"] == "new-name.dll" && file["sha256"] == sha256::digest(b"renamed")
        }));

        // Reconstruct service state after cancellation; once the interrupted
        // claim's lease expires, only uncommitted contents are fetched,
        // including the single file in the next release.
        tokio::time::sleep(Duration::from_millis(2100)).await;
        let restarted = LauncherArchiveService {
            client: LauncherClient::new(&config).unwrap(),
            ..service
        };
        restarted.archive_pending().await.unwrap();
        for release in db.list_launcher_releases(None, false, 100).await.unwrap() {
            assert!(release.ready_at.is_some());
        }
        let requests = upstream.requests.lock().unwrap().clone();
        assert!(!requests.contains_key("new/unchanged.ab"));
        assert!(!requests.contains_key("new/new-name.dll"));
        assert_eq!(requests["new/added.exe"], 1);
        assert_eq!(requests["old/changed.ab"], 1);
        assert_eq!(requests["next/changed.ab"], 1);
        for (id, path, expected) in [
            (old, "changed.ab", b"before".as_slice()),
            (new, "changed.ab", b"after".as_slice()),
            (old, "old-name.dll", b"renamed".as_slice()),
        ] {
            let file = listed_file(&db, id, path).await;
            let hash = file.sha256.unwrap();
            assert_eq!(hash, sha256::digest(expected));
            let bytes = stored_blob(&hash).await;
            assert_eq!(bytes, expected);
            assert_eq!(hex::encode(Md5::digest(&bytes)), file.md5.unwrap());
        }
        let manifest = http
            .get(format!("{api}/api/v1/launcher/releases/{old}/manifest"))
            .header(ACCEPT_ENCODING, "gzip")
            .send()
            .await
            .unwrap();
        assert_eq!(manifest.status(), StatusCode::OK);
        assert!(!manifest.headers().contains_key(CONTENT_ENCODING));
        assert_eq!(manifest.content_length(), Some(old_ciphertext.len() as u64));
        assert_eq!(manifest.bytes().await.unwrap().as_ref(), old_ciphertext);
        assert_eq!(
            http.get(format!(
                "{api}/api/v1/launcher/diff?from={old}&to={new}&limit=0"
            ))
            .send()
            .await
            .unwrap()
            .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            http.get(format!("{api}/api/v1/launcher/releases/999999/files"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        api_task.abort();
        upstream_task.abort();
    }
    #[sqlx::test]
    #[ignore = "requires development S3 on localhost:31000"]
    async fn archives_yostar_from_backup_after_crc_failure(pool: PgPool) {
        use ak_asset_storage::{
            config::LauncherRegion, database::launcher::LauncherImport, external::launcher::yostar,
        };
        let db = database(&pool).await;
        let upstream = Arc::new(Upstream {
            latest: Mutex::new(serde_json::Value::Null),
            files: HashMap::from([
                ("main/test".into(), b"123456780".to_vec()),
                ("backup/test".into(), b"123456789".to_vec()),
            ]),
            requests: Mutex::new(HashMap::new()),
            corrupt: AtomicBool::new(false),
            stall: AtomicBool::new(false),
        });
        let (base, task) = serve(
            Router::new()
                .route("/{*path}", get(file))
                .with_state(upstream.clone()),
        )
        .await;
        let raw = br#"{"source":"/game","file":[{"path":"//test","hash":"11051210869376104954","size":"9"}]}"#;
        let (_, entries) = yostar::parse_manifest(raw).unwrap();
        let release = LauncherImport {
            region: LauncherRegion::En,
            package_version: "043.0.0",
            game_version: "043.0.0",
            file_path: &format!("{base}/main"),
            backup_file_path: Some(&format!("{base}/backup")),
            manifest_md5: &hex::encode(Md5::digest(raw)),
            raw_manifest: raw,
            entries: &entries,
        };
        let id = db.import_regional_release(&release).await.unwrap();
        let service = LauncherArchiveService::new(
            &LauncherConfig::default(),
            db.clone(),
            S3Storage::new(&storage_config()).unwrap(),
        )
        .unwrap();
        service.archive_pending().await.unwrap();
        let hash = listed_file(&db, id, "test").await.sha256.unwrap();
        assert_eq!(hash, sha256::digest("123456789"));
        assert_eq!(stored_blob(&hash).await, b"123456789");
        assert!(
            db.get_launcher_release(id)
                .await
                .unwrap()
                .unwrap()
                .ready_at
                .is_some()
        );
        let requests = upstream.requests.lock().unwrap().clone();
        assert_eq!(requests["main/test"], 1);
        assert_eq!(requests["backup/test"], 1);
        task.abort();
    }

    #[sqlx::test]
    #[ignore = "reads all three public Yostar manifests and a small file per region"]
    async fn validates_live_yostar_manifests(pool: PgPool) {
        use ak_asset_storage::config::LauncherRegion::{En, Jp, Kr};

        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let db = database(&pool).await;
        let config = LauncherConfig {
            regions: vec![Kr, Jp, En],
            ..LauncherConfig::default()
        };
        let service = LauncherArchiveService::new(
            &config,
            db.clone(),
            S3Storage::new(&storage_config()).unwrap(),
        )
        .unwrap();
        service.discover(LauncherRegion::Cn).await.unwrap();
        for region in config.regions {
            let releases = db
                .list_regional_releases(Some(region), None, false, 2)
                .await
                .unwrap();
            assert_eq!(releases.len(), 1);
            let release = &releases[0];
            assert_eq!(release.region, region.code());
            let bytes = db.launcher_manifest(release.id).await.unwrap().unwrap();
            assert_eq!(hex::encode(Md5::digest(&bytes)), release.manifest_md5);
            let (_, entries) =
                ak_asset_storage::external::launcher::yostar::parse_manifest(&bytes).unwrap();
            assert_eq!(i64::try_from(entries.len()).unwrap(), release.total_files);
            let sample = entries
                .iter()
                .find(|e| e.path.ends_with("vk_swiftshader_icd.json") && e.size < 4096)
                .unwrap();
            service
                .client
                .download(&release.file_path, sample)
                .await
                .unwrap();
            println!(
                "{} {} files={} bytes={} sample={}",
                release.region,
                release.package_version,
                release.total_files,
                release.total_bytes,
                sample.path
            );
        }
    }
}
