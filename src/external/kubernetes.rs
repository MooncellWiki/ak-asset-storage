use crate::{
    AppError, AppResult,
    config::{KubernetesConfig, KubernetesVolumeMount, Region},
    database::{Database, torappu_jobs::TorappuJob},
};
use anyhow::{Context, anyhow};
use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::{
    Capabilities, Container, EnvVar, HostPathVolumeSource, PersistentVolumeClaimVolumeSource,
    PodSecurityContext, PodSpec, PodTemplateSpec, SeccompProfile, SecurityContext, Volume,
    VolumeMount,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kube::{
    Api, Client, ResourceExt,
    api::{DeleteParams, PostParams, Preconditions, PropagationPolicy},
};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::time::sleep;
use tracing::info;

/// Upper bound for waiting on a stale Job object to disappear after
/// requesting its deletion. Job objects leave etcd immediately (they carry
/// no finalizers by default), so hitting this timeout points at an
/// admission webhook or similar interference rather than normal operation.
const JOB_DELETION_TIMEOUT_SECS: u64 = 30;
const JOB_DELETION_POLL_INTERVAL_SECS: u64 = 1;
/// How often the single-flight loop re-reads after losing a race (UID
/// precondition conflict on delete, or 409 on create) before giving up.
const LAUNCH_CONTENTION_RETRIES: usize = 3;
const MANAGED_BY_LABEL: &str = "app.kubernetes.io/managed-by";
const QUEUE_ID: &str = "ak-asset-storage.prts.wiki/queue-id";
/// Fixed so the container name stays a valid DNS-1123 label whatever the
/// (DNS subdomain) Job name is.
const CONTAINER_NAME: &str = "extractor";

#[derive(Clone)]
pub struct KubernetesClient {
    client: Client,
    config: KubernetesConfig,
}

impl std::fmt::Debug for KubernetesClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KubernetesClient")
            .field("namespace", &self.config.namespace)
            .field("job_name", &self.config.job_name)
            .finish_non_exhaustive()
    }
}

impl KubernetesClient {
    /// Resolves cluster credentials through kube-rs `Config::infer`:
    /// `$KUBECONFIG` / `~/.kube/config` first, falling back to the in-cluster
    /// service account only when no kubeconfig is found. A pod that should
    /// use its `ServiceAccount` must therefore not carry a kubeconfig.
    pub async fn new(config: KubernetesConfig) -> AppResult<Self> {
        let client = Client::try_default()
            .await
            .map_err(|err| AppError::ExternalService(err.into()))?;
        Ok(Self { client, config })
    }

    /// Creates the asset-extraction Job for the given versions. The call is
    /// fire-and-forget like the Docker implementation it replaces: pod
    /// scheduling and retries belong to the cluster, completion is observed
    /// through the shared output volume, not through this API.
    pub async fn launch_container(
        &self,
        database: &Database,
        client_version: &str,
        res_version: &str,
        previous_version: Option<(&str, &str)>,
        include: Option<&str>,
        exclude: Option<&str>,
    ) -> AppResult<String> {
        // Built before touching the cluster so a config error fails the
        // launch without deleting the previous finished Job and its status.
        // Image pulls, node-level registry credentials and retries are
        // handled by kubelet, so there is no client-side pull loop here.
        let job = build_job(
            &self.config,
            Region::Cn,
            client_version,
            res_version,
            previous_version,
            include,
            exclude,
        )?;
        self.submit(database, &job, None).await?;
        Ok(job.name_any())
    }

    /// Returns the Job name on acceptance, or `None` if the claim is stale.
    pub(crate) async fn submit_queued(
        &self,
        database: &Database,
        request: &TorappuJob,
    ) -> AppResult<Option<String>> {
        let mut job = build_job(
            &self.config,
            request.region,
            &request.client,
            &request.res,
            Some((&request.previous_client, &request.previous_res)),
            None,
            None,
        )?;
        job.annotations_mut()
            .insert(QUEUE_ID.to_owned(), request.id.to_string());
        let accepted = self.submit(database, &job, Some(request)).await?;
        Ok(accepted.then(|| job.name_any()))
    }

    async fn submit(
        &self,
        database: &Database,
        job: &Job,
        request: Option<&TorappuJob>,
    ) -> AppResult<bool> {
        let job_name = self.config.job_name.as_str();
        let jobs: Api<Job> = Api::namespaced(self.client.clone(), &self.config.namespace);

        // Job objects are immutable, so a finished Job must be deleted before
        // it can be recreated under the same name. The fixed name doubles as
        // the single-flight lock: a Job that has not reached a terminal
        // condition blocks the launch, matching the old inspect-container
        // guard.
        //
        // Both the delete and the create can lose a race against a concurrent
        // launch of the same fixed name. The delete carries a UID precondition
        // so a losing request can never delete the winner's fresh Job (it
        // would otherwise remove whatever currently carries the name); on any
        // conflict the loop re-reads and re-decides instead of returning a
        // stale success.
        for attempt in 0..=LAUNCH_CONTENTION_RETRIES {
            let existing = jobs
                .get_opt(job_name)
                .await
                .map_err(|err| AppError::ExternalService(err.into()))?;
            let queue_id = existing
                .as_ref()
                .and_then(|job| job.annotations().get(QUEUE_ID))
                .map(|id| id.parse())
                .transpose()
                .with_context(|| format!("Invalid {QUEUE_ID} on Job {job_name}"))
                .map_err(AppError::ExternalService)?;
            if let Some(id) = queue_id
                && request.is_some_and(|request| request.id == id)
            {
                return Ok(true);
            }
            if existing.as_ref().is_some_and(job_is_active) {
                return Err(AppError::JobAlreadyRunning(job_name.to_owned()));
            }

            // Check after GET, even on a 404. A concurrent launcher may have
            // acknowledged and removed this request's Job since we claimed it.
            if let Some(request) = request
                && !database.owns_torappu_job(request).await?
            {
                return Ok(false);
            }
            if let Some(existing) = existing {
                // Preserve evidence of acceptance before replacing the only
                // Job carrying the queue ID, including on a manual launch.
                if let Some(id) = queue_id {
                    database.acknowledge_torappu_job(id).await?;
                }

                info!("Job {job_name} exists but is not running, removing it");
                let existing_uid = existing.uid();
                let delete_params = DeleteParams {
                    // batch/v1 Jobs orphan their pods unless told
                    // otherwise; cascade so finished pods do not pile up.
                    propagation_policy: Some(PropagationPolicy::Background),
                    preconditions: Some(Preconditions {
                        uid: existing_uid.clone(),
                        resource_version: None,
                    }),
                    ..Default::default()
                };
                match jobs.delete(job_name, &delete_params).await {
                    Ok(_) => {}
                    Err(kube::Error::Api(err)) if err.code == 409 || err.code == 404 => {
                        info!(
                            "Job {job_name} changed under us on attempt {}, re-reading",
                            attempt + 1
                        );
                        continue;
                    }
                    Err(err) => return Err(AppError::ExternalService(err.into())),
                }
                wait_for_job_deleted(&jobs, job_name, existing_uid.as_deref()).await?;
                info!("Job deleted: {job_name}");
            }

            match jobs.create(&PostParams::default(), job).await {
                Ok(_) => {
                    info!("Job started successfully: {job_name}");
                    return Ok(true);
                }
                // A concurrent launch created the Job between our check and
                // create; re-read to report what actually occupies the name.
                Err(kube::Error::Api(err)) if err.code == 409 => {
                    info!(
                        "Job {job_name} was created concurrently on attempt {}, re-reading",
                        attempt + 1
                    );
                }
                Err(err) => return Err(AppError::ExternalService(err.into())),
            }
        }

        Err(AppError::ExternalService(anyhow!(
            "Job {job_name} kept changing under us; concurrent launch in progress?"
        )))
    }
}

/// Whether the Job still occupies the single-flight slot. Only a terminal
/// condition (`Complete` or `Failed` = True) releases it: `active` already
/// drops to 0 while the last pod is still terminating, and a Job the
/// controller has not observed yet carries no conditions at all. Everything
/// non-terminal keeps blocking, so a launch can never delete a Job whose
/// output is still settling.
fn job_is_active(job: &Job) -> bool {
    let terminal = job
        .status
        .as_ref()
        .and_then(|status| status.conditions.as_ref())
        .is_some_and(|conditions| {
            conditions.iter().any(|condition| {
                (condition.type_ == "Complete" || condition.type_ == "Failed")
                    && condition.status == "True"
            })
        });
    !terminal
}

/// Waits until the Job with `uid` is gone. A Job under the same name with a
/// different UID was created by a concurrent launch after our delete, so the
/// old one is gone as well; the following create then gets a 409 and the
/// launch loop re-reads instead of stalling here until the timeout.
async fn wait_for_job_deleted(jobs: &Api<Job>, job_name: &str, uid: Option<&str>) -> AppResult<()> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(JOB_DELETION_TIMEOUT_SECS);
    while tokio::time::Instant::now() < deadline {
        match jobs.get(job_name).await {
            Err(kube::Error::Api(err)) if err.code == 404 => return Ok(()),
            Ok(job) if job.uid().as_deref() != uid => return Ok(()),
            Ok(_) => {}
            Err(err) => return Err(AppError::ExternalService(err.into())),
        }
        sleep(Duration::from_secs(JOB_DELETION_POLL_INTERVAL_SECS)).await;
    }
    Err(AppError::ExternalService(anyhow!(
        "Job {job_name} was not deleted within {JOB_DELETION_TIMEOUT_SECS}s"
    )))
}

fn build_job(
    config: &KubernetesConfig,
    region: Region,
    client_version: &str,
    res_version: &str,
    previous_version: Option<(&str, &str)>,
    include: Option<&str>,
    exclude: Option<&str>,
) -> AppResult<Job> {
    // The image's ENTRYPOINT is preserved; only its CMD is overridden, which
    // is exactly what the Docker implementation's `cmd` did.
    let mut args = vec![client_version.to_string(), res_version.to_string()];
    if region != Region::Cn {
        args.extend(["--region".to_owned(), region.code().to_owned()]);
    }
    if let Some((prev_client_version, prev_res_version)) = previous_version {
        args.extend([
            "-c".to_string(),
            prev_client_version.to_string(),
            "-r".to_string(),
            prev_res_version.to_string(),
        ]);
    }
    if let Some(include) = include {
        args.push("-i".to_string());
        args.push(include.to_string());
    }
    if let Some(exclude) = exclude {
        args.push("-e".to_string());
        args.push(exclude.to_string());
    }

    let env = parse_env_vars(config.env_vars.as_deref().unwrap_or(&[]))?;
    let (volumes, volume_mounts) = build_volumes(config.volume_mounts.as_deref().unwrap_or(&[]));

    Ok(Job {
        metadata: ObjectMeta {
            name: Some(config.job_name.clone()),
            namespace: Some(config.namespace.clone()),
            labels: Some(managed_by_labels()),
            ..Default::default()
        },
        spec: Some(k8s_openapi::api::batch::v1::JobSpec {
            backoff_limit: Some(0),
            // backoffLimit does not count pods that never start, and only a
            // terminal condition frees the single-flight slot; the deadline
            // fails a Job stuck in ImagePullBackOff or Pending instead of
            // blocking every later launch.
            active_deadline_seconds: Some(i64::from(config.active_deadline_seconds)),
            template: PodTemplateSpec {
                // The label must land on the Job's *pods*, not only the Job
                // object, so cluster-side policy (e.g. a NetworkPolicy that
                // scopes extractor egress) can select them.
                metadata: Some(ObjectMeta {
                    labels: Some(managed_by_labels()),
                    ..Default::default()
                }),
                spec: Some(PodSpec {
                    service_account_name: Some(config.service_account_name.clone()),
                    automount_service_account_token: Some(false),
                    enable_service_links: Some(false),
                    security_context: Some(PodSecurityContext {
                        seccomp_profile: Some(SeccompProfile {
                            type_: "RuntimeDefault".to_string(),
                            ..Default::default()
                        }),
                        ..Default::default()
                    }),
                    restart_policy: Some("Never".to_string()),
                    containers: vec![Container {
                        name: CONTAINER_NAME.to_string(),
                        image: Some(config.image_url.clone()),
                        // Mutable tags such as `:main` would otherwise keep
                        // running the node's cached image (IfNotPresent);
                        // the Docker launcher pulled on every launch too.
                        image_pull_policy: Some("Always".to_string()),
                        args: Some(args),
                        env: (!env.is_empty()).then_some(env),
                        security_context: Some(SecurityContext {
                            run_as_non_root: Some(true),
                            run_as_user: config.run_as_user.map(i64::from),
                            run_as_group: config.run_as_group.map(i64::from),
                            privileged: Some(false),
                            allow_privilege_escalation: Some(false),
                            capabilities: Some(Capabilities {
                                drop: Some(vec!["ALL".to_string()]),
                                ..Default::default()
                            }),
                            ..Default::default()
                        }),
                        volume_mounts: (!volume_mounts.is_empty()).then_some(volume_mounts),
                        ..Default::default()
                    }],
                    volumes: (!volumes.is_empty()).then_some(volumes),
                    ..Default::default()
                }),
            },
            ..Default::default()
        }),
        ..Default::default()
    })
}

fn managed_by_labels() -> BTreeMap<String, String> {
    BTreeMap::from([(MANAGED_BY_LABEL.to_string(), "ak-asset-storage".to_string())])
}

fn parse_env_vars(entries: &[String]) -> AppResult<Vec<EnvVar>> {
    entries
        .iter()
        .map(|entry| {
            let (name, value) = entry.split_once('=').ok_or_else(|| {
                AppError::Application(anyhow!(
                    "invalid env var {entry:?} in torappu.kubernetes.env_vars: expected KEY=VALUE"
                ))
            })?;
            Ok(EnvVar {
                name: name.to_string(),
                value: Some(value.to_string()),
                ..Default::default()
            })
        })
        .collect()
}

/// Builds parallel `volumes` / `volumeMounts` lists from the config. Volume
/// names are positional (`vol-0`, `vol-1`, …) since the config only pairs one
/// source with one mount path.
fn build_volumes(mounts: &[KubernetesVolumeMount]) -> (Vec<Volume>, Vec<VolumeMount>) {
    mounts
        .iter()
        .enumerate()
        .map(|(index, mount)| {
            let volume_name = format!("vol-{index}");
            let mut volume = Volume {
                name: volume_name.clone(),
                ..Default::default()
            };
            if let Some(claim_name) = &mount.pvc {
                volume.persistent_volume_claim = Some(PersistentVolumeClaimVolumeSource {
                    claim_name: claim_name.clone(),
                    read_only: None,
                });
            } else {
                // `Directory` makes kubelet refuse a missing path instead of
                // the runtime creating an empty root-owned directory that the
                // worker never watches.
                volume.host_path = Some(HostPathVolumeSource {
                    path: mount.host_path.clone().unwrap_or_default(),
                    type_: Some("Directory".to_string()),
                });
            }
            (
                volume,
                VolumeMount {
                    name: volume_name,
                    mount_path: mount.mount_path.clone(),
                    ..Default::default()
                },
            )
        })
        .unzip()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::KubernetesVolumeMount,
        database::row::{AssetMappingStatus, VersionRow},
        worker::torappu::dispatch,
    };
    use axum::{
        Json, Router,
        extract::State,
        http::StatusCode,
        response::{IntoResponse, Response},
        routing::{get, post},
    };
    use serde_json::json;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    fn config() -> KubernetesConfig {
        KubernetesConfig {
            image_url: "example.com/extractor:latest".to_string(),
            namespace: "ak-asset-storage".to_string(),
            job_name: "ak-asset-job".to_string(),
            service_account_name: "custom-extractor".to_string(),
            run_as_user: None,
            run_as_group: None,
            env_vars: Some(vec!["TZ=Asia/Shanghai".to_string()]),
            volume_mounts: Some(vec![KubernetesVolumeMount {
                mount_path: "/app/data".to_string(),
                pvc: Some("asset-data".to_string()),
                host_path: None,
            }]),
            active_deadline_seconds: 3600,
        }
    }

    #[test]
    fn job_builds_command_args_in_launch_contract_order() {
        let job = build_job(
            &config(),
            Region::Cn,
            "2.7.41",
            "26-05-27",
            Some(("2.7.31", "26-05-20")),
            Some("arts/*"),
            Some("scenes/x"),
        )
        .expect("job builds");

        let container = &job
            .spec
            .as_ref()
            .unwrap()
            .template
            .spec
            .as_ref()
            .unwrap()
            .containers[0];
        assert_eq!(
            container.args.as_deref().unwrap(),
            [
                "2.7.41", "26-05-27", "-c", "2.7.31", "-r", "26-05-20", "-i", "arts/*", "-e",
                "scenes/x"
            ]
        );
        assert_eq!(
            container.image.as_deref(),
            Some("example.com/extractor:latest")
        );
        assert_eq!(container.name, CONTAINER_NAME);
        assert_eq!(container.image_pull_policy.as_deref(), Some("Always"));
        let env = container.env.as_ref().unwrap();
        assert_eq!(env[0].name, "TZ");
        assert_eq!(env[0].value.as_deref(), Some("Asia/Shanghai"));
    }

    #[test]
    fn job_builds_command_args_without_previous_version() {
        let job = build_job(
            &config(),
            Region::Cn,
            "c",
            "r",
            None,
            Some("CharSpine"),
            Some("Video"),
        )
        .expect("job builds");
        let pod = job.spec.unwrap().template.spec.unwrap();
        assert_eq!(
            pod.containers[0].args.as_deref().unwrap(),
            ["c", "r", "-i", "CharSpine", "-e", "Video"]
        );
    }

    #[test]
    fn job_wires_volumes() {
        let job = build_job(&config(), Region::Cn, "c", "r", None, None, None).expect("job builds");
        let spec = job.spec.as_ref().unwrap();
        let pod_spec = spec.template.spec.as_ref().unwrap();

        assert_eq!(spec.backoff_limit, Some(0));
        assert_eq!(spec.active_deadline_seconds, Some(3600));
        assert_eq!(pod_spec.restart_policy.as_deref(), Some("Never"));
        assert!(pod_spec.image_pull_secrets.is_none());
        assert_eq!(
            pod_spec.volumes.as_ref().unwrap()[0]
                .persistent_volume_claim
                .as_ref()
                .unwrap()
                .claim_name,
            "asset-data"
        );
        assert_eq!(
            pod_spec.containers[0].volume_mounts.as_ref().unwrap()[0].mount_path,
            "/app/data"
        );
    }

    #[test]
    fn extractor_cannot_inherit_launcher_credentials_or_container_privileges() {
        let job = build_job(&config(), Region::Cn, "c", "r", None, None, None).expect("job builds");
        let pod = job.spec.unwrap().template.spec.unwrap();

        assert_eq!(
            pod.service_account_name.as_deref(),
            Some("custom-extractor")
        );
        assert_eq!(pod.automount_service_account_token, Some(false));
        assert_eq!(pod.enable_service_links, Some(false));
        assert_eq!(
            pod.security_context.unwrap().seccomp_profile.unwrap().type_,
            "RuntimeDefault"
        );
        let security = pod.containers[0].security_context.as_ref().unwrap();
        assert_eq!(security.run_as_non_root, Some(true));
        assert_eq!(security.run_as_user, None);
        assert_eq!(security.run_as_group, None);
        assert_eq!(security.privileged, Some(false));
        assert_eq!(security.allow_privilege_escalation, Some(false));
        let capabilities = security.capabilities.as_ref().unwrap();
        assert_eq!(capabilities.drop.as_deref().unwrap(), ["ALL"]);
        assert!(capabilities.add.is_none());
    }

    #[test]
    fn extractor_can_match_output_volume_ownership_without_root() {
        let mut config = config();
        config.run_as_user = Some(1000);
        config.run_as_group = Some(2000);
        let job = build_job(&config, Region::Cn, "c", "r", None, None, None).expect("job builds");
        let pod = job.spec.unwrap().template.spec.unwrap();
        let security = pod.containers[0].security_context.as_ref().unwrap();

        assert_eq!(security.run_as_non_root, Some(true));
        assert_eq!(security.run_as_user, Some(1000));
        assert_eq!(security.run_as_group, Some(2000));
        assert_eq!(security.allow_privilege_escalation, Some(false));
        assert_eq!(
            security
                .capabilities
                .as_ref()
                .unwrap()
                .drop
                .as_deref()
                .unwrap(),
            ["ALL"]
        );
    }

    #[test]
    fn host_path_volumes_must_already_exist() {
        let mut config = config();
        config.volume_mounts = Some(vec![KubernetesVolumeMount {
            mount_path: "/app/storage".to_string(),
            pvc: None,
            host_path: Some("/srv/storage".to_string()),
        }]);
        let job = build_job(&config, Region::Cn, "c", "r", None, None, None).expect("job builds");
        let volumes = job.spec.unwrap().template.spec.unwrap().volumes.unwrap();
        let host_path = volumes[0].host_path.as_ref().unwrap();
        assert_eq!(host_path.path, "/srv/storage");
        assert_eq!(host_path.type_.as_deref(), Some("Directory"));
    }

    #[test]
    fn job_metadata_targets_the_configured_namespace() {
        let job = build_job(&config(), Region::Cn, "c", "r", None, None, None).expect("job builds");
        let metadata = &job.metadata;
        assert_eq!(metadata.name.as_deref(), Some("ak-asset-job"));
        assert_eq!(metadata.namespace.as_deref(), Some("ak-asset-storage"));
        assert_eq!(
            metadata.labels.as_ref().unwrap()[MANAGED_BY_LABEL],
            "ak-asset-storage"
        );
        // The label must also reach the Job's pods so cluster-side policy
        // (e.g. NetworkPolicy) can select them.
        assert_eq!(
            job.spec
                .as_ref()
                .unwrap()
                .template
                .metadata
                .as_ref()
                .unwrap()
                .labels
                .as_ref()
                .unwrap()[MANAGED_BY_LABEL],
            "ak-asset-storage"
        );
    }

    #[test]
    fn malformed_env_var_rejects_the_launch() {
        let mut config = config();
        config.env_vars = Some(vec!["MISSING_SEPARATOR".to_string()]);
        let error = build_job(&config, Region::Cn, "c", "r", None, None, None).unwrap_err();
        assert!(error.to_string().contains("MISSING_SEPARATOR"), "{error:?}");
    }

    #[test]
    fn unreconciled_and_active_jobs_count_as_running() {
        let unreconciled: Job = serde_json::from_value(serde_json::json!({
            "metadata": {"name": "j"},
        }))
        .unwrap();
        assert!(job_is_active(&unreconciled));

        let created_not_started: Job = serde_json::from_value(serde_json::json!({
            "metadata": {"name": "j"},
            "status": {"active": null}
        }))
        .unwrap();
        assert!(job_is_active(&created_not_started));

        let running: Job = serde_json::from_value(serde_json::json!({
            "metadata": {"name": "j"},
            "status": {"active": 1, "startTime": "2026-01-01T00:00:00Z"}
        }))
        .unwrap();
        assert!(job_is_active(&running));
    }

    #[test]
    fn only_terminal_conditions_release_the_single_flight_slot() {
        // active already drops to 0 while the last pod is still terminating
        // and the controller has not stamped a terminal condition yet: the
        // Job must keep blocking (reproduced as terminating=1 being deleted).
        let still_settling: Job = serde_json::from_value(serde_json::json!({
            "metadata": {"name": "j"},
            "status": {"active": 0, "startTime": "2026-01-01T00:00:00Z", "succeeded": 1}
        }))
        .unwrap();
        assert!(job_is_active(&still_settling));

        let complete: Job = serde_json::from_value(serde_json::json!({
            "metadata": {"name": "j"},
            "status": {
                "active": 0,
                "startTime": "2026-01-01T00:00:00Z",
                "succeeded": 1,
                "conditions": [{"type": "Complete", "status": "True"}]
            }
        }))
        .unwrap();
        assert!(!job_is_active(&complete));

        let failed: Job = serde_json::from_value(serde_json::json!({
            "metadata": {"name": "j"},
            "status": {
                "active": 0,
                "startTime": "2026-01-01T00:00:00Z",
                "failed": 1,
                "conditions": [{"type": "Failed", "status": "True"}]
            }
        }))
        .unwrap();
        assert!(!job_is_active(&failed));

        // A condition that is present but not True does not count.
        let failure_in_flight: Job = serde_json::from_value(serde_json::json!({
            "metadata": {"name": "j"},
            "status": {
                "active": 0,
                "startTime": "2026-01-01T00:00:00Z",
                "conditions": [{"type": "Failed", "status": "False"}]
            }
        }))
        .unwrap();
        assert!(job_is_active(&failure_in_flight));
    }

    #[test]
    fn status_without_start_time_deserializes_like_the_api_sends_it() {
        // A Job whose pod has not started yet carries no startTime; it must
        // still parse and keep occupying the single-flight slot.
        let job: Job = serde_json::from_value(serde_json::json!({
            "metadata": {"name": "j"},
            "status": {"active": 1}
        }))
        .unwrap();
        let status = job.status.as_ref().unwrap();
        assert_eq!(status.active, Some(1));
        assert!(status.start_time.is_none());
        assert!(job_is_active(&job));
    }

    /// Stateful stand-in for the batch/v1 Jobs endpoints the launcher uses:
    /// it honours the delete UID precondition and records delete bodies.
    #[derive(Default)]
    struct FakeJobs {
        job: Mutex<Option<serde_json::Value>>,
        deletes: Mutex<Vec<serde_json::Value>>,
        next_uid: AtomicUsize,
        /// Simulates a concurrent launch that recreates the Job right after
        /// our delete went through.
        recreate_on_delete: AtomicBool,
    }

    impl FakeJobs {
        fn with_job(job: serde_json::Value) -> Arc<Self> {
            let fake = Arc::new(Self::default());
            *fake.job.lock().unwrap() = Some(job);
            fake
        }

        fn new_uid(&self) -> String {
            format!("uid-{}", self.next_uid.fetch_add(1, Ordering::SeqCst))
        }

        fn finish(&self, condition: &str) {
            self.job.lock().unwrap().as_mut().unwrap()["status"] =
                json!({"conditions": [{"type": condition, "status": "True"}]});
        }

        fn current_uid(&self) -> Option<serde_json::Value> {
            self.job
                .lock()
                .unwrap()
                .as_ref()
                .map(|job| job["metadata"]["uid"].clone())
        }
    }

    fn job_json(uid: &str, conditions: &serde_json::Value) -> serde_json::Value {
        json!({
            "apiVersion": "batch/v1",
            "kind": "Job",
            "metadata": {"name": "ak-asset-job", "namespace": "ak-asset-storage", "uid": uid},
            "status": {"conditions": conditions}
        })
    }

    fn finished_job(uid: &str) -> serde_json::Value {
        job_json(uid, &json!([{"type": "Complete", "status": "True"}]))
    }

    fn api_status(code: StatusCode, reason: &str) -> Response {
        let body = json!({
            "kind": "Status",
            "apiVersion": "v1",
            "metadata": {},
            "status": if code.is_success() { "Success" } else { "Failure" },
            "message": reason,
            "reason": reason,
            "code": code.as_u16(),
        });
        (code, Json(body)).into_response()
    }

    async fn fake_get(State(fake): State<Arc<FakeJobs>>) -> Response {
        let job = fake.job.lock().unwrap().clone();
        job.map_or_else(
            || api_status(StatusCode::NOT_FOUND, "NotFound"),
            |job| Json(job).into_response(),
        )
    }

    async fn fake_create(
        State(fake): State<Arc<FakeJobs>>,
        Json(mut job): Json<serde_json::Value>,
    ) -> Response {
        let mut current = fake.job.lock().unwrap();
        if current.is_some() {
            drop(current);
            return api_status(StatusCode::CONFLICT, "AlreadyExists");
        }
        job["metadata"]["uid"] = json!(fake.new_uid());
        *current = Some(job.clone());
        drop(current);
        (StatusCode::CREATED, Json(job)).into_response()
    }

    async fn fake_delete(
        State(fake): State<Arc<FakeJobs>>,
        Json(params): Json<serde_json::Value>,
    ) -> Response {
        fake.deletes.lock().unwrap().push(params.clone());
        let mut current = fake.job.lock().unwrap();
        let Some(job) = current.as_ref() else {
            drop(current);
            return api_status(StatusCode::NOT_FOUND, "NotFound");
        };
        if params["preconditions"]["uid"] != job["metadata"]["uid"] {
            drop(current);
            return api_status(StatusCode::CONFLICT, "Conflict");
        }
        *current = fake
            .recreate_on_delete
            .load(Ordering::SeqCst)
            .then(|| job_json(&fake.new_uid(), &json!([])));
        drop(current);
        api_status(StatusCode::OK, "Success")
    }

    async fn launcher(fake: Arc<FakeJobs>, config: KubernetesConfig) -> KubernetesClient {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let router = Router::new()
            .route(
                "/apis/batch/v1/namespaces/{namespace}/jobs",
                post(fake_create),
            )
            .route(
                "/apis/batch/v1/namespaces/{namespace}/jobs/{name}",
                get(fake_get).delete(fake_delete),
            )
            .with_state(fake);
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

        let client_config = kube::Config::new(format!("http://{address}").parse().unwrap());
        KubernetesClient {
            client: Client::try_from(client_config).unwrap(),
            config,
        }
    }

    async fn launch(launcher: &KubernetesClient) -> AppResult<String> {
        // Manual Jobs without a queue ID must remain replaceable during a DB outage.
        let pool = sqlx::PgPool::connect_lazy_with(sqlx::postgres::PgConnectOptions::new());
        pool.close().await;
        launch_with_queue(launcher, &Database::from_test_pool(pool)).await
    }

    async fn launch_with_queue(launcher: &KubernetesClient, db: &Database) -> AppResult<String> {
        launcher
            .launch_container(db, "c", "r", Some(("pc", "pr")), None, None)
            .await
    }

    fn version(region: Region, n: u32) -> VersionRow {
        VersionRow {
            id: None,
            region,
            client: format!("client-{n}"),
            res: format!("res-{n}"),
            is_ready: false,
            hot_update_list: "{}".to_owned(),
            asset_mapping_status: AssetMappingStatus::Pending,
        }
    }

    #[sqlx::test]
    async fn regional_jobs_pin_versions_and_deduplicate_submissions(pool: sqlx::PgPool) {
        use Region::{Cn, En, Jp, Kr, Tw};
        let db = Database::from_test_pool(pool);
        for region in [Tw, Kr, Jp, En] {
            let fake = Arc::new(FakeJobs::default());
            let client = launcher(fake.clone(), config()).await;
            let previous = db.create_version(version(region, 1)).await.unwrap();
            let (left, right) = tokio::join!(
                db.publish_version(version(region, 2), Some(previous)),
                db.publish_version(version(region, 2), Some(previous))
            );
            assert_ne!(left.unwrap().is_some(), right.unwrap().is_some());
            assert!(db.claim_torappu_job(&[Cn]).await.unwrap().is_none());
            let request = db.claim_torappu_job(&[region]).await.unwrap().unwrap();
            assert!(db.claim_torappu_job(&[region]).await.unwrap().is_none());
            let name = client.submit_queued(&db, &request).await.unwrap().unwrap();
            assert_eq!(name, "ak-asset-job");
            let job = fake.job.lock().unwrap().clone().unwrap();
            let container = &job["spec"]["template"]["spec"]["containers"][0];
            assert!(container.get("command").is_none());
            assert_eq!(
                container["args"],
                json!([
                    "client-2",
                    "res-2",
                    "--region",
                    region.code(),
                    "-c",
                    "client-1",
                    "-r",
                    "res-1"
                ])
            );

            // Recover a lost create response without running the extraction twice.
            sqlx::query!(
                "UPDATE torappu_jobs SET retry_at = now() WHERE id = $1",
                request.id
            )
            .execute(db.pool())
            .await
            .unwrap();
            dispatch(&db, &client, &[region]).await.unwrap();
            assert_eq!(fake.current_uid(), Some(json!("uid-0")));
            assert!(fake.deletes.lock().unwrap().is_empty());
            assert_eq!(
                sqlx::query_scalar!("SELECT count(*) FROM torappu_jobs")
                    .fetch_one(db.pool())
                    .await
                    .unwrap(),
                Some(0)
            );
        }
    }

    async fn enqueue(db: &Database, region: Region) {
        let previous = db.create_version(version(region, 1)).await.unwrap();
        db.publish_version(version(region, 2), Some(previous))
            .await
            .unwrap();
    }

    /// Simulate a worker stopping after Kubernetes accepts the Job.
    async fn submit_without_ack(db: &Database, client: &KubernetesClient, region: Region) {
        enqueue(db, region).await;
        let request = db.claim_torappu_job(&[region]).await.unwrap().unwrap();
        assert!(client.submit_queued(db, &request).await.unwrap().is_some());
    }

    async fn expire_leases(db: &Database) {
        sqlx::query!("UPDATE torappu_jobs SET retry_at = now()")
            .execute(db.pool())
            .await
            .unwrap();
    }

    #[sqlx::test]
    async fn manual_launch_recovers_a_lost_queue_acknowledgement(pool: sqlx::PgPool) {
        let db = Database::from_test_pool(pool);
        let fake = Arc::new(FakeJobs::default());
        let client = launcher(fake.clone(), config()).await;
        submit_without_ack(&db, &client, Region::Jp).await;
        fake.finish("Complete");
        launch_with_queue(&client, &db).await.unwrap();
        fake.finish("Complete");

        expire_leases(&db).await;
        dispatch(&db, &client, &[Region::Jp]).await.unwrap();
        assert_eq!(fake.current_uid(), Some(json!("uid-1")));
        assert_eq!(fake.deletes.lock().unwrap().len(), 1);
    }

    #[sqlx::test]
    async fn reclaimed_request_cannot_replace_a_later_manual_job(pool: sqlx::PgPool) {
        let db = Database::from_test_pool(pool);
        let fake = Arc::new(FakeJobs::default());
        let client = launcher(fake.clone(), config()).await;
        submit_without_ack(&db, &client, Region::Jp).await;
        fake.finish("Failed");
        expire_leases(&db).await;
        let retry = db.claim_torappu_job(&[Region::Jp]).await.unwrap().unwrap();

        launch_with_queue(&client, &db).await.unwrap();
        fake.finish("Complete");
        assert!(client.submit_queued(&db, &retry).await.unwrap().is_none());
        assert_eq!(fake.current_uid(), Some(json!("uid-1")));
        assert_eq!(fake.deletes.lock().unwrap().len(), 1);

        // The retry may also see an empty slot between deletion and creation.
        *fake.job.lock().unwrap() = None;
        assert!(client.submit_queued(&db, &retry).await.unwrap().is_none());
        assert!(fake.current_uid().is_none());
    }

    #[sqlx::test]
    async fn replacing_a_job_from_a_paused_region_preserves_other_requests(pool: sqlx::PgPool) {
        use Region::{Cn, En, Jp};
        let db = Database::from_test_pool(pool);
        let fake = Arc::new(FakeJobs::default());
        let client = launcher(fake.clone(), config()).await;
        submit_without_ack(&db, &client, Jp).await;
        fake.finish("Complete");
        enqueue(&db, Cn).await;
        enqueue(&db, En).await;

        dispatch(&db, &client, &[Cn]).await.unwrap();
        assert_eq!(fake.current_uid(), Some(json!("uid-1")));
        expire_leases(&db).await;
        let next = db.claim_torappu_job(&[Jp, Cn, En]).await.unwrap().unwrap();
        assert_eq!(next.region, En);
    }

    #[tokio::test]
    async fn failed_acknowledgement_keeps_the_finished_job() {
        let mut old = finished_job("old");
        old["metadata"]["annotations"] = json!({QUEUE_ID: sqlx::types::Uuid::nil().to_string()});
        let fake = FakeJobs::with_job(old);
        let client = launcher(fake.clone(), config()).await;
        assert!(matches!(
            launch(&client).await,
            Err(AppError::ExternalService(_))
        ));
        assert_eq!(fake.current_uid(), Some(json!("old")));
        assert!(fake.deletes.lock().unwrap().is_empty());
    }

    #[sqlx::test]
    async fn queued_android_jobs_wait_for_the_shared_slot(pool: sqlx::PgPool) {
        use Region::{Cn, Jp};
        let db = Database::from_test_pool(pool);
        let fake = FakeJobs::with_job(job_json("manual", &json!([])));
        let client = launcher(fake.clone(), config()).await;
        let regions = [Cn, Jp];
        for region in regions {
            enqueue(&db, region).await;
        }
        dispatch(&db, &client, &regions).await.unwrap();
        assert_eq!(fake.current_uid(), Some(json!("manual")));
        assert!(db.claim_torappu_job(&regions).await.unwrap().is_none());

        *fake.job.lock().unwrap() = Some(finished_job("manual"));
        expire_leases(&db).await;
        dispatch(&db, &client, &regions).await.unwrap();
        let android = fake.job.lock().unwrap().clone().unwrap();
        let container = &android["spec"]["template"]["spec"]["containers"][0];
        assert!(container.get("command").is_none());
        assert_eq!(
            container["args"],
            json!(["client-2", "res-2", "-c", "client-1", "-r", "res-1"])
        );
        dispatch(&db, &client, &regions).await.unwrap();
        assert_eq!(fake.current_uid(), Some(json!("uid-0")));

        *fake.job.lock().unwrap() = Some(finished_job("uid-0"));
        expire_leases(&db).await;
        dispatch(&db, &client, &regions).await.unwrap();
        let jp = fake.job.lock().unwrap().clone().unwrap();
        assert_eq!(
            jp["spec"]["template"]["spec"]["containers"][0]["args"][3],
            "JP"
        );
        assert!(db.claim_torappu_job(&regions).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn launch_replaces_a_finished_job_and_cascades_to_its_pods() {
        let fake = FakeJobs::with_job(finished_job("old"));
        let launcher = launcher(fake.clone(), config()).await;

        assert_eq!(launch(&launcher).await.unwrap(), "ak-asset-job");

        let deletes = fake.deletes.lock().unwrap().clone();
        assert_eq!(deletes.len(), 1, "{deletes:?}");
        assert_eq!(deletes[0]["propagationPolicy"], "Background");
        assert_eq!(deletes[0]["preconditions"]["uid"], "old");
        assert_eq!(fake.current_uid(), Some(json!("uid-0")));
    }

    #[tokio::test]
    async fn launch_refuses_while_the_job_has_no_terminal_condition() {
        let fake = FakeJobs::with_job(job_json("running", &json!([])));
        let launcher = launcher(fake.clone(), config()).await;

        let error = launch(&launcher).await.unwrap_err();
        assert!(matches!(error, AppError::JobAlreadyRunning(_)), "{error:?}");
        assert!(fake.deletes.lock().unwrap().is_empty());
        assert_eq!(fake.current_uid(), Some(json!("running")));
    }

    #[tokio::test]
    async fn config_error_keeps_the_finished_job() {
        let fake = FakeJobs::with_job(finished_job("old"));
        let mut config = config();
        config.env_vars = Some(vec!["MISSING_SEPARATOR".to_string()]);
        let launcher = launcher(fake.clone(), config).await;

        let error = launch(&launcher).await.unwrap_err();
        assert!(error.to_string().contains("MISSING_SEPARATOR"), "{error:?}");
        assert!(fake.deletes.lock().unwrap().is_empty());
        assert_eq!(fake.current_uid(), Some(json!("old")));
    }

    #[tokio::test]
    async fn deletion_wait_yields_to_a_concurrently_recreated_job() {
        let fake = FakeJobs::with_job(finished_job("old"));
        fake.recreate_on_delete.store(true, Ordering::SeqCst);
        let launcher = launcher(fake.clone(), config()).await;

        let started = tokio::time::Instant::now();
        let error = launch(&launcher).await.unwrap_err();
        // The recreated Job carries a new UID, so the wait ends at once and
        // the re-read reports it instead of timing out on the shared name.
        assert!(matches!(error, AppError::JobAlreadyRunning(_)), "{error:?}");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(fake.deletes.lock().unwrap().len(), 1);
    }
}
