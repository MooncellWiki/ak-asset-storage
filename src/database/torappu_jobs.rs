use super::{Database, db_error};
use crate::{AppResult, config::Region};
use chrono::{DateTime, Utc};
use sqlx::types::Uuid;

#[derive(Debug)]
pub struct TorappuJob {
    pub id: Uuid,
    pub region: Region,
    pub client: String,
    pub res: String,
    pub previous_client: String,
    pub previous_res: String,
    lease: DateTime<Utc>,
}

impl Database {
    /// All Android extractions share the cluster's one allowed Job name.
    /// Select the head before testing its lease so another worker cannot
    /// overtake it while the Kubernetes request is in flight.
    pub(crate) async fn claim_torappu_job(
        &self,
        regions: &[Region],
    ) -> AppResult<Option<TorappuJob>> {
        let codes: Vec<_> = regions.iter().map(|region| region.code()).collect();
        sqlx::query_as!(
            TorappuJob,
            r#"WITH candidate AS (
                SELECT j.id, v.region, v.client, v.res, p.client AS previous_client, p.res AS previous_res
                FROM torappu_jobs j
                JOIN versions v ON v.id = j.version_id
                JOIN versions p ON p.id = j.previous_version_id
                WHERE v.region = ANY($1::text[])
                ORDER BY j.version_id LIMIT 1
            )
            UPDATE torappu_jobs j SET retry_at = now() + interval '2 minutes'
            FROM candidate c WHERE j.id = c.id AND j.retry_at <= now()
            RETURNING j.id, j.retry_at AS lease, c.region AS "region!: Region",
                c.client AS "client!", c.res AS "res!", c.previous_client AS "previous_client!",
                c.previous_res AS "previous_res!""#,
            &codes as &[&str]
        )
        .fetch_optional(self.pool())
        .await
        .map_err(db_error)
    }

    pub(crate) async fn owns_torappu_job(&self, job: &TorappuJob) -> AppResult<bool> {
        sqlx::query_scalar!(
            r#"SELECT EXISTS(
                SELECT FROM torappu_jobs WHERE id = $1 AND retry_at = $2 AND retry_at > now()
            ) AS "owned!""#,
            job.id,
            job.lease
        )
        .fetch_one(self.pool())
        .await
        .map_err(db_error)
    }

    /// The UUID on an accepted Kubernetes Job identifies the submission even
    /// after a different worker has claimed its retry.
    pub(crate) async fn acknowledge_torappu_job(&self, id: Uuid) -> AppResult<()> {
        sqlx::query!("DELETE FROM torappu_jobs WHERE id = $1", id)
            .execute(self.pool())
            .await
            .map_err(db_error)?;
        Ok(())
    }

    pub(crate) async fn defer_torappu_job(&self, job: &TorappuJob) -> AppResult<()> {
        sqlx::query!(
            "UPDATE torappu_jobs SET retry_at = now() + interval '15 seconds'
             WHERE id = $1 AND retry_at = $2",
            job.id,
            job.lease
        )
        .execute(self.pool())
        .await
        .map_err(db_error)?;
        Ok(())
    }
}
