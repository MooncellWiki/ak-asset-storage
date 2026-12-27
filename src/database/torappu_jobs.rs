use super::{Database, db_error};
use crate::{AppResult, config::LauncherRegion};
use chrono::{DateTime, Utc};

#[derive(Debug, PartialEq, Eq)]
pub enum Extraction {
    GameData(LauncherRegion),
    Android {
        client: String,
        res: String,
        previous_client: String,
        previous_res: String,
    },
}

#[derive(Debug)]
pub struct TorappuJob {
    pub id: sqlx::types::Uuid,
    pub extraction: Extraction,
    lease: DateTime<Utc>,
}

impl Database {
    /// Claim only the head of a region's queue, even when it is already
    /// leased. CN's versioned Android extractions take priority over `GameData`.
    /// No database connection is held during Kubernetes API calls.
    pub(crate) async fn claim_torappu_job(
        &self,
        region: LauncherRegion,
        gamedata: bool,
    ) -> AppResult<Option<TorappuJob>> {
        let row = sqlx::query!(
            r#"WITH candidate AS (
                SELECT j.id, v.client, v.res, p.client AS previous_client, p.res AS previous_res
                FROM torappu_jobs j
                LEFT JOIN launcher_releases r ON r.id = j.launcher_release_id
                LEFT JOIN versions v ON v.id = j.version_id
                LEFT JOIN versions p ON p.id = j.previous_version_id
                WHERE ($1 = 'CN' AND j.version_id IS NOT NULL) OR ($2 AND r.region = $1)
                ORDER BY j.version_id NULLS LAST, j.launcher_release_id LIMIT 1
            )
            UPDATE torappu_jobs j SET retry_at = now() + interval '2 minutes'
            FROM candidate c WHERE j.id = c.id AND j.retry_at <= now()
            RETURNING j.id, j.retry_at, c.client AS "client?", c.res AS "res?",
              c.previous_client AS "previous_client?", c.previous_res AS "previous_res?""#,
            region.code(),
            gamedata
        )
        .fetch_optional(self.pool())
        .await
        .map_err(db_error)?;
        let Some(row) = row else { return Ok(None) };
        let extraction = match (row.client, row.res, row.previous_client, row.previous_res) {
            (Some(client), Some(res), Some(previous_client), Some(previous_res)) => {
                Extraction::Android {
                    client,
                    res,
                    previous_client,
                    previous_res,
                }
            }
            (None, None, None, None) => Extraction::GameData(region),
            _ => return Err(anyhow::anyhow!("Incomplete Torappu job {}", row.id).into()),
        };
        Ok(Some(TorappuJob {
            id: row.id,
            extraction,
            lease: row.retry_at,
        }))
    }

    pub(crate) async fn acknowledge_torappu_job(&self, job: &TorappuJob) -> AppResult<()> {
        sqlx::query!(
            "DELETE FROM torappu_jobs WHERE id = $1 AND retry_at = $2",
            job.id,
            job.lease
        )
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
