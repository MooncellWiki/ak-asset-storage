//! Yostar PC launcher API. Only API calls use the launcher header. Manifest
//! and file downloads are ordinary GETs against the published CDN addresses.
use super::{LauncherClient, file_url, http_url, read_manifest, validate_path};
use crate::{config::LauncherRegion, database::launcher::LauncherEntry};
use anyhow::{Context, Result, ensure};
use md5::{Digest, Md5};
use reqwest::{Url, header::AUTHORIZATION};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, time::Duration};
use tracing::warn;

pub struct YostarClient<'a> {
    launcher: &'a LauncherClient,
    region: LauncherRegion,
    base: Url,
}

#[derive(Debug, Deserialize)]
pub struct GameConfig {
    pub game_latest_version: String,
    pub game_latest_file_path: String,
}

#[derive(Debug, Deserialize)]
pub struct DownloadCdn {
    pub primary_cdn: String,
    pub back_up_cdn: Option<String>,
}

#[derive(Debug)]
pub struct YostarRelease {
    pub version: String,
    pub file_path: String,
    pub backup_file_path: Option<String>,
    pub raw_manifest: Vec<u8>,
    pub entries: Vec<LauncherEntry>,
}

#[derive(Deserialize)]
struct ApiResponse {
    code: i32,
    #[serde(default)]
    data: serde_json::Value,
}

impl LauncherClient {
    pub fn yostar(&self, region: LauncherRegion) -> Result<YostarClient<'_>> {
        ensure!(
            !region.uses_game_files(),
            "CN and TW use the batch launcher API"
        );
        let code = region.code().to_ascii_lowercase();
        Ok(YostarClient {
            launcher: self,
            region,
            base: Url::parse(&format!(
                "https://api-launcher-{code}.yo-star.com/api/launcher/"
            ))?,
        })
    }
}

impl YostarClient<'_> {
    async fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        let header = authorization(
            self.region,
            &self.launcher.config.yostar_version,
            chrono::Utc::now().timestamp(),
        )?;
        let mut url = self.base.join(path)?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let response = self
            .launcher
            .client
            .get(url)
            .header(AUTHORIZATION, header)
            .timeout(Duration::from_secs(30))
            .send()
            .await?
            .error_for_status()?;
        let response: ApiResponse = response.json().await?;
        ensure!(
            response.code == 200,
            "Yostar {path} returned code {}",
            response.code
        );
        serde_json::from_value(response.data)
            .with_context(|| format!("invalid Yostar {path} response"))
    }

    // The launcher's UI endpoints are independent of the installation
    // manifest. Expose their data without polling them during archival.
    pub async fn base_config(&self) -> Result<serde_json::Value> {
        self.get("base/config", &[]).await
    }

    pub async fn operations(&self) -> Result<serde_json::Value> {
        self.get("operations/resource", &[]).await
    }

    pub async fn social_media(&self) -> Result<serde_json::Value> {
        self.get("social/media/resource", &[]).await
    }

    pub async fn game_config(&self) -> Result<GameConfig> {
        let game: GameConfig = self.get("game/config", &[]).await?;
        ensure!(
            !game.game_latest_version.trim().is_empty()
                && !game.game_latest_file_path.trim().is_empty(),
            "missing Yostar game version or package"
        );
        Ok(game)
    }

    pub async fn download_cdn(&self) -> Result<DownloadCdn> {
        self.get("advanced/game/download/cdn", &[]).await
    }

    pub async fn manifest_url(&self, game: &GameConfig) -> Result<Url> {
        #[derive(Deserialize)]
        struct ManifestUrl {
            url: String,
        }
        let result: ManifestUrl = self
            .get(
                "game/config/json",
                &[
                    ("version", &game.game_latest_version),
                    ("file_path", &game.game_latest_file_path),
                ],
            )
            .await?;
        http_url(&result.url)
    }

    pub async fn latest(&self) -> Result<YostarRelease> {
        let (game, cdn) = tokio::try_join!(self.game_config(), self.download_cdn())?;
        let url = self.manifest_url(&game).await?;
        let response = self
            .launcher
            .client
            .get(url)
            .timeout(Duration::from_secs(60))
            .send()
            .await?
            .error_for_status()?;
        let raw_manifest = read_manifest(response).await?;
        let (source, entries) = parse_manifest(&raw_manifest)?;
        let directory = |base: &str| -> Result<String> {
            let mut url = http_url(base)?;
            // The manifest source replaces the path on the CDN origin.
            url.set_path("/");
            Ok(file_url(url.as_str(), &source)?.into())
        };
        // The backup is optional: an unusable one must not block the release.
        let backup_file_path = cdn
            .back_up_cdn
            .as_deref()
            .filter(|base| !base.is_empty())
            .and_then(|base| {
                directory(base)
                    .inspect_err(|err| {
                        warn!(
                            ?err,
                            base,
                            region = self.region.code(),
                            "Ignoring invalid Yostar backup CDN"
                        );
                    })
                    .ok()
            });
        Ok(YostarRelease {
            version: game.game_latest_version,
            file_path: directory(&cdn.primary_cdn)?,
            backup_file_path,
            raw_manifest,
            entries,
        })
    }
}

// The launcher's GET protocol serializes the head in declaration order, with
// an empty request body. Query parameters are sent separately.
fn authorization(region: LauncherRegion, version: &str, time: i64) -> Result<String> {
    #[derive(Serialize)]
    struct Head<'a> {
        game_tag: String,
        time: i64,
        version: &'a str,
    }
    #[derive(Serialize)]
    struct Header<'a> {
        head: Head<'a>,
        sign: String,
    }
    let head = Head {
        game_tag: format!("Arknights_{}", region.code()),
        time,
        version,
    };
    let mut digest = Md5::new();
    digest.update(serde_json::to_vec(&head)?);
    digest.update(b"DE7108E9B2842FD460F4777702727869");
    Ok(serde_json::to_string(&Header {
        head,
        sign: hex::encode(digest.finalize()),
    })?)
}

pub fn parse_manifest(bytes: &[u8]) -> Result<(String, Vec<LauncherEntry>)> {
    #[derive(Deserialize)]
    struct Manifest {
        source: String,
        file: Vec<File>,
    }
    #[derive(Deserialize)]
    struct File {
        path: String,
        hash: String,
        size: String,
    }
    let manifest: Manifest = serde_json::from_slice(bytes).context("invalid Yostar manifest")?;
    let source = manifest.source.trim_matches('/');
    validate_path(source)?;
    let mut files = BTreeMap::new();
    for file in manifest.file {
        // EN can list both //foo and /foo. The launcher downloads the same
        // relative path for both. Never discard a conflicting duplicate.
        let path = file.path.trim_start_matches('/');
        validate_path(path)?;
        let crc = file.hash.parse::<u64>().context("invalid Yostar CRC64")?;
        let size = file.size.parse::<i64>().context("invalid Yostar size")?;
        ensure!(size >= 0, "negative Yostar file size: {path}");
        if let Some(previous) = files.insert(path.to_owned(), (crc, size)) {
            ensure!(
                previous == (crc, size),
                "conflicting Yostar entries: {path}"
            );
        }
    }
    ensure!(!files.is_empty(), "empty Yostar manifest");
    let entries = files
        .into_iter()
        .map(|(path, (crc, size))| LauncherEntry {
            path,
            checksum: format!("crc64:{crc}"),
            size,
        })
        .collect();
    Ok((source.to_owned(), entries))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::LauncherConfig;
    use axum::{Json, Router, extract::Query, http::HeaderMap, routing::get};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn regions_and_header_match_the_launcher() {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let client = LauncherClient::new(&LauncherConfig::default()).unwrap();
        assert!(client.yostar(LauncherRegion::Cn).is_err());
        assert!(client.yostar(LauncherRegion::Tw).is_err());
        for region in [LauncherRegion::Kr, LauncherRegion::Jp, LauncherRegion::En] {
            let api = client.yostar(region).unwrap();
            assert_eq!(
                api.base.as_str(),
                format!(
                    "https://api-launcher-{}.yo-star.com/api/launcher/",
                    region.code().to_lowercase()
                )
            );
        }
        assert_eq!(
            authorization(LauncherRegion::Kr, "1.8.1", 1_700_000_000).unwrap(),
            r#"{"head":{"game_tag":"Arknights_KR","time":1700000000,"version":"1.8.1"},"sign":"77c7965f9f2bd31fdfbc9e388f647030"}"#
        );
    }

    #[test]
    fn accepts_any_http_cdn() {
        for url in ["https://cdn.example/x?sign=1", "http://localhost:8080/x"] {
            assert_eq!(http_url(url).unwrap().as_str(), url);
        }
        for url in [
            "",
            "cdn.example/x",
            "/x",
            "ftp://cdn.example/x",
            "file:///x",
        ] {
            assert!(http_url(url).is_err(), "{url}");
        }
    }

    #[test]
    fn validates_yostar_paths_sizes_checksums_and_aliases() {
        let file = json!({"path":"//dir/a #%.dll","hash":"18446744073709551615","size":"99"});
        let manifest =
            |files| serde_json::to_vec(&json!({"source":"/game/","file":files})).unwrap();
        let mut alias = file.clone();
        alias["path"] = json!("/dir/a #%.dll");
        let bytes = manifest(json!([file, alias]));
        let (source, files) = parse_manifest(&bytes).unwrap();
        assert_eq!(source, "game");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "dir/a #%.dll");
        assert_eq!(files[0].checksum, "crc64:18446744073709551615");
        for (key, invalid) in [
            ("path", "/../escape"),
            ("path", "/dir//x"),
            ("path", "/a\\x"),
            ("size", "-1"),
            ("hash", "18446744073709551616"),
            ("hash", "xyz"),
            ("size", "98"),
            ("hash", "0"),
        ] {
            let mut other = alias.clone();
            other[key] = json!(invalid);
            assert!(
                parse_manifest(&manifest(json!([file, other]))).is_err(),
                "{key} {invalid}"
            );
        }
        assert!(parse_manifest(&manifest(json!([]))).is_err());
        assert!(
            parse_manifest(br#"{"source":"/../x","file":[{"path":"/x","size":"0","hash":"0"}]}"#)
                .is_err()
        );
    }

    #[tokio::test]
    async fn requests_config_and_raw_manifest_without_leaking_headers() {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let cdn = Arc::new(Mutex::new(json!({"primary_cdn":base,"back_up_cdn":""})));
        let current_cdn = cdn.clone();
        let manifest = format!("{base}/manifest.json");
        let router = Router::new()
            .route("/base/config", get(|| async { Json(json!({"code":200,"data":{"config_open":true}})) }))
            .route("/social/media/resource", get(|| async { Json(json!({"code":200,"data":null})) }))
            .route("/operations/resource", get(|| async { Json(json!({"code":503})) }))
            .route("/game/config", get(|headers: HeaderMap| async move {
                let header: serde_json::Value = serde_json::from_slice(headers[AUTHORIZATION].as_bytes()).unwrap();
                assert_eq!(header["head"]["game_tag"], "Arknights_JP");
                Json(json!({"code":200, "data":{"game_latest_version":"043.0.0","game_latest_file_path":"prod/a+b & c.zip"}}))
            }))
            .route("/advanced/game/download/cdn", get(move || async move {
                Json(json!({"code":200,"data":*current_cdn.lock().unwrap()}))
            }))
            .route("/game/config/json", get(move |Query(params): Query<BTreeMap<String,String>>| async move {
                assert_eq!(params["version"],"043.0.0");
                assert_eq!(params["file_path"],"prod/a+b & c.zip");
                Json(json!({"code":200,"data":{"url":manifest}}))
            }))
            .route("/manifest.json", get(|headers: HeaderMap| async move {
                assert!(!headers.contains_key(AUTHORIZATION));
                r#"{"source":"/files","file":[{"path":"//test","size":"9","hash":"11051210869376104954"}]}"#
            }))
            .route("/files/test", get(|headers: HeaderMap| async move {
                assert!(!headers.contains_key(AUTHORIZATION));
                "123456789"
            }));
        let task = tokio::spawn(async move { axum::serve(server, router).await.unwrap() });
        let client = LauncherClient::new(&LauncherConfig::default()).unwrap();
        let mut api = client.yostar(LauncherRegion::Jp).unwrap();
        api.base = Url::parse(&base).unwrap();
        assert_eq!(api.base_config().await.unwrap()["config_open"], true);
        assert!(api.social_media().await.unwrap().is_null());
        assert!(api.operations().await.is_err());
        let mut release = api.latest().await.unwrap();
        assert!(release.backup_file_path.is_none());
        assert_eq!(release.file_path, format!("{base}/files"));
        // An unusable backup is dropped, but the primary is required.
        for (primary, backup, expected) in [
            (
                base.as_str(),
                "https://cdn.example/x",
                Some(Some("https://cdn.example/files")),
            ),
            (base.as_str(), "cdn.example", Some(None)),
            ("cdn.example", base.as_str(), None),
        ] {
            *cdn.lock().unwrap() = json!({"primary_cdn":primary,"back_up_cdn":backup});
            let latest = api.latest().await.ok();
            assert_eq!(
                latest
                    .as_ref()
                    .map(|release| release.backup_file_path.as_deref()),
                expected
            );
        }
        let entry = &mut release.entries[0];
        let (_, sha) = client.download(&release.file_path, entry).await.unwrap();
        assert_eq!(sha, sha256::digest("123456789"));
        entry.checksum = "crc64:0".into();
        assert!(
            client
                .download(&release.file_path, entry)
                .await
                .unwrap_err()
                .to_string()
                .contains("CRC64 mismatch")
        );
        task.abort();
    }
}
