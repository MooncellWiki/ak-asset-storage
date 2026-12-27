use crate::{
    AppError, AppResult,
    api::{
        AppState,
        error::{WebError, WebResult},
        middleware::Uncompressed,
    },
    config::LauncherRegion,
    database::{
        Database,
        launcher::{LauncherDiff, LauncherFile, LauncherRelease},
    },
};
use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::header,
    response::{IntoResponse, Response},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

#[derive(Debug, Deserialize, IntoParams, JsonSchema)]
pub struct ReleaseQuery {
    /// Restrict to one PC region (CN, TW, KR, JP or EN).
    pub region: Option<LauncherRegion>,
    pub before: Option<i64>,
    pub limit: Option<u32>,
    /// Only include releases whose archive is incomplete.
    pub pending: Option<bool>,
}

#[derive(Debug, Deserialize, IntoParams, JsonSchema)]
pub struct FileQuery {
    /// Return paths strictly after this path (the previous nextAfter).
    pub after: Option<String>,
    /// Literal, case-sensitive path substring.
    pub q: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct DiffQuery {
    pub from: i64,
    pub to: i64,
    pub after: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct DiffFilesQuery {
    pub from: i64,
    pub to: i64,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReleasePage {
    pub releases: Vec<LauncherRelease>,
    pub next_before: Option<i64>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilePage {
    pub files: Vec<LauncherFile>,
    pub next_after: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiffPage {
    pub changes: Vec<LauncherDiff>,
    pub next_after: Option<String>,
}

fn page_limit(limit: Option<u32>) -> AppResult<usize> {
    let limit = limit.unwrap_or(100);
    if !(1..=200).contains(&limit) {
        return Err(AppError::InvalidInput(
            "limit must be between 1 and 200".into(),
        ));
    }
    Ok(limit as usize)
}

/// Existence only: the progress view aggregates every entry of a release.
async fn require_release(state: &AppState, id: i64) -> WebResult<()> {
    if state.database.launcher_release_id_exists(id).await? {
        Ok(())
    } else {
        Err(WebError::NotFound)
    }
}

#[utoipa::path(get, path = "/launcher/releases", tag = "launcher", params(ReleaseQuery), responses((status = 200, body = ReleasePage), (status = 400)))]
pub async fn list_releases(
    State(state): State<AppState>,
    Query(query): Query<ReleaseQuery>,
) -> WebResult<Json<ReleasePage>> {
    Ok(Json(list_releases_page(&state.database, query).await?))
}

pub(super) async fn list_releases_page(
    database: &Database,
    query: ReleaseQuery,
) -> AppResult<ReleasePage> {
    let limit = page_limit(query.limit)?;
    let mut releases = database
        .list_regional_releases(
            query.region,
            query.before,
            query.pending.unwrap_or(false),
            i64::try_from(limit + 1).unwrap_or(201),
        )
        .await?;
    let next_before = (releases.len() > limit).then(|| releases[limit - 1].id);
    releases.truncate(limit);
    Ok(ReleasePage {
        releases,
        next_before,
    })
}

#[utoipa::path(get, path = "/launcher/releases/{id}", tag = "launcher", responses((status = 200, body = LauncherRelease), (status = 404)))]
pub async fn get_release(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> WebResult<Json<LauncherRelease>> {
    state
        .database
        .get_launcher_release(id)
        .await?
        .map(Json)
        .ok_or(WebError::NotFound)
}

#[utoipa::path(get, path = "/launcher/releases/{id}/files", tag = "launcher", params(FileQuery), responses((status = 200, body = FilePage), (status = 400), (status = 404)))]
pub async fn list_files(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<FileQuery>,
) -> WebResult<Json<FilePage>> {
    list_files_page(&state.database, id, query)
        .await?
        .map(Json)
        .ok_or(WebError::NotFound)
}

pub(super) async fn list_files_page(
    database: &Database,
    id: i64,
    query: FileQuery,
) -> AppResult<Option<FilePage>> {
    let limit = page_limit(query.limit)?;
    if !database.launcher_release_id_exists(id).await? {
        return Ok(None);
    }
    let mut files = database
        .launcher_files(
            id,
            query.after.as_deref().unwrap_or(""),
            query.q.as_deref().unwrap_or(""),
            i64::try_from(limit + 1).unwrap_or(201),
        )
        .await?;
    let next_after = (files.len() > limit).then(|| files[limit - 1].path.clone());
    files.truncate(limit);
    Ok(Some(FilePage { files, next_after }))
}

#[utoipa::path(get, path = "/launcher/diff", tag = "launcher", params(DiffQuery), responses((status = 200, body = DiffPage), (status = 400), (status = 404)))]
pub async fn diff(
    State(state): State<AppState>,
    Query(query): Query<DiffQuery>,
) -> WebResult<Json<DiffPage>> {
    let limit = page_limit(query.limit)?;
    require_release(&state, query.from).await?;
    require_release(&state, query.to).await?;
    let mut changes = state
        .database
        .launcher_diff(
            query.from,
            query.to,
            query.after.as_deref().unwrap_or(""),
            i64::try_from(limit + 1).unwrap_or(201),
        )
        .await?;
    let next_after = (changes.len() > limit).then(|| changes[limit - 1].path.clone());
    changes.truncate(limit);
    Ok(Json(DiffPage {
        changes,
        next_after,
    }))
}

/// Compare all files in a pair of launcher manifests, including unchanged paths.
#[utoipa::path(get, path = "/launcher/diff/files", tag = "launcher", params(DiffFilesQuery), responses((status = 200, body = [LauncherDiff]), (status = 404)))]
pub async fn diff_files(
    State(state): State<AppState>,
    Query(query): Query<DiffFilesQuery>,
) -> WebResult<Json<Vec<LauncherDiff>>> {
    require_release(&state, query.from).await?;
    require_release(&state, query.to).await?;
    Ok(Json(
        state
            .database
            .launcher_diff_files(query.from, query.to)
            .await?,
    ))
}

#[utoipa::path(get, path = "/launcher/releases/{id}/manifest", tag = "launcher", responses((status = 200, description = "Original CN/TW game_files or Yostar JSON manifest"), (status = 404)))]
pub async fn manifest(State(state): State<AppState>, Path(id): Path<i64>) -> WebResult<Response> {
    let (region, bytes) = state
        .database
        .launcher_manifest_download(id)
        .await?
        .ok_or(WebError::NotFound)?;
    let (mime, disposition) = if matches!(region.as_str(), "CN" | "TW") {
        (
            "application/octet-stream",
            "attachment; filename=\"game_files\"",
        )
    } else {
        ("application/json", "attachment; filename=\"manifest.json\"")
    };
    Ok((
        Extension(Uncompressed),
        [
            (header::CONTENT_TYPE, mime),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        bytes,
    )
        .into_response())
}
