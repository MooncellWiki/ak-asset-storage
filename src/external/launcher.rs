pub mod yostar;

use crate::{
    AppError, AppResult,
    config::{LauncherConfig, LauncherRegion},
    database::launcher::LauncherEntry,
};
use aes::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
use anyhow::{Context, ensure};
use md5::{Digest, Md5};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::{collections::HashSet, path::Path, time::Duration};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

static CRC64: crc::Crc<u64, crc::Table<16>> = crc::Crc::<u64, crc::Table<16>>::new(&crc::CRC_64_XZ);
const MAX_MANIFEST_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LauncherPublication {
    pub package_version: String,
    pub game_version: String,
    pub file_path: String,
    pub manifest_md5: String,
}

#[derive(Debug, Clone)]
pub struct LauncherClient {
    client: Client,
    config: LauncherConfig,
}

impl LauncherClient {
    pub fn new(config: &LauncherConfig) -> AppResult<Self> {
        Ok(Self {
            client: Client::builder()
                .connect_timeout(Duration::from_secs(30))
                .timeout(Duration::from_secs(config.download_timeout_seconds))
                .build()
                .map_err(|err| AppError::ExternalService(err.into()))?,
            config: config.clone(),
        })
    }

    #[must_use]
    pub fn regions(&self) -> &[LauncherRegion] {
        &self.config.regions
    }

    pub async fn latest(&self) -> AppResult<LauncherPublication> {
        self.latest_batch(LauncherRegion::Cn).await
    }

    /// CN and GRYPHLINK TW use the same batch protocol with distinct game
    /// and launcher identifiers. Never send a CN request to the TW server.
    pub async fn latest_batch(&self, region: LauncherRegion) -> AppResult<LauncherPublication> {
        let (url, request) = match region {
            LauncherRegion::Cn => (&self.config.latest_url, &self.config.request),
            LauncherRegion::Tw => (&self.config.tw_latest_url, &self.config.tw_request),
            _ => {
                return Err(AppError::InvalidInput(
                    "Yostar regions use the JSON manifest API".into(),
                ));
            }
        };
        let response = self
            .client
            .post(url)
            .json(request)
            .send()
            .await
            .map_err(|err| AppError::ExternalService(err.into()))?
            .error_for_status()
            .map_err(|err| AppError::ExternalService(err.into()))?
            .json::<serde_json::Value>()
            .await
            .map_err(|err| AppError::ExternalService(err.into()))?;
        let publication = parse_latest(response)?;
        publication.validate()?;
        Ok(publication)
    }

    pub async fn manifest(
        &self,
        publication: &LauncherPublication,
    ) -> anyhow::Result<(Vec<u8>, Vec<LauncherEntry>)> {
        let response = self
            .client
            .get(file_url(&publication.file_path, "game_files")?)
            .send()
            .await
            .map_err(|err| AppError::ExternalService(err.into()))?
            .error_for_status()
            .map_err(|err| AppError::ExternalService(err.into()))?;
        let ciphertext = read_manifest(response).await?;
        let entries = self.manifest_entries(publication, &ciphertext)?;
        Ok((ciphertext, entries))
    }

    pub(crate) async fn local_manifest(
        &self,
        publication: &LauncherPublication,
        path: &Path,
    ) -> anyhow::Result<(Vec<u8>, Vec<LauncherEntry>)> {
        let mut ciphertext = Vec::new();
        tokio::fs::File::open(path)
            .await
            .with_context(|| format!("open encrypted game_files {}", path.display()))?
            .take((MAX_MANIFEST_BYTES + 1) as u64)
            .read_to_end(&mut ciphertext)
            .await
            .with_context(|| format!("read encrypted game_files {}", path.display()))?;
        ensure!(
            ciphertext.len() <= MAX_MANIFEST_BYTES,
            "launcher manifest exceeds 64 MiB"
        );
        let entries = self.manifest_entries(publication, &ciphertext)?;
        Ok((ciphertext, entries))
    }

    fn manifest_entries(
        &self,
        publication: &LauncherPublication,
        ciphertext: &[u8],
    ) -> anyhow::Result<Vec<LauncherEntry>> {
        decrypt_manifest(
            ciphertext,
            &publication.manifest_md5,
            &self.config.aes_key,
            &self.config.aes_iv,
        )
    }

    /// Download to an anonymous temporary file; only verified bytes reach S3.
    /// The file is removed even when this future is cancelled during shutdown.
    pub async fn download(
        &self,
        base: &str,
        entry: &LauncherEntry,
    ) -> anyhow::Result<(tokio::fs::File, String)> {
        let mut response = self
            .client
            .get(file_url(base, &entry.path)?)
            .send()
            .await
            .map_err(|err| AppError::ExternalService(err.into()))?
            .error_for_status()
            .map_err(|err| AppError::ExternalService(err.into()))?;
        let mut file = tokio::fs::File::from_std(tempfile::tempfile()?);
        let expected_crc = entry.checksum.strip_prefix("crc64:");
        let mut crc = CRC64.digest();
        let mut md5 = Md5::new();
        let mut sha256 = Sha256::new();
        let mut size = 0_i64;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|err| AppError::ExternalService(err.into()))?
        {
            size = size
                .checked_add(i64::try_from(chunk.len()).context("download chunk too large")?)
                .context("download size overflow")?;
            ensure!(
                size <= entry.size,
                "launcher file exceeds manifest size: {}",
                entry.path
            );
            if expected_crc.is_some() {
                crc.update(&chunk);
            } else {
                md5.update(&chunk);
            }
            sha256.update(&chunk);
            file.write_all(&chunk).await?;
        }
        ensure!(size == entry.size, "launcher size mismatch: {}", entry.path);
        if let Some(expected) = expected_crc {
            ensure!(
                crc.finalize().to_string() == expected,
                "launcher CRC64 mismatch: {}",
                entry.path
            );
        } else {
            ensure!(
                hex::encode(md5.finalize()) == entry.checksum,
                "launcher MD5 mismatch: {}",
                entry.path
            );
        }
        file.flush().await?;
        file.rewind().await?;
        Ok((file, hex::encode(sha256.finalize())))
    }
}

/// The launcher batch response reports package and game versions separately.
pub fn parse_latest(response: serde_json::Value) -> anyhow::Result<LauncherPublication> {
    #[derive(Deserialize)]
    struct Batch {
        proxy_rsps: Vec<Proxy>,
    }
    #[derive(Deserialize)]
    struct Proxy {
        kind: String,
        get_latest_game_rsp: Option<Latest>,
    }
    #[derive(Deserialize)]
    struct Latest {
        version: String,
        client_version: String,
        pkg: Package,
    }
    #[derive(Deserialize)]
    struct Package {
        file_path: String,
        game_files_md5: String,
    }
    let batch: Batch =
        serde_json::from_value(response).context("invalid launcher batch response")?;
    let latest = batch
        .proxy_rsps
        .into_iter()
        .find(|response| response.kind == "get_latest_game")
        .and_then(|response| response.get_latest_game_rsp)
        .context("launcher response has no latest game package")?;
    let publication = LauncherPublication {
        package_version: latest.version,
        game_version: latest.client_version,
        file_path: latest.pkg.file_path,
        manifest_md5: latest.pkg.game_files_md5.to_ascii_lowercase(),
    };
    publication.validate()?;
    Ok(publication)
}

impl LauncherPublication {
    pub fn validate(&self) -> anyhow::Result<()> {
        ensure!(
            !self.package_version.trim().is_empty() && !self.game_version.trim().is_empty(),
            "empty launcher version"
        );
        ensure!(
            valid_hex(&self.manifest_md5, 32),
            "invalid launcher manifest MD5"
        );
        file_url(&self.file_path, "game_files")?;
        Ok(())
    }
}

pub fn decrypt_manifest(
    ciphertext: &[u8],
    expected_md5: &str,
    key: &str,
    iv: &str,
) -> anyhow::Result<Vec<LauncherEntry>> {
    ensure!(
        hex::encode(Md5::digest(ciphertext)) == expected_md5.to_ascii_lowercase(),
        "launcher manifest MD5 mismatch"
    );
    let key = hex::decode(key).context("launcher AES key must be hex")?;
    let iv = hex::decode(iv).context("launcher AES IV must be hex")?;
    let plaintext = cbc::Decryptor::<aes::Aes256>::new_from_slices(&key, &iv)
        .map_err(|_| anyhow::anyhow!("invalid launcher AES key/IV length"))?
        .decrypt_padded_vec::<Pkcs7>(ciphertext)
        .map_err(|_| anyhow::anyhow!("invalid launcher manifest padding"))?;
    parse_manifest(std::str::from_utf8(&plaintext).context("launcher manifest is not UTF-8")?)
}

pub fn parse_manifest(plaintext: &str) -> anyhow::Result<Vec<LauncherEntry>> {
    let mut entries = Vec::new();
    let mut paths = HashSet::new();
    for (index, line) in plaintext.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut entry: LauncherEntry = serde_json::from_str(line)
            .with_context(|| format!("invalid launcher manifest line {}", index + 1))?;
        entry.checksum.make_ascii_lowercase();
        validate_path(&entry.path)?;
        ensure!(
            valid_hex(&entry.checksum, 32) && entry.size >= 0,
            "invalid launcher file metadata: {}",
            entry.path
        );
        ensure!(
            paths.insert(entry.path.clone()),
            "duplicate launcher path: {}",
            entry.path
        );
        entries.push(entry);
    }
    ensure!(!entries.is_empty(), "launcher manifest contains no files");
    Ok(entries)
}

pub fn validate_path(path: &str) -> anyhow::Result<()> {
    ensure!(
        !path.is_empty()
            && !path.contains(['\\', '\0', '\r', '\n'])
            && path
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != ".."),
        "invalid launcher path"
    );
    Ok(())
}

/// Upstream may move to any CDN host, so only the URL itself is checked.
pub fn http_url(value: &str) -> anyhow::Result<Url> {
    let url = Url::parse(value).context("invalid launcher CDN URL")?;
    ensure!(
        matches!(url.scheme(), "http" | "https") && url.host_str().is_some(),
        "invalid launcher URL scheme"
    );
    Ok(url)
}

pub fn file_url(base: &str, path: &str) -> anyhow::Result<Url> {
    validate_path(path)?;
    let mut url = http_url(base)?;
    url.set_query(None);
    url.set_fragment(None);
    url.path_segments_mut()
        .map_err(|()| anyhow::anyhow!("invalid launcher CDN base"))?
        .pop_if_empty()
        .extend(path.split('/'));
    Ok(url)
}

fn valid_hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Bound the response even if Content-Length is absent or untrusted.
async fn read_manifest(mut response: reqwest::Response) -> anyhow::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= MAX_MANIFEST_BYTES,
            "launcher manifest exceeds 64 MiB"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
