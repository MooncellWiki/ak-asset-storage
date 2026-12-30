use crate::{
    AppError, AppResult,
    database::{
        Database,
        row::{BundleRow, VersionRow},
    },
    external::{ak_api::AkApi, notification::NotificationClient, s3::S3Storage},
    service::types::{ABInfo, ABMeta, HotUpdateList},
};
use anyhow::Context;
use futures::{StreamExt, stream};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Read},
    sync::Arc,
};
use tokio::sync::{Mutex, Semaphore};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, instrument, warn};
use zip::ZipArchive;

/// One archive per worker process. All Android regions share the same
/// download budget and write to the same content-addressed object keys.
pub struct AndroidArchive {
    database: Database,
    storage: S3Storage,
    slots: Semaphore,
    // Each stripe remembers any uploads whose file rows still need verification.
    uploads: [Mutex<HashSet<[u8; 32]>>; 256],
    pub(crate) shutdown: CancellationToken,
}

impl AndroidArchive {
    #[must_use]
    pub fn new(database: Database, storage: S3Storage, concurrent: usize) -> Self {
        let limit = match concurrent {
            0 => Semaphore::MAX_PERMITS,
            n => n.min(Semaphore::MAX_PERMITS),
        };
        Self {
            database,
            storage,
            slots: Semaphore::new(limit),
            uploads: std::array::from_fn(|_| Mutex::default()),
            shutdown: CancellationToken::new(),
        }
    }

    async fn ensure_file(&self, info: &ABInfo, bytes: &[u8]) -> AppResult<i32> {
        let digest: [u8; 32] = {
            let content = bundle_content(bytes)?;
            info.verify_content(&content)
                .map_err(AppError::ExternalService)?;
            Sha256::digest(content).into()
        };
        let sha = hex::encode(digest);

        // Same content can have different ZIP sizes. Serialize the lookup,
        // PUT and publication by digest, without holding a DB connection
        // across the PUT. Unrelated hashes sharing a stripe only wait.
        let mut unverified = self.uploads[usize::from(digest[0])].lock().await;
        let path = format!("/{}/{}/{}", &sha[..2], &sha[2..4], &sha[4..]);
        if let Some(id) = self.database.file_id_by_hash(&sha).await? {
            if !unverified.contains(&digest) {
                return Ok(id);
            }
        } else {
            // An older INSERT can commit even if our replacement PUT succeeds
            // and our INSERT times out before PostgreSQL reports the conflict.
            unverified.insert(digest);
            if let Some(id) = self.upload_and_publish(&path, &sha, bytes).await? {
                unverified.remove(&digest);
                return Ok(id);
            }
        }

        warn!(%sha, "Verifying Android object after uncertain file publication");
        let stored_size = self.verified_size(&path, &sha).await?;
        let id = self.database.update_file_size(&sha, stored_size).await?;
        unverified.remove(&digest);
        drop(unverified);
        Ok(id)
    }

    async fn upload_and_publish(
        &self,
        path: &str,
        sha: &str,
        bytes: &[u8],
    ) -> AppResult<Option<i32>> {
        let upload_size = i32::try_from(bytes.len()).context("ZIP too large to archive")?;
        let size = if let Err(error) = self.storage.upload(path, bytes).await {
            // The object may have been stored even if the response was lost.
            // A matching key or Content-Length alone cannot prove that.
            warn!(%sha, ?error, "Checking Android object after failed PUT");
            self.verified_size(path, sha).await?
        } else {
            upload_size
        };
        self.database
            .insert_file(sha, size)
            .await
            .with_context(|| format!("Failed to publish Android file {sha} ({size} bytes)"))
            .map_err(AppError::ExternalService)
    }

    async fn verified_size(&self, path: &str, sha: &str) -> AppResult<i32> {
        let stored = self.storage.read(path).await?;
        if hex::encode(Sha256::digest(bundle_content(&stored)?)) != sha {
            return Err(AppError::ExternalService(anyhow::anyhow!(
                "Stored Android object does not match {sha}"
            )));
        }
        i32::try_from(stored.len())
            .context("Stored ZIP too large to archive")
            .map_err(AppError::ExternalService)
    }
}

pub struct AssetDownloadService {
    pub archive: Arc<AndroidArchive>,
    pub ak_api: AkApi,
    pub notification: NotificationClient,
}

impl AssetDownloadService {
    #[instrument(name = "service.asset_download", skip(self))]
    pub async fn perform_download(&self) -> AppResult<bool> {
        // Only reads before bundle admission can be dropped on shutdown.
        let database = &self.archive.database;
        let version = tokio::select! {
            biased;
            () = self.archive.shutdown.cancelled() => return Ok(false),
            version = database.get_oldest_unready_version(self.ak_api.region()) => version?,
        };
        if let Some(version) = version {
            info!("start sync {}-{}", version.res, version.client);
            self.sync_version(&version).await?;
            return Ok(true);
        }
        debug!("no pending version to sync");
        Ok(false)
    }

    async fn sync_version(&self, version: &VersionRow) -> AppResult<()> {
        if version.region != self.ak_api.region() {
            return Err(AppError::InvalidInput(
                "version and Android CDN regions differ".into(),
            ));
        }
        let version_id = version
            .id
            .ok_or_else(|| anyhow::anyhow!("Version ID is missing"))?;
        let hot_update_list = HotUpdateList::new(&version.hot_update_list)?;
        let unrecognized_meta = hot_update_list
            .ab_infos()
            .iter()
            .filter(|info| info.meta == ABMeta::Unrecognized)
            .count();
        if unrecognized_meta > 0 {
            warn!(
                res = version.res,
                unrecognized_meta,
                "downloading bundles whose meta is not an integer without trusting their MD5"
            );
        }
        let baseline = tokio::select! {
            biased;
            () = self.archive.shutdown.cancelled() => return Ok(()),
            baseline = self.load_download_baseline(&version.res) => baseline?,
        };

        // Stop admitting bundles on the first failure or shutdown. Dropping
        // the in-flight futures could release a lock while its PUT is pending.
        let stop = self.archive.shutdown.child_token();
        let downloads = stream::iter(hot_update_list.ab_infos())
            .scan((), |(), info| {
                // Drop the queued acquire immediately, even if a permit was
                // just assigned to it. Other regions can use it as we drain.
                let cancelled = stop.cancelled();
                async move {
                    tokio::select! {
                        biased;
                        () = cancelled => None,
                        permit = self.archive.slots.acquire() => Some((info, permit)),
                    }
                }
            })
            .map(|(info, permit)| {
                let reusable_file_id = baseline
                    .get(&info.name)
                    .and_then(Option::as_ref)
                    .filter(|(previous, _)| info.matches_archived_content(previous))
                    .map(|(_, file_id)| *file_id);
                async move {
                    let _permit = permit.context("download pool closed")?;
                    self.skip_or_download(info, version_id, &version.res, reusable_file_id)
                        .await
                }
            })
            // The shared semaphore bounds the stream before this point.
            .buffer_unordered(usize::MAX);
        tokio::pin!(downloads);
        let mut first_error = None;
        while let Some(result) = downloads.next().await {
            if let Err(err) = result {
                stop.cancel();
                first_error.get_or_insert(err);
            }
        }
        if let Some(err) = first_error {
            return Err(err);
        }
        if stop.is_cancelled() {
            // The next worker resumes this version from its saved bundles.
            return Ok(());
        }

        self.archive.database.mark_version_ready(version_id).await?;
        info!("sync version {} finished", version.res);

        self.notification
            .notify_download_finished(version.client.as_str(), version.res.as_str())
            .await;
        Ok(())
    }

    async fn load_download_baseline(
        &self,
        res: &str,
    ) -> AppResult<HashMap<String, Option<(ABInfo, i32)>>> {
        let Some((baseline_id, raw_list)) = self
            .archive
            .database
            .get_download_baseline(self.ak_api.region(), res)
            .await?
        else {
            return Ok(HashMap::new());
        };
        let hot_update_list = match HotUpdateList::new(&raw_list) {
            Ok(list) => list,
            Err(error) => {
                warn!(baseline_id, %error, "ignoring invalid download baseline");
                return Ok(HashMap::new());
            }
        };

        // A repeated path in either source makes its archive identity ambiguous.
        let mut infos = HashMap::new();
        for info in hot_update_list.ab_infos() {
            infos
                .entry(info.name.as_str())
                .and_modify(|entry| *entry = None)
                .or_insert(Some(info));
        }
        let mut baseline = HashMap::new();
        for bundle in self
            .archive
            .database
            .query_bundles_by_version_id(baseline_id)
            .await?
        {
            if let Some(&Some(info)) = infos.get(bundle.path.as_str()) {
                baseline
                    .entry(bundle.path)
                    .and_modify(|entry| *entry = None)
                    .or_insert_with(|| Some((info.clone(), bundle.file_id)));
            }
        }
        Ok(baseline)
    }

    async fn skip_or_download(
        &self,
        info: &ABInfo,
        version_id: i32,
        res_version: &str,
        reusable_file_id: Option<i32>,
    ) -> AppResult<()> {
        if self
            .archive
            .database
            .get_bundle_by_version_and_path(version_id, &info.name)
            .await?
            .is_some()
        {
            info!("{} is already downloaded, skip", info.name);
            return Ok(());
        }

        let file_id = if let Some(file_id) = reusable_file_id {
            debug!(path = %info.name, file_id, "reusing archived bundle");
            file_id
        } else {
            self.sync_file(res_version, info).await?
        };
        let bundle = BundleRow {
            id: None,
            path: info.name.clone(),
            version_id,
            file_id,
        };

        self.archive.database.create_bundle(bundle).await?;
        info!("{} sync finished", info.name);
        Ok(())
    }

    #[instrument(skip(self, info), fields(region = self.ak_api.region().code(), bundle = info.name))]
    async fn sync_file(&self, res_version: &str, info: &ABInfo) -> AppResult<i32> {
        let bytes = self.ak_api.download_file(res_version, &info.url()).await?;
        self.archive.ensure_file(info, &bytes).await
    }
}

/// The bundle content a `.dat` archive holds: its entries' bytes, ordered
/// by entry name. Files are identified by the SHA-256 of this content.
fn bundle_content(bytes: &[u8]) -> AppResult<Vec<u8>> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).context("Failed to create zip archive")?;
    let mut buffer = Vec::new();
    let mut entries = zip
        .file_names()
        .enumerate()
        .map(|(index, name)| name.map(|name| (name.into_owned(), index)))
        .collect::<zip::result::ZipResult<Vec<_>>>()
        .context("Failed to read zip file names")?;
    entries.sort_by(|(left, _), (right, _)| left.cmp(right));

    // Keep sorting decoded names, but read by index because zip 9 looks up
    // names using their raw bytes, which may not be UTF-8.
    for (_, index) in entries {
        let mut file = zip.by_index(index).context("Failed to read zip file")?;
        file.read_to_end(&mut buffer)
            .context("Failed to push zip file content to buffer")?;
    }

    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::{AndroidArchive, AssetDownloadService, bundle_content};
    use crate::{
        config::{AkApiConfig, AppSettings, Region, S3Config},
        database::{
            Database,
            row::{AssetMappingStatus, VersionRow},
        },
        external::{ak_api::AkApi, notification::NotificationClient, s3::S3Storage},
        service::types::{ABInfo, HotUpdateList},
    };
    use axum::{
        Router,
        body::Bytes,
        http::{StatusCode, header},
        routing::{MethodRouter, get, put},
    };
    use md5::{Digest, Md5};
    use serde_json::json;
    use sha256::digest;
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use std::{
        fs,
        io::{Cursor, Write},
        path::Path,
        sync::Arc,
        time::Duration,
    };
    use tokio::{
        net::TcpListener,
        sync::{Mutex, mpsc},
        time::timeout,
    };
    use tokio_util::sync::CancellationToken;
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    fn content_hash(bytes: &[u8]) -> String {
        digest(bundle_content(bytes).expect("read bundle"))
    }

    fn archive(entries: &[(&str, &[u8])], compression: CompressionMethod) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(compression);
        for (name, contents) in entries {
            writer.start_file(*name, options).expect("start ZIP entry");
            writer.write_all(contents).expect("write ZIP entry");
        }
        writer.finish().expect("finish ZIP archive").into_inner()
    }

    async fn serve(router: Router) -> String {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        endpoint
    }

    async fn mock_storage(router: Router) -> S3Storage {
        S3Storage::new(&S3Config {
            endpoint: serve(router).await,
            bucket_name: "test".into(),
            access_key_id: "test".into(),
            secret_access_key: "test".into(),
            with_virtual_hosted_style_request: false,
        })
        .unwrap()
    }

    fn readbacks<const N: usize>(bodies: [Option<Vec<u8>>; N]) -> MethodRouter {
        let responses = Arc::new(Mutex::new(bodies.into_iter()));
        get(move || {
            let responses = responses.clone();
            async move {
                let body = responses.lock().await.next().unwrap();
                let headers = [
                    (header::ETAG, "test"),
                    (header::LAST_MODIFIED, "Fri, 01 May 2026 00:00:00 GMT"),
                ];
                body.map(|bytes| (headers, bytes))
                    .ok_or(StatusCode::NOT_FOUND)
            }
        })
    }

    // Each test bundle contains its own name as the payload.
    async fn pending_download(
        shared: Arc<AndroidArchive>,
        region: Region,
        names: &[&str],
        missing: Option<&str>,
    ) -> (AssetDownloadService, i32) {
        let mut cdn = Router::new();
        let mut entries = Vec::new();
        for &name in names {
            let zip = archive(&[(name, name.as_bytes())], CompressionMethod::Deflated);
            entries.push(json!({
                "name": format!("{name}.ab"), "hash": "test",
                "md5": hex::encode(Md5::digest(name.as_bytes())),
                "abSize": name.len(), "totalSize": zip.len(),
            }));
            if Some(name) != missing {
                cdn = cdn.route(&format!("/v1/{name}.dat"), get(move || async move { zip }));
            }
        }
        let id = shared
            .database
            .create_version(VersionRow {
                id: None,
                region,
                res: "v1".into(),
                client: "1.0".into(),
                is_ready: false,
                asset_mapping_status: AssetMappingStatus::Pending,
                hot_update_list: json!({ "abInfos": entries }).to_string(),
            })
            .await
            .unwrap();
        let mut settings: AppSettings = toml::from_str(include_str!("../../example.toml")).unwrap();
        settings.ak.endpoints.insert(
            region,
            AkApiConfig {
                conf_url: String::new(),
                asset_url: serve(cdn).await,
            },
        );
        let service = AssetDownloadService {
            archive: shared,
            ak_api: AkApi::for_region(&settings.ak, region).unwrap(),
            notification: NotificationClient::Empty,
        };
        (service, id)
    }

    fn encodings() -> (ABInfo, Vec<u8>, Vec<u8>) {
        let list = HotUpdateList::new(include_str!(
            "../../e2e/fixtures/upstream/26-05-27-13-32-37_d44f28/hot_update_list.json"
        ))
        .unwrap();
        let info = list
            .ab_infos()
            .iter()
            .find(|info| info.url() == "arts_avg_shader_profile.dat")
            .unwrap()
            .clone();
        let bytes = include_bytes!(
            "../../e2e/fixtures/upstream/26-05-27-13-32-37_d44f28/arts_avg_shader_profile.dat"
        )
        .to_vec();
        let stored = archive(
            &[(&info.name, &bundle_content(&bytes).unwrap())],
            CompressionMethod::Stored,
        );
        assert_ne!(bytes.len(), stored.len());
        (info, bytes, stored)
    }

    #[sqlx::test]
    async fn concurrent_encodings_share_one_put_and_leave_the_only_connection_free(
        options: PgPoolOptions,
        connect: PgConnectOptions,
    ) {
        let pool = options
            .max_connections(1)
            .connect_with(connect)
            .await
            .unwrap();
        let database = Database::from_test_pool(pool);
        let (sent, mut puts) = mpsc::unbounded_channel();
        let release = CancellationToken::new();
        let gate = release.clone();
        let storage = mock_storage(Router::new().fallback(put(move |body: Bytes| {
            sent.send(body).unwrap();
            let gate = gate.clone();
            async move {
                gate.cancelled().await;
                [(header::ETAG, "test")]
            }
        })))
        .await;
        let archive = AndroidArchive::new(database.clone(), storage, 2);
        let (info, zip, other) = encodings();
        let hash = content_hash(&zip);
        let check = async {
            let body = puts.recv().await.unwrap();
            assert_eq!(content_hash(&body), hash);
            // A lookup through this same pool must complete before S3 responds.
            assert_eq!(database.file_id_by_hash(&hash).await.unwrap(), None);
            release.cancel();
            body
        };
        let (first, second, body) = timeout(Duration::from_secs(5), async {
            tokio::join!(
                archive.ensure_file(&info, &zip),
                archive.ensure_file(&info, &other),
                check
            )
        })
        .await
        .expect("a pending PUT blocked PostgreSQL");
        let id = first.unwrap();
        assert_eq!(second.unwrap(), id);
        assert!(puts.try_recv().is_err(), "duplicate PUT");
        let size = sqlx::query_scalar!("SELECT size FROM files WHERE id = $1", id)
            .fetch_one(database.pool())
            .await
            .unwrap();
        assert_eq!(usize::try_from(size).unwrap(), body.len());
    }

    async fn uncommitted_file(
        database: &Database,
        zip: &[u8],
    ) -> (sqlx::Transaction<'static, sqlx::Postgres>, i32) {
        let mut tx = database.pool().begin().await.unwrap();
        let id = sqlx::query_scalar!(
            "INSERT INTO files (hash, size) VALUES ($1, $2) RETURNING id",
            content_hash(zip),
            i32::try_from(zip.len()).unwrap(),
        )
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        (tx, id)
    }

    async fn conflicting_download(
        database: &Database,
        readback: MethodRouter,
    ) -> (AssetDownloadService, i32, i32) {
        let old = archive(&[("old", b"same")], CompressionMethod::Stored);
        // A previous INSERT lost its acknowledgement. Commit it after the
        // worker's lookup, while the replacement PUT is still in progress.
        let (tx, earlier_id) = uncommitted_file(database, &old).await;
        let tx = Arc::new(Mutex::new(Some(tx)));
        let storage = mock_storage(Router::new().fallback(readback.put(move || {
            let tx = tx.clone();
            async move {
                tx.lock().await.take().unwrap().commit().await.unwrap();
                [(header::ETAG, "test")]
            }
        })))
        .await;
        let shared = Arc::new(AndroidArchive::new(database.clone(), storage, 1));
        let (download, version) = pending_download(shared, Region::Jp, &["same"], None).await;
        (download, version, earlier_id)
    }

    #[sqlx::test]
    async fn retry_reconciles_a_late_commit_after_publication_times_out(
        options: PgPoolOptions,
        connect: PgConnectOptions,
    ) {
        let pool = options
            .connect_with(connect.options([("lock_timeout", "100ms")]))
            .await
            .unwrap();
        let database = Database::from_test_pool(pool);
        let (info, replacement, old) = encodings();
        // The unique key is locked, but the row is invisible during lookup.
        let (tx, earlier_id) = uncommitted_file(&database, &old).await;
        let (sent, mut puts) = mpsc::unbounded_channel();
        let storage = mock_storage(Router::new().fallback(
            readbacks([None, Some(replacement.clone())]).put(move |body: Bytes| {
                sent.send(body).unwrap();
                async { [(header::ETAG, "test")] }
            }),
        ))
        .await;
        let archive = AndroidArchive::new(database.clone(), storage, 1);

        let error = archive.ensure_file(&info, &replacement).await.unwrap_err();
        assert!(
            format!("{error:?}").contains("Failed to publish Android file"),
            "{error:?}"
        );
        assert_eq!(puts.try_recv().unwrap(), replacement);
        tx.commit().await.unwrap();

        // Even a retry with the old encoding must verify what the PUT stored.
        // The first GET fails. The second must correct the size in place.
        assert!(archive.ensure_file(&info, &old).await.is_err());
        assert_eq!(archive.ensure_file(&info, &old).await.unwrap(), earlier_id);
        assert!(puts.try_recv().is_err(), "retry overwrote the stored ZIP");
        let size = sqlx::query_scalar!("SELECT size FROM files WHERE id = $1", earlier_id)
            .fetch_one(database.pool())
            .await
            .unwrap();
        assert_eq!(usize::try_from(size).unwrap(), replacement.len());
    }

    #[sqlx::test]
    async fn late_file_commit_reuses_the_id_with_the_verified_object_size(pool: sqlx::PgPool) {
        let database = Database::from_test_pool(pool);
        // This ZIP differs in size from both the old row and the latest PUT.
        let stored = archive(&[("actual", b"same")], CompressionMethod::Stored);
        let expected_size = i32::try_from(stored.len()).unwrap();
        let (download, version, earlier_id) =
            conflicting_download(&database, readbacks([Some(stored)])).await;
        assert!(download.perform_download().await.unwrap());
        let bundles = database.query_bundles_by_version_id(version).await.unwrap();
        let [bundle] = bundles.as_slice() else {
            panic!("expected one bundle")
        };
        assert_eq!(bundle.file_id, earlier_id);
        assert_eq!(bundle.file_size, expected_size);
    }

    #[sqlx::test]
    async fn retry_does_not_reuse_an_unverified_conflicting_row(pool: sqlx::PgPool) {
        let database = Database::from_test_pool(pool);
        let wrong = archive(&[("wrong", b"different")], CompressionMethod::Stored);
        let stored = archive(&[("actual", b"same")], CompressionMethod::Stored);
        let expected_size = i32::try_from(stored.len()).unwrap();
        let (download, version, _) =
            conflicting_download(&database, readbacks([None, Some(wrong), Some(stored)])).await;
        for _ in 0..2 {
            assert!(download.perform_download().await.is_err());
            let pending = database.get_version_by_id(version).await.unwrap().unwrap();
            assert!(!pending.is_ready);
            assert!(
                database
                    .query_bundles_by_version_id(version)
                    .await
                    .unwrap()
                    .is_empty()
            );
        }
        assert!(download.perform_download().await.unwrap());
        let bundles = database.query_bundles_by_version_id(version).await.unwrap();
        assert_eq!(bundles[0].file_size, expected_size);
    }

    #[sqlx::test]
    async fn retry_after_upload_succeeded_but_publication_failed(pool: sqlx::PgPool) {
        let database = Database::from_test_pool(pool);
        let disconnected = PgPoolOptions::new()
            .connect_with((*database.pool().connect_options()).clone())
            .await
            .unwrap();
        let offline = Database::from_test_pool(disconnected.clone());
        let storage = mock_storage(Router::new().fallback(put(move || {
            let disconnected = disconnected.clone();
            async move {
                // The worker loses its pool after the lookup, before the INSERT.
                disconnected.close().await;
                [(header::ETAG, "test")]
            }
        })))
        .await;
        let (info, zip, other) = encodings();
        let hash = content_hash(&zip);
        let interrupted = AndroidArchive::new(offline, storage.clone(), 1);
        timeout(Duration::from_secs(5), interrupted.ensure_file(&info, &zip))
            .await
            .expect("the upload held a connection while the pool was closing")
            .expect_err("publishing to a closed pool must fail");
        assert_eq!(database.file_id_by_hash(&hash).await.unwrap(), None);
        let resumed = AndroidArchive::new(database.clone(), storage, 1);
        let id = resumed.ensure_file(&info, &other).await.unwrap();
        let actual = sqlx::query_scalar!("SELECT size FROM files WHERE id = $1", id)
            .fetch_one(database.pool())
            .await
            .unwrap();
        assert_eq!(usize::try_from(actual).unwrap(), other.len());
    }

    #[sqlx::test]
    async fn failed_region_releases_the_free_slot_before_its_last_put_finishes(pool: sqlx::PgPool) {
        let database = Database::from_test_pool(pool);
        let started = CancellationToken::new();
        let release = CancellationToken::new();
        let signal = started.clone();
        let gate = release.clone();
        let storage = mock_storage(Router::new().fallback(put(move || {
            let signal = signal.clone();
            let gate = gate.clone();
            async move {
                if !signal.is_cancelled() {
                    signal.cancel();
                    gate.cancelled().await;
                }
                [(header::ETAG, "test")]
            }
        })))
        .await;
        let shared = Arc::new(AndroidArchive::new(database.clone(), storage, 2));
        // CN takes both slots and queues a third bundle. The missing bundle
        // returns 404 while the slow one must finish saving its progress.
        let (cn, cn_id) = pending_download(
            shared.clone(),
            Region::Cn,
            &["slow", "missing", "queued"],
            Some("missing"),
        )
        .await;
        let (jp, jp_id) = pending_download(shared, Region::Jp, &["other"], None).await;

        let jp_while_cn_drains = async {
            started.cancelled().await;
            assert!(jp.perform_download().await.unwrap());
            let version = database.get_version_by_id(jp_id).await.unwrap().unwrap();
            assert!(version.is_ready);
            release.cancel();
        };
        let (cn_result, ()) = timeout(Duration::from_secs(5), async {
            tokio::join!(cn.perform_download(), jp_while_cn_drains)
        })
        .await
        .expect("JP was blocked by the cancelled CN download");
        assert!(cn_result.is_err());
        let bundles = database.query_bundles_by_version_id(cn_id).await.unwrap();
        assert_eq!(bundles.len(), 1);
        assert_eq!(bundles[0].path, "slow.ab");
    }

    #[sqlx::test]
    async fn shutdown_cancels_blocked_queue_and_baseline_queries(
        options: PgPoolOptions,
        connect: PgConnectOptions,
    ) {
        let pool = options
            .max_connections(1)
            .connect_with(connect)
            .await
            .unwrap();
        let database = Database::from_test_pool(pool);
        let storage = mock_storage(Router::new()).await;
        let shared = Arc::new(AndroidArchive::new(database.clone(), storage, 1));
        let (download, id) = pending_download(shared.clone(), Region::Jp, &["queued"], None).await;
        let version = database.get_version_by_id(id).await.unwrap().unwrap();

        // Hold the only connection. One call is waiting for the next version,
        // the other has a version but cannot read its baseline yet.
        let _busy = database.pool().acquire().await.unwrap();
        let lookup = download.perform_download();
        let sync = download.sync_version(&version);
        tokio::pin!(lookup, sync);
        assert!(futures::poll!(&mut lookup).is_pending());
        assert!(futures::poll!(&mut sync).is_pending());
        shared.shutdown.cancel();
        timeout(Duration::from_secs(1), async {
            assert!(!lookup.await.unwrap());
            sync.await.unwrap();
        })
        .await
        .expect("a read before bundle admission blocked shutdown");
    }

    #[sqlx::test]
    async fn shutdown_drains_the_current_put_and_leaves_the_version_pending(pool: sqlx::PgPool) {
        let database = Database::from_test_pool(pool);
        let stop = CancellationToken::new();
        let signal = stop.clone();
        let storage = mock_storage(Router::new().fallback(put(move || {
            signal.cancel();
            async { [(header::ETAG, "test")] }
        })))
        .await;
        let mut archive = AndroidArchive::new(database.clone(), storage, 1);
        archive.shutdown = stop;
        let (download, id) =
            pending_download(archive.into(), Region::Cn, &["first", "second"], None).await;
        download.perform_download().await.unwrap();
        assert_eq!(
            database
                .query_bundles_by_version_id(id)
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(
            !database
                .get_version_by_id(id)
                .await
                .unwrap()
                .unwrap()
                .is_ready
        );
    }

    #[sqlx::test]
    async fn failed_put_can_only_publish_verified_readback(pool: sqlx::PgPool) {
        let database = Database::from_test_pool(pool);
        let (info, zip, other) = encodings();
        let hash = content_hash(&zip);
        let wrong = archive(&[("wrong", b"other")], CompressionMethod::Stored);
        let size = other.len();
        let storage = mock_storage(Router::new().fallback(
            // Missing ETag makes the PUT response unusable.
            readbacks([None, Some(wrong), Some(other)]).put(|| async { StatusCode::OK }),
        ))
        .await;
        let archive = AndroidArchive::new(database.clone(), storage, 1);
        // Neither a missing object nor the wrong content confirms the PUT.
        for _ in 0..2 {
            assert!(archive.ensure_file(&info, &zip).await.is_err());
            assert_eq!(database.file_id_by_hash(&hash).await.unwrap(), None);
        }
        let id = archive.ensure_file(&info, &zip).await.unwrap();
        let actual = sqlx::query_scalar!("SELECT size FROM files WHERE id = $1", id)
            .fetch_one(database.pool())
            .await
            .unwrap();
        assert_eq!(usize::try_from(actual).unwrap(), size);
    }

    #[test]
    fn bundle_hash_ignores_entry_order_and_compression() {
        let expected = "da83f63e1a473003712c18f5afc5a79044221943d1083c7c5a7ac7236d85e8d2";
        let stored = archive(
            &[("b.ab", b"second"), ("a.ab", b"first")],
            CompressionMethod::Stored,
        );
        let deflated = archive(
            &[("a.ab", b"first"), ("b.ab", b"second")],
            CompressionMethod::Deflated,
        );

        for bytes in [stored, deflated] {
            assert_eq!(content_hash(&bytes), expected);
        }
    }

    #[test]
    fn bundle_hash_reads_legacy_encoded_names() {
        let mut bytes = archive(&[("caf_.ab", b"payload")], CompressionMethod::Stored);
        let offsets = bytes
            .windows(b"caf_.ab".len())
            .enumerate()
            .filter_map(|(index, name)| (name == b"caf_.ab").then_some(index))
            .collect::<Vec<_>>();
        assert_eq!(offsets.len(), 2);
        for offset in offsets {
            // Replace the local and central names with CP437-encoded "café.ab".
            bytes[offset + 3] = 0x82;
        }

        assert_eq!(
            content_hash(&bytes),
            "239f59ed55e737c77147cf55ad0c1b030b6d7ee748a7426952f9b852d5a935e5"
        );
    }

    #[test]
    fn game_fixtures_pass_client_verification() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("e2e/fixtures/upstream/26-05-27-13-32-37_d44f28");
        let list = HotUpdateList::new(
            &fs::read_to_string(dir.join("hot_update_list.json")).expect("read manifest"),
        )
        .expect("parse manifest");
        let mut contents = Vec::new();
        for info in list.ab_infos() {
            let bytes = fs::read(dir.join(info.url())).expect("read fixture");
            let content = bundle_content(&bytes).expect("read bundle");
            info.verify_content(&content)
                .expect("fixture matches its MD5");
            contents.push(content);
        }
        assert_eq!(contents.len(), 5);
        // The check is not vacuous: each bundle fails against another's entry.
        contents.rotate_left(1);
        for (info, content) in list.ab_infos().iter().zip(contents) {
            assert!(info.verify_content(&content).is_err(), "{}", info.name);
        }
    }

    #[test]
    fn bundle_hash_preserves_game_fixture_hashes() {
        let fixtures: &[(&[u8], &str)] = &[
            (
                include_bytes!(
                    "../../e2e/fixtures/upstream/26-05-27-13-32-37_d44f28/arts_avg_shader_profile.dat"
                ),
                "e7997e26db3e1957dfbd96b84d11a89d5c484422850fb83e591727a9ebb9e7c4",
            ),
            (
                include_bytes!(
                    "../../e2e/fixtures/upstream/26-05-27-13-32-37_d44f28/arts_charportraits_portraits_hub.dat"
                ),
                "db3c7be7c006029db5bf2c710bf98b8b1e767d33573e95f8b664d91847abe3fe",
            ),
            (
                include_bytes!(
                    "../../e2e/fixtures/upstream/26-05-27-13-32-37_d44f28/scenes_activities_a001_level_a001_01_level_a001_01_lightingdata.dat"
                ),
                "e044b54cc71050bec6ad3bd118cff5c198ca5316b724e88ebd60ecc408e5338b",
            ),
        ];

        for (bytes, expected) in fixtures {
            assert_eq!(content_hash(bytes), *expected);
        }
    }
}
