use crate::{
    AppError, AppResult,
    config::{AkApiConfig, AndroidConfig, Region},
    service::types::RemoteVersion,
};
use regex::Regex;
use reqwest::Client;
use std::{
    sync::LazyLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tracing::{info, instrument};

#[derive(Clone, Debug)]
pub struct AkApi {
    client: Client,
    region: Region,
    conf_url: String,
    asset_url: String,
}

impl AndroidConfig {
    /// Android origins from torappu/regions.py. TW publishes its version and
    /// assets on different hosts, while Yostar serves both under Android/.
    fn endpoints_for(&self, region: Region) -> AkApiConfig {
        if let Some(config) = self.endpoints.get(&region) {
            return config.clone();
        }
        let yostar = |host: &str| {
            let conf_url = format!("https://{host}.yo-star.com/assetbundle/official/Android");
            AkApiConfig {
                asset_url: format!("{conf_url}/assets"),
                conf_url,
            }
        };
        match region {
            Region::Cn => self.cn.clone(),
            Region::Tw => AkApiConfig {
                conf_url: "https://ak-conf-tw.gryphline.com/config/prod/official/Android".into(),
                asset_url: "https://ak-tw.hg-cdn.com/assetbundle/official/Android/assets".into(),
            },
            Region::Kr => yostar("ark-kr-static-online-1300509597"),
            Region::Jp => yostar("ark-jp-static-online"),
            Region::En => yostar("ark-us-static-online"),
        }
    }
}

impl AkApi {
    pub fn for_region(config: &AndroidConfig, region: Region) -> AppResult<Self> {
        let config = config.endpoints_for(region);
        let client = reqwest::ClientBuilder::new()
            .timeout(Duration::from_secs(30))
            .user_agent("Dalvik/2.1.0 (Linux; U; Android 6.0.1; vivo X9L Build/MMB29M)")
            .build()
            .map_err(|err| AppError::ExternalService(err.into()))?;

        Ok(Self {
            client,
            region,
            conf_url: config.conf_url.trim_end_matches('/').to_owned(),
            asset_url: config.asset_url.trim_end_matches('/').to_owned(),
        })
    }

    #[must_use]
    pub const fn region(&self) -> Region {
        self.region
    }

    async fn get(&self, url: String) -> AppResult<reqwest::Response> {
        self.client
            .get(url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|err| AppError::ExternalService(err.into()))
    }

    #[instrument(name = "ak_api.get_version", skip(self))]
    pub async fn get_version(&self) -> AppResult<RemoteVersion> {
        static RESOURCE_VERSION: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^[0-9]{2}(?:-[0-9]{2}){5}[-_][0-9a-f]+$").unwrap());
        let url = if self.region == Region::Cn {
            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|err| AppError::ExternalService(err.into()))?
                .as_secs();
            format!("{}/version?sign={timestamp}", self.conf_url)
        } else {
            format!("{}/version", self.conf_url)
        };
        info!("req version {url}");

        let version: RemoteVersion = self
            .get(url)
            .await?
            .json()
            .await
            .map_err(|err| AppError::ExternalService(err.into()))?;
        if version.client_version.trim().is_empty()
            || !RESOURCE_VERSION.is_match(&version.res_version)
        {
            return Err(AppError::ExternalService(anyhow::anyhow!(
                "Invalid Android version for {}: {version:?}",
                self.region.code()
            )));
        }
        Ok(version)
    }

    #[instrument(name = "ak_api.get_hot_update_list", skip(self))]
    pub async fn get_hot_update_list(&self, res_version: &str) -> AppResult<String> {
        let url = format!("{}/{res_version}/hot_update_list.json", self.asset_url);
        info!("req hot update list {url}");
        self.get(url)
            .await?
            .text()
            .await
            .map_err(|err| AppError::ExternalService(err.into()))
    }

    #[instrument(name = "ak_api.download_file", skip(self))]
    pub async fn download_file(&self, res_version: &str, path: &str) -> AppResult<Vec<u8>> {
        let url = format!("{}/{res_version}/{path}", self.asset_url);
        info!("downloading file from {res_version}/{path}");
        let bytes = self
            .get(url)
            .await?
            .bytes()
            .await
            .map_err(|err| AppError::ExternalService(err.into()))?;
        Ok(bytes.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_origins_match_torappu() {
        let config =
            toml::from_str::<crate::config::AppSettings>(include_str!("../../example.toml"))
                .unwrap()
                .ak;
        let tw = config.endpoints_for(Region::Tw);
        assert_eq!(
            tw.conf_url,
            "https://ak-conf-tw.gryphline.com/config/prod/official/Android"
        );
        assert_eq!(
            tw.asset_url,
            "https://ak-tw.hg-cdn.com/assetbundle/official/Android/assets"
        );
        for (region, host) in [
            (Region::Kr, "ark-kr-static-online-1300509597"),
            (Region::Jp, "ark-jp-static-online"),
            (Region::En, "ark-us-static-online"),
        ] {
            let api = config.endpoints_for(region);
            assert_eq!(
                api.conf_url,
                format!("https://{host}.yo-star.com/assetbundle/official/Android")
            );
            assert_eq!(api.asset_url, format!("{}/assets", api.conf_url));
        }
    }

    #[tokio::test]
    #[ignore = "reads the four public overseas Android version endpoints and hot update lists"]
    async fn live_regional_manifests() {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let config =
            toml::from_str::<crate::config::AppSettings>(include_str!("../../example.toml"))
                .unwrap()
                .ak;
        futures::future::join_all(
            [Region::Tw, Region::Kr, Region::Jp, Region::En].map(|region| {
                let api = AkApi::for_region(&config, region).unwrap();
                async move {
                    let version = api.get_version().await.unwrap();
                    let raw = api.get_hot_update_list(&version.res_version).await.unwrap();
                    let manifest = crate::service::types::HotUpdateList::new(&raw).unwrap();
                    assert_eq!(manifest.version_id.as_ref(), Some(&version.res_version));
                    assert!(!manifest.ab_infos().is_empty());
                    println!(
                        "{region:?} {version:?}, {} bundles",
                        manifest.ab_infos().len()
                    );
                }
            }),
        )
        .await;
    }
}
