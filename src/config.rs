use crate::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_variant::to_variant_name;
use std::{collections::HashSet, env, fs, path::Path};
use tracing::info;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DatabaseConfig {
    pub uri: String,
    pub max_connections: Option<u32>,
    pub connection_timeout_seconds: Option<u64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ServerConfig {
    #[serde(default = "default_binding")]
    pub binding: String,
    pub port: i32,
    pub host: String,
}

fn default_binding() -> String {
    "localhost".to_string()
}

impl ServerConfig {
    #[must_use]
    pub fn full_url(&self) -> String {
        format!("{}:{}", self.binding, self.port)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AkApiConfig {
    pub conf_url: String,
    pub asset_url: String,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Deserialize,
    Serialize,
    schemars::JsonSchema,
    utoipa::ToSchema,
)]
#[serde(rename_all = "UPPERCASE")]
pub enum LauncherRegion {
    #[serde(alias = "cn")]
    Cn,
    #[serde(alias = "tw")]
    Tw,
    #[serde(alias = "kr")]
    Kr,
    #[serde(alias = "jp")]
    Jp,
    #[serde(alias = "en")]
    En,
}

impl LauncherRegion {
    #[must_use]
    pub const fn uses_game_files(self) -> bool {
        matches!(self, Self::Cn | Self::Tw)
    }

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Cn => "CN",
            Self::Tw => "TW",
            Self::Kr => "KR",
            Self::Jp => "JP",
            Self::En => "EN",
        }
    }
}

/// Opt-in PC launcher tracking. Omitting this section leaves Android unchanged.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct LauncherConfig {
    pub regions: Vec<LauncherRegion>,
    /// Enqueue regional `GameData` on new live manifests when Kubernetes is enabled.
    pub trigger_gamedata: bool,
    pub yostar_version: String,
    pub latest_url: String,
    pub request: serde_json::Value,
    pub tw_latest_url: String,
    pub tw_request: serde_json::Value,
    /// Hex-encoded AES-256 key and CBC IV used by `game_files`.
    pub aes_key: String,
    pub aes_iv: String,
    #[serde(default = "default_launcher_poll")]
    pub poll_interval_seconds: u64,
    #[serde(default = "default_launcher_concurrency")]
    pub concurrency: usize,
    #[serde(default = "default_launcher_retry")]
    pub retry_interval_seconds: i32,
    /// Retries after the first failed attempt before content waits for a new
    /// source. Each retry doubles the delay.
    #[serde(default = "default_launcher_max_retries")]
    pub max_retries: i32,
    #[serde(default = "default_launcher_timeout")]
    pub download_timeout_seconds: u64,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            regions: vec![LauncherRegion::Cn],
            trigger_gamedata: true,
            yostar_version: "1.8.1".into(),
            latest_url: "https://launcher.hypergryph.com/api/proxy/batch_proxy".into(),
            request: latest_game_request("GzD1CpaWgmSq1wew", "abYeZZ16BPluCFyT", "1"),
            tw_latest_url: "https://launcher.gryphline.com/api/proxy/batch_proxy".into(),
            tw_request: latest_game_request("uiCaUeGDB2htwXSv", "TiaytKBUIEdoEwRT", "6"),
            aes_key: "c0f30e1ce763bbc21cc355a34303ac50399444bff68c4a22af398c0a166ee143".into(),
            aes_iv: "33467861192750649501937264608400".into(),
            poll_interval_seconds: default_launcher_poll(),
            concurrency: default_launcher_concurrency(),
            retry_interval_seconds: default_launcher_retry(),
            max_retries: default_launcher_max_retries(),
            download_timeout_seconds: default_launcher_timeout(),
        }
    }
}

fn latest_game_request(appcode: &str, launcher_appcode: &str, channel: &str) -> serde_json::Value {
    serde_json::json!({
        "seq": "5",
        "proxy_reqs": [{
            "kind": "get_latest_game",
            "get_latest_game_req": {
                "appcode": appcode, "launcher_appcode": launcher_appcode,
                "channel": channel, "sub_channel": channel, "version": ""
            }
        }]
    })
}

const fn default_launcher_poll() -> u64 {
    300
}
const fn default_launcher_concurrency() -> usize {
    4
}
const fn default_launcher_retry() -> i32 {
    60
}
const fn default_launcher_max_retries() -> i32 {
    3
}
const fn default_launcher_timeout() -> u64 {
    900
}

impl LauncherConfig {
    /// Covers one download plus its upload; a claim outliving it is only
    /// repeated work, since blobs are content-addressed.
    #[must_use]
    pub fn claim_lease_seconds(&self) -> i32 {
        i32::try_from(self.download_timeout_seconds.saturating_mul(2)).unwrap_or(i32::MAX)
    }

    fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.regions.is_empty()
                && self.regions.iter().collect::<HashSet<_>>().len() == self.regions.len(),
            "launcher.regions must contain distinct regions"
        );
        anyhow::ensure!(
            !self.yostar_version.trim().is_empty(),
            "empty launcher.yostar_version"
        );
        for (field, value) in [
            ("latest_url", &self.latest_url),
            ("tw_latest_url", &self.tw_latest_url),
        ] {
            anyhow::ensure!(
                reqwest::Url::parse(value)
                    .is_ok_and(
                        |url| matches!(url.scheme(), "https" | "http") && url.host_str().is_some()
                    ),
                "invalid launcher.{field}"
            );
        }
        anyhow::ensure!(
            hex::decode(&self.aes_key).is_ok_and(|key| key.len() == 32),
            "launcher.aes_key must contain 32 hex-encoded bytes"
        );
        anyhow::ensure!(
            hex::decode(&self.aes_iv).is_ok_and(|iv| iv.len() == 16),
            "launcher.aes_iv must contain 16 hex-encoded bytes"
        );
        anyhow::ensure!(
            self.poll_interval_seconds > 0
                && self.concurrency > 0
                && self.concurrency <= 32
                && self.retry_interval_seconds > 0
                && self.max_retries >= 0
                && self.download_timeout_seconds > 0,
            "invalid launcher intervals, retries or concurrency (1-32)"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct S3Config {
    pub endpoint: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    pub bucket_name: String,
    pub with_virtual_hosted_style_request: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    pub auth: MailerAuthConfig,
    pub from_email: String,
    pub to_email: String,
    pub frontend_url: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MailerAuthConfig {
    pub user: String,
    pub password: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Trace,
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl std::fmt::Display for LogLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        to_variant_name(self).expect("only enum supported").fmt(f)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    #[default]
    Compact,
    Pretty,
    Json,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct LoggerConfig {
    pub enable: bool,
    pub level: LogLevel,
    pub format: LogFormat,
    pub override_filter: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SentryConfig {
    pub dsn: String,
    pub traces_sample_rate: f32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TorappuConfig {
    pub token: String,
    pub asset_base_path: String,
    pub kubernetes: Option<KubernetesConfig>,
    /// The removed `[torappu.docker]` section. Only parsed so `validate` can
    /// reject a leftover one instead of silently disabling extraction.
    #[serde(default, rename = "docker", skip_serializing)]
    pub legacy_docker: Option<toml::Value>,
    pub github: Option<GithubConfig>,
    #[serde(default)]
    pub plocate: PlocateConfig,
    /// Maximum concurrent searches across REST and MCP. Excess requests
    /// fail immediately with HTTP 429 or a retryable MCP error.
    #[serde(default = "default_search_concurrency")]
    pub search_concurrency: usize,
}

const fn default_search_concurrency() -> usize {
    4
}

/// plocate-backed asset search configuration.
///
/// Queries hit a plocate database refreshed by a background updatedb task
/// instead of walking the whole tree per request. Requires the `plocate`
/// package (preinstalled in the published Docker image).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlocateConfig {
    /// Absolute path outside the asset tree. Defaults to
    /// `/var/lib/ak-asset-storage/plocate.db`.
    /// The directory must be writable by this process; mount it separately
    /// to preserve the index when replacing the container.
    #[serde(default)]
    pub database_path: Option<String>,
    #[serde(default = "default_plocate_update_interval_seconds")]
    pub update_interval_seconds: u64,
}

impl Default for PlocateConfig {
    fn default() -> Self {
        Self {
            database_path: None,
            update_interval_seconds: default_plocate_update_interval_seconds(),
        }
    }
}

const fn default_plocate_update_interval_seconds() -> u64 {
    600
}

/// MCP (Model Context Protocol) endpoint configuration. The endpoint only
/// mirrors the public read-only queries, but stays opt-in so existing
/// deployments keep serving exactly the routes they had before.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct McpConfig {
    #[serde(default)]
    pub enable: bool,
}

/// Enables metrics collection and the Prometheus scrape endpoint.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct MetricsConfig {
    #[serde(default)]
    pub enable: bool,
}

/// Kubernetes Job launcher configuration.
///
/// The process talks to the cluster API (credentials resolved like kube-rs
/// `Config::infer`: `$KUBECONFIG` / `~/.kube/config` first, then the
/// in-cluster service account) and runs the asset-extraction image as a
/// run-to-completion Job instead of `docker run`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct KubernetesConfig {
    pub image_url: String,
    /// Namespace the Job and its pods are created in.
    pub namespace: String,
    /// Fixed Job name; doubles as the single-flight lock, so a launch is
    /// rejected while a Job with this name is still running.
    pub job_name: String,
    /// Unprivileged account in `namespace`; it must exist before launching.
    #[serde(default = "default_extractor_service_account_name")]
    pub service_account_name: String,
    /// Override the image's non-root UID/GID to match writable output volumes.
    /// Omit both to use the image defaults (Torappu uses 10001:10001).
    pub run_as_user: Option<u32>,
    pub run_as_group: Option<u32>,
    pub env_vars: Option<Vec<String>>,
    pub volume_mounts: Option<Vec<KubernetesVolumeMount>>,
    /// Upper bound on the Job's lifetime, pending time included. Past it the
    /// cluster fails the Job, which releases the single-flight slot even when
    /// its pod never started (`ImagePullBackOff`, unschedulable, missing
    /// volume).
    #[serde(default = "default_job_active_deadline_seconds")]
    pub active_deadline_seconds: u32,
}

fn default_extractor_service_account_name() -> String {
    "ak-asset-extractor".to_string()
}

const fn default_job_active_deadline_seconds() -> u32 {
    6 * 60 * 60
}

/// One volume mounted into the launched Job's pod. Exactly one of `pvc` /
/// `host_path` must be set: PVCs for normal clusters, hostPath for
/// single-node setups where the output directory stays on the node.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct KubernetesVolumeMount {
    pub mount_path: String,
    pub pvc: Option<String>,
    pub host_path: Option<String>,
}

impl KubernetesConfig {
    /// Catches mistakes the cluster would only reject at launch time, after
    /// the previous finished Job has already been deleted.
    fn validate(&self) -> AppResult<()> {
        if self.namespace.trim().is_empty() || self.job_name.trim().is_empty() {
            return Err(AppError::Application(anyhow::anyhow!(
                "torappu.kubernetes.namespace and job_name must not be empty"
            )));
        }
        if self.service_account_name.trim().is_empty() {
            return Err(AppError::Application(anyhow::anyhow!(
                "torappu.kubernetes.service_account_name must not be empty"
            )));
        }
        for (name, id) in [
            ("run_as_user", self.run_as_user),
            ("run_as_group", self.run_as_group),
        ] {
            if id.is_some_and(|id| id == 0 || i32::try_from(id).is_err()) {
                return Err(AppError::Application(anyhow::anyhow!(
                    "torappu.kubernetes.{name} must be between 1 and {}",
                    i32::MAX
                )));
            }
        }
        if self.active_deadline_seconds == 0 {
            return Err(AppError::Application(anyhow::anyhow!(
                "torappu.kubernetes.active_deadline_seconds must be at least 1"
            )));
        }
        for entry in self.env_vars.iter().flatten() {
            if entry
                .split_once('=')
                .is_none_or(|(name, _)| name.is_empty())
            {
                return Err(AppError::Application(anyhow::anyhow!(
                    "invalid env var {entry:?} in torappu.kubernetes.env_vars: expected KEY=VALUE"
                )));
            }
        }
        let mut mount_paths = HashSet::new();
        for mount in self.volume_mounts.iter().flatten() {
            if mount.pvc.is_some() == mount.host_path.is_some() {
                return Err(AppError::Application(anyhow::anyhow!(
                    "torappu.kubernetes volume mount {:?} must set exactly one of pvc or host_path",
                    mount.mount_path
                )));
            }
            // Both are Linux paths (in the container / on the node), so check
            // the leading slash rather than the host platform's notion.
            if !mount.mount_path.starts_with('/')
                || mount
                    .host_path
                    .as_ref()
                    .is_some_and(|host_path| !host_path.starts_with('/'))
            {
                return Err(AppError::Application(anyhow::anyhow!(
                    "torappu.kubernetes volume mount {:?}: mount_path and host_path must be absolute",
                    mount.mount_path
                )));
            }
            if !mount_paths.insert(mount.mount_path.as_str()) {
                return Err(AppError::Application(anyhow::anyhow!(
                    "torappu.kubernetes mount_path {:?} is mounted more than once",
                    mount.mount_path
                )));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GithubConfig {
    pub owner: String,
    pub repo: String,
    pub workflow_id: String,
    pub r#ref: String,
    pub token: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AppSettings {
    pub logger: LoggerConfig,
    pub server: ServerConfig,
    pub database: DatabaseConfig,
    pub mailer: Option<SmtpConfig>,
    pub ak: AkApiConfig,
    pub launcher: Option<LauncherConfig>,
    pub s3: S3Config,
    pub sentry: SentryConfig,
    pub torappu: TorappuConfig,
    #[serde(default)]
    pub mcp: McpConfig,
    #[serde(default)]
    pub metrics: MetricsConfig,
}

impl AppSettings {
    pub(crate) fn gamedata_regions(&self) -> &[LauncherRegion] {
        self.launcher
            .as_ref()
            .filter(|launcher| launcher.trigger_gamedata && self.torappu.kubernetes.is_some())
            .map_or(&[], |launcher| &launcher.regions)
    }

    pub fn load(path: &Path) -> AppResult<Self> {
        info!(selected_path = ?path, "loading config");
        let content = fs::read_to_string(path).map_err(|err| AppError::Application(err.into()))?;
        Self::from_toml(&content, |key| env::var(key).ok())
    }

    /// Secret fields may also come from environment variables, so credentials
    /// can be injected (Docker/Kubernetes secrets) without rewriting the TOML
    /// file. Merge non-empty variables before deserializing required fields.
    fn from_toml(content: &str, read_env: impl Fn(&str) -> Option<String>) -> AppResult<Self> {
        let mut config: toml::Table =
            toml::from_str(content).map_err(|err| AppError::Application(err.into()))?;
        let override_from_env = |table: &mut toml::Table, field: &str, env_key: &str| {
            if let Some(value) = read_env(env_key)
                && !value.trim().is_empty()
            {
                info!(env_key, "config secret overridden by environment variable");
                table.insert(field.to_string(), toml::Value::String(value));
            }
        };

        // The URI can be the database's only field, so its entire section may
        // be absent when credentials are supplied through the environment.
        if let Some(database) = config
            .entry("database")
            .or_insert_with(|| toml::Value::Table(toml::Table::new()))
            .as_table_mut()
        {
            override_from_env(database, "uri", "DATABASE_URI");
        }
        if let Some(s3) = config.get_mut("s3").and_then(toml::Value::as_table_mut) {
            override_from_env(s3, "access_key_id", "S3_ACCESS_KEY_ID");
            override_from_env(s3, "secret_access_key", "S3_SECRET_ACCESS_KEY");
        }
        // Optional integrations remain opt-in through their TOML sections.
        if let Some(auth) = config
            .get_mut("mailer")
            .and_then(|mailer| mailer.get_mut("auth"))
            .and_then(toml::Value::as_table_mut)
        {
            override_from_env(auth, "password", "MAILER_AUTH_PASSWORD");
        }
        if let Some(torappu) = config
            .get_mut("torappu")
            .and_then(toml::Value::as_table_mut)
        {
            override_from_env(torappu, "token", "TORAPPU_TOKEN");
            if let Some(github) = torappu
                .get_mut("github")
                .and_then(toml::Value::as_table_mut)
            {
                override_from_env(github, "token", "TORAPPU_GITHUB_TOKEN");
            }
        }

        let settings: Self = config
            .try_into()
            .map_err(|err: toml::de::Error| AppError::Application(err.into()))?;
        settings.validate()?;
        Ok(settings)
    }

    /// Rejects configurations that would silently weaken security at runtime.
    fn validate(&self) -> AppResult<()> {
        if let Some(launcher) = &self.launcher {
            launcher.validate()?;
            if launcher.concurrency + 1 >= self.database.max_connections.unwrap_or(10) as usize {
                return Err(AppError::Application(anyhow::anyhow!(
                    "launcher.concurrency must leave at least two database connections for discovery and API queries"
                )));
            }
        }
        if self.torappu.token.trim().is_empty() {
            return Err(AppError::Application(anyhow::anyhow!(
                "torappu.token must not be empty: it guards the container launch endpoint"
            )));
        }
        if self.torappu.legacy_docker.is_some() {
            return Err(AppError::Application(anyhow::anyhow!(
                "torappu.docker is no longer supported: the extraction container now runs as a \
                 Kubernetes Job, migrate the section to torappu.kubernetes (see example.toml)"
            )));
        }
        if let Some(kubernetes) = &self.torappu.kubernetes {
            kubernetes.validate()?;
            if kubernetes.job_name.len() > 60
                && self
                    .gamedata_regions()
                    .iter()
                    .any(|region| *region != LauncherRegion::Cn)
            {
                return Err(AppError::Application(anyhow::anyhow!(
                    "torappu.kubernetes.job_name must leave room for a regional suffix (60 bytes maximum)"
                )));
            }
        }
        if self.torappu.search_concurrency == 0 {
            return Err(AppError::Application(anyhow::anyhow!(
                "torappu.search_concurrency must be at least 1"
            )));
        }
        let plocate = &self.torappu.plocate;
        if plocate.update_interval_seconds == 0 {
            return Err(AppError::Application(anyhow::anyhow!(
                "torappu.plocate.update_interval_seconds must be at least 1"
            )));
        }
        // Keep the index location independent of the server working directory.
        if let Some(database_path) = &plocate.database_path
            && !Path::new(database_path).is_absolute()
        {
            return Err(AppError::Application(anyhow::anyhow!(
                "torappu.plocate.database_path must be an absolute path"
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamedata_scheduling_requires_launcher_and_kubernetes() {
        let content = include_str!("../example.toml");
        let mut settings = AppSettings::from_toml(content, |_| None).unwrap();
        assert!(settings.gamedata_regions().is_empty());
        settings.launcher = Some(LauncherConfig::default());
        assert_eq!(settings.gamedata_regions(), [LauncherRegion::Cn]);
        settings
            .launcher
            .as_mut()
            .unwrap()
            .regions
            .push(LauncherRegion::Jp);
        settings.torappu.kubernetes.as_mut().unwrap().job_name = "a".repeat(61);
        assert!(settings.validate().is_err());
        settings.launcher.as_mut().unwrap().trigger_gamedata = false;
        assert!(settings.gamedata_regions().is_empty());
        settings.validate().unwrap();
        settings.launcher.as_mut().unwrap().trigger_gamedata = true;
        settings.torappu.kubernetes = None;
        assert!(settings.gamedata_regions().is_empty());
    }

    #[test]
    fn launcher_tracking_is_optional_and_validates_configuration() {
        let content = include_str!("../example.toml");
        let settings = AppSettings::from_toml(content, |_| None).unwrap();
        assert!(settings.launcher.is_none());
        let enabled =
            AppSettings::from_toml(&format!("{content}\n[launcher]\nconcurrency = 2\n"), |_| {
                None
            })
            .unwrap();
        let defaults = enabled.launcher.unwrap();
        assert_eq!(defaults.poll_interval_seconds, 300);
        assert_eq!(defaults.regions, [LauncherRegion::Cn]);
        assert!(defaults.trigger_gamedata);
        let overseas = AppSettings::from_toml(
            &format!("{content}\n[launcher]\nregions = ['KR', 'jp', 'EN', 'tw']\n"),
            |_| None,
        )
        .unwrap();
        assert_eq!(
            overseas.launcher.unwrap().regions,
            [
                LauncherRegion::Kr,
                LauncherRegion::Jp,
                LauncherRegion::En,
                LauncherRegion::Tw
            ]
        );
        for field in [
            "regions = []",
            "regions = ['CN', 'cn']",
            "regions = ['UNKNOWN']",
            "tw_latest_url = 'file:///tmp/latest'",
            "yostar_version = ''",
            "concurrency = 0",
            "concurrency = 9",
            "retry_interval_seconds = 0",
            "max_retries = -1",
            "poll_interval_seconds = 0",
            "aes_key = 'bad'",
            "aes_iv = 'bad'",
            "latest_url = 'file:///tmp/latest'",
        ] {
            assert!(
                AppSettings::from_toml(&format!("{content}\n[launcher]\n{field}\n"), |_| None)
                    .is_err(),
                "accepted {field}"
            );
        }
    }

    fn settings_with_token(token: &str) -> AppSettings {
        AppSettings {
            logger: LoggerConfig::default(),
            server: ServerConfig {
                binding: default_binding(),
                port: 5150,
                host: "http://localhost".to_string(),
            },
            database: DatabaseConfig {
                uri: "postgres://localhost/db".to_string(),
                max_connections: None,
                connection_timeout_seconds: None,
            },
            mailer: None,
            launcher: None,
            ak: AkApiConfig {
                conf_url: String::new(),
                asset_url: String::new(),
            },
            s3: S3Config {
                endpoint: String::new(),
                access_key_id: String::new(),
                secret_access_key: String::new(),
                bucket_name: String::new(),
                with_virtual_hosted_style_request: false,
            },
            sentry: SentryConfig {
                dsn: String::new(),
                traces_sample_rate: 0.0,
            },
            torappu: TorappuConfig {
                token: token.to_string(),
                asset_base_path: "/assets".to_string(),
                kubernetes: None,
                legacy_docker: None,
                github: None,
                plocate: PlocateConfig::default(),
                search_concurrency: default_search_concurrency(),
            },
            mcp: McpConfig::default(),
            metrics: MetricsConfig::default(),
        }
    }

    #[test]
    fn validate_rejects_blank_torappu_token() {
        assert!(settings_with_token("").validate().is_err());
        assert!(settings_with_token("   ").validate().is_err());
        assert!(settings_with_token("s3cret").validate().is_ok());
    }

    #[test]
    fn env_vars_override_config_secrets() {
        let settings = AppSettings::from_toml(include_str!("../example.toml"), secret_env).unwrap();
        assert_env_secrets(&settings);
    }

    fn secret_env(key: &str) -> Option<String> {
        Some(
            match key {
                "DATABASE_URI" => "postgres://env/db",
                "S3_ACCESS_KEY_ID" => "env-access-key",
                "S3_SECRET_ACCESS_KEY" => "env-secret-key",
                "MAILER_AUTH_PASSWORD" => " env-password ",
                "TORAPPU_TOKEN" => "env-torappu-token",
                "TORAPPU_GITHUB_TOKEN" => "env-github-token",
                _ => return None,
            }
            .to_string(),
        )
    }

    fn assert_env_secrets(settings: &AppSettings) {
        assert_eq!(settings.database.uri, "postgres://env/db");
        assert_eq!(settings.s3.access_key_id, "env-access-key");
        assert_eq!(settings.s3.secret_access_key, "env-secret-key");
        assert_eq!(
            settings.mailer.as_ref().unwrap().auth.password,
            " env-password "
        );
        assert_eq!(settings.torappu.token, "env-torappu-token");
        assert_eq!(
            settings.torappu.github.as_ref().unwrap().token,
            "env-github-token"
        );
    }

    const SECRET_PATHS: [&[&str]; 6] = [
        &["database", "uri"],
        &["s3", "access_key_id"],
        &["s3", "secret_access_key"],
        &["mailer", "auth", "password"],
        &["torappu", "token"],
        &["torappu", "github", "token"],
    ];

    fn remove_secret(config: &mut toml::Table, path: &[&str]) {
        let (field, sections) = path.split_last().unwrap();
        let table = sections.iter().fold(config, |table, section| {
            table.get_mut(*section).unwrap().as_table_mut().unwrap()
        });
        assert!(table.remove(*field).is_some());
    }

    #[test]
    fn env_vars_supply_missing_config_secrets() {
        let mut config: toml::Table = toml::from_str(include_str!("../example.toml")).unwrap();
        for path in SECRET_PATHS {
            remove_secret(&mut config, path);
        }
        let content = toml::to_string(&config).unwrap();
        let settings = AppSettings::from_toml(&content, secret_env).unwrap();
        assert_env_secrets(&settings);

        // A database supplied solely by DATABASE_URI needs no empty section.
        config.remove("database");
        let content = toml::to_string(&config).unwrap();
        let settings = AppSettings::from_toml(&content, secret_env).unwrap();
        assert_env_secrets(&settings);
    }

    #[test]
    fn missing_or_blank_env_vars_preserve_config_secrets() {
        let content = include_str!("../example.toml");
        let expected = AppSettings::from_toml(content, |_| None).unwrap();
        let expected = toml::Value::try_from(expected).unwrap();
        for value in [None, Some(""), Some(" \t\n")] {
            let settings = AppSettings::from_toml(content, |_| value.map(str::to_string)).unwrap();
            assert_eq!(toml::Value::try_from(settings).unwrap(), expected);
        }
    }

    #[test]
    fn missing_secrets_require_non_blank_env_vars() {
        for path in SECRET_PATHS {
            let mut config: toml::Table = toml::from_str(include_str!("../example.toml")).unwrap();
            remove_secret(&mut config, path);
            let content = toml::to_string(&config).unwrap();
            for value in [None, Some(""), Some(" \t\n")] {
                let error = AppSettings::from_toml(&content, |_| value.map(str::to_string))
                    .unwrap_err()
                    .to_string();
                assert!(error.contains("missing field"), "{path:?}: {error}");
            }
        }
    }

    #[test]
    fn env_vars_do_not_enable_optional_integrations() {
        let mut config: toml::Table = toml::from_str(include_str!("../example.toml")).unwrap();
        config.remove("mailer");
        config["torappu"].as_table_mut().unwrap().remove("github");
        let content = toml::to_string(&config).unwrap();
        let settings = AppSettings::from_toml(&content, secret_env).unwrap();
        assert!(settings.mailer.is_none());
        assert!(settings.torappu.github.is_none());
    }

    #[test]
    fn env_overrides_preserve_config_validation() {
        let mut config: toml::Table = toml::from_str(include_str!("../example.toml")).unwrap();
        config["torappu"]["token"] = toml::Value::String(String::new());
        let content = toml::to_string(&config).unwrap();
        let error = AppSettings::from_toml(&content, |_| Some("  ".to_string()))
            .unwrap_err()
            .to_string();
        assert!(error.contains("torappu.token must not be empty"));
        assert!(AppSettings::from_toml(&content, secret_env).is_ok());

        config["torappu"]["search_concurrency"] = toml::Value::Integer(0);
        let content = toml::to_string(&config).unwrap();
        let error = AppSettings::from_toml(&content, secret_env)
            .unwrap_err()
            .to_string();
        assert!(error.contains("torappu.search_concurrency must be at least 1"));
    }

    #[test]
    fn plocate_defaults_without_a_section() {
        let torappu: TorappuConfig =
            toml::from_str("token = 'x'\nasset_base_path = '/assets'").unwrap();
        assert_eq!(torappu.plocate.database_path, None);
        assert_eq!(torappu.plocate.update_interval_seconds, 600);
        assert_eq!(torappu.search_concurrency, 4);
    }

    #[test]
    fn validate_rejects_zero_search_concurrency() {
        let mut settings = settings_with_token("s3cret");
        settings.torappu.search_concurrency = 0;
        assert!(settings.validate().is_err());
    }

    #[test]
    fn plocate_section_overrides_defaults() {
        let torappu: TorappuConfig = toml::from_str(
            "token = 'x'\nasset_base_path = '/assets'\n\
             [plocate]\nupdate_interval_seconds = 60\n",
        )
        .unwrap();
        assert_eq!(torappu.plocate.update_interval_seconds, 60);
    }

    #[test]
    fn validate_rejects_zero_plocate_interval() {
        let mut settings = settings_with_token("s3cret");
        settings.torappu.plocate.update_interval_seconds = 0;
        assert!(settings.validate().is_err());
    }

    #[test]
    fn obsolete_search_backend_settings_are_rejected() {
        assert!(toml::from_str::<PlocateConfig>("enabled = false").is_err());
        assert!(toml::from_str::<PlocateConfig>("search_limit = 10000").is_err());
    }

    #[test]
    fn validate_requires_an_absolute_plocate_database_path() {
        let mut settings = settings_with_token("s3cret");
        settings.torappu.plocate.database_path = Some("data/plocate.db".to_string());
        assert!(settings.validate().is_err());

        settings.torappu.plocate.database_path = Some("/var/lib/plocate.db".to_string());
        assert!(settings.validate().is_ok());
    }

    fn mount(pvc: Option<&str>, host_path: Option<&str>) -> KubernetesVolumeMount {
        KubernetesVolumeMount {
            mount_path: "/app/data".to_string(),
            pvc: pvc.map(str::to_string),
            host_path: host_path.map(str::to_string),
        }
    }

    fn settings_with_mount(mount: KubernetesVolumeMount) -> AppSettings {
        let mut settings = settings_with_token("s3cret");
        settings.torappu.kubernetes = Some(KubernetesConfig {
            image_url: "image:latest".to_string(),
            namespace: "default".to_string(),
            job_name: "job".to_string(),
            service_account_name: default_extractor_service_account_name(),
            run_as_user: None,
            run_as_group: None,
            env_vars: None,
            volume_mounts: Some(vec![mount]),
            active_deadline_seconds: default_job_active_deadline_seconds(),
        });
        settings
    }

    #[test]
    fn validate_requires_exactly_one_volume_source() {
        assert!(
            settings_with_mount(mount(Some("data"), None))
                .validate()
                .is_ok()
        );
        assert!(
            settings_with_mount(mount(None, Some("/srv/data")))
                .validate()
                .is_ok()
        );
        assert!(settings_with_mount(mount(None, None)).validate().is_err());
        assert!(
            settings_with_mount(mount(Some("data"), Some("/srv/data")))
                .validate()
                .is_err()
        );
    }

    #[test]
    fn validate_rejects_volume_mounts_kubernetes_would_refuse() {
        let mut relative_mount = mount(Some("data"), None);
        relative_mount.mount_path = "app/data".to_string();
        assert!(settings_with_mount(relative_mount).validate().is_err());
        assert!(
            settings_with_mount(mount(None, Some("tmp/asset")))
                .validate()
                .is_err()
        );

        let mut settings = settings_with_mount(mount(Some("data"), None));
        let kubernetes = settings.torappu.kubernetes.as_mut().unwrap();
        kubernetes
            .volume_mounts
            .as_mut()
            .unwrap()
            .push(mount(None, Some("/srv/data")));
        assert!(settings.validate().is_err());
    }

    #[test]
    fn validate_rejects_bad_kubernetes_job_settings() {
        let mut settings = settings_with_mount(mount(Some("data"), None));
        settings.torappu.kubernetes.as_mut().unwrap().env_vars =
            Some(vec!["TZ=Asia/Shanghai".to_string(), "EMPTY=".to_string()]);
        assert!(settings.validate().is_ok());

        for bad_entry in ["MISSING_SEPARATOR", "=value"] {
            settings.torappu.kubernetes.as_mut().unwrap().env_vars =
                Some(vec![bad_entry.to_string()]);
            assert!(settings.validate().is_err(), "{bad_entry} was accepted");
        }

        let mut settings = settings_with_mount(mount(Some("data"), None));
        settings.torappu.kubernetes.as_mut().unwrap().job_name = " ".to_string();
        assert!(settings.validate().is_err());

        let mut settings = settings_with_mount(mount(Some("data"), None));
        settings
            .torappu
            .kubernetes
            .as_mut()
            .unwrap()
            .active_deadline_seconds = 0;
        assert!(settings.validate().is_err());
    }

    #[test]
    fn validate_rejects_invalid_extractor_identity() {
        let mut settings = settings_with_mount(mount(Some("data"), None));
        settings
            .torappu
            .kubernetes
            .as_mut()
            .unwrap()
            .service_account_name = " ".to_string();
        assert!(settings.validate().is_err());

        let max_id = u32::try_from(i32::MAX).unwrap();
        for id in [0, max_id + 1, u32::MAX - 1, u32::MAX] {
            let mut settings = settings_with_mount(mount(Some("data"), None));
            settings.torappu.kubernetes.as_mut().unwrap().run_as_user = Some(id);
            assert!(settings.validate().is_err(), "UID {id} was accepted");

            let mut settings = settings_with_mount(mount(Some("data"), None));
            settings.torappu.kubernetes.as_mut().unwrap().run_as_group = Some(id);
            assert!(settings.validate().is_err(), "GID {id} was accepted");
        }

        for id in [1, 1000, max_id] {
            let mut settings = settings_with_mount(mount(Some("data"), None));
            let kubernetes = settings.torappu.kubernetes.as_mut().unwrap();
            kubernetes.run_as_user = Some(id);
            kubernetes.run_as_group = Some(id);
            assert!(settings.validate().is_ok(), "UID/GID {id} was rejected");
        }
    }

    #[test]
    fn kubernetes_extractor_identity_can_be_configured() {
        let parsed: KubernetesConfig = toml::from_str(
            "image_url = 'image:latest'\nnamespace = 'ns'\njob_name = 'job'\n\
             service_account_name = 'custom-extractor'\nrun_as_user = 1000\nrun_as_group = 2000\n",
        )
        .unwrap();
        assert_eq!(parsed.service_account_name, "custom-extractor");
        assert_eq!(parsed.run_as_user, Some(1000));
        assert_eq!(parsed.run_as_group, Some(2000));
        assert!(parsed.validate().is_ok());

        assert!(
            toml::from_str::<KubernetesConfig>(
                "image_url = 'image:latest'\nnamespace = 'ns'\njob_name = 'job'\nrun_as_user = -1\n",
            )
            .is_err()
        );
    }

    #[test]
    fn leftover_docker_section_is_rejected() {
        let torappu: TorappuConfig = toml::from_str(
            "token = 'x'\nasset_base_path = '/assets'\n\
             [docker]\nimage_url = 'image:latest'\ncontainer_name = 'job'\n",
        )
        .unwrap();
        let mut settings = settings_with_token("s3cret");
        settings.torappu = torappu;
        let error = settings.validate().unwrap_err();
        assert!(error.to_string().contains("torappu.docker"), "{error:?}");
    }

    #[test]
    fn kubernetes_section_rejects_docker_era_keys() {
        assert!(
            toml::from_str::<KubernetesConfig>(
                "image_url = 'image:latest'\nnamespace = 'ns'\njob_name = 'job'\n\
                 container_name = 'job'\n",
            )
            .is_err()
        );
        let parsed: KubernetesConfig =
            toml::from_str("image_url = 'image:latest'\nnamespace = 'ns'\njob_name = 'job'\n")
                .unwrap();
        assert_eq!(parsed.active_deadline_seconds, 6 * 60 * 60);
        assert_eq!(parsed.service_account_name, "ak-asset-extractor");
        assert_eq!(parsed.run_as_user, None);
        assert_eq!(parsed.run_as_group, None);
    }
}
