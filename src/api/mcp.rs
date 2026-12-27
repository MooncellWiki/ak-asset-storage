//! MCP (Model Context Protocol) server: read-only query tools exposing the
//! same data as the REST API (versions, manifest tree, bundles, story
//! resources, extracted asset tree, PC launcher archive) to AI clients over
//! Streamable HTTP at `/mcp`.

use crate::{
    AppError,
    api::{
        cursor::{self, ResourceCursor, UsageCursor},
        error::WebError,
        launcher,
        metrics::McpMetrics,
        state::AppState,
        story,
        utils::escape_like,
    },
    database::{
        bundle::BundleFilter,
        launcher::LauncherFile,
        model::VersionSummary,
        row::{AssetMappingStatus, StoryResourceType, VersionRow},
    },
    external::{
        gamedata::{GamedataStatus, SearchPrefixError},
        s3::launcher_blob_path,
        torappu::TorappuClient,
        types::AssetEntry,
    },
};
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    handler::server::{router::tool::ToolRouter, tool::ToolCallContext, wrapper::Parameters},
    model::{CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorCode},
    schemars::JsonSchema,
    service::RequestContext,
    tool, tool_handler, tool_router,
};
use serde::{Deserialize, Serialize};
use std::{fmt::Write as _, sync::Arc, time::Instant};
use tracing::warn;

const UNKNOWN_TOOL: &str = "unknown";

const INSTRUCTIONS: &str = "\
This server indexes Arknights game assets.
- Every game `version` (a client/res version pair) owns `bundles` (asset
  bundle files identified by path, hash and size) and a manifest tree that
  maps each asset name to the bundle containing it. Not every version has
  an imported manifest yet; `list_versions` (ready_only) shows the status.
- Version-aware tools accept `version_id` or `res_version` and default to
  the latest version whose manifest is imported (status `ready`).
- `search_manifest` finds which bundle contains an asset. Manifest names
  are paths like `arts/characters/char_002_amiya/...`,
  `avg/characters/avg_npc_009`, `avg/images/ac1_0` or
  `audio/sound_beta_2/music/.../m_avg_n_1`; a `#` segment appears in some
  skin names (e.g. `illust_char_002_amiya_epoque#4`).
- Story tools index story scripts: `list_story_resources` lists resources
  of one type (`background`, `image`, `item`, `character`) and
  `get_story_resource_usages` finds the scripts that use one. Always use
  ids exactly as `list_story_resources` returns them: characters are either
  `base#expression` or the body form `base$body`.
- `list_files`/`search_files` browse the extracted asset tree: `raw/`
  holds art and audio (e.g. `raw/char_arts`), `gamedata/<res_version>/`
  the decoded tables. Gamedata repeats once per version, so give
  `search_files` a `path_prefix` such as `gamedata/latest/` or `raw/`.
- File entries carry a public `url`; this server never returns file
  contents. Decoded tables such as `excel/character_table.json` are
  several MB each, so download the `url` and extract the part you need
  (e.g. with jq) instead of loading a whole table into context. Pick a
  version whose `gamedataStatus` is `ready` (`list_versions` with
  `gamedata_ready_only`): `unmarked` versions may be mid-extraction.
- For original PC installation files, get a release id from `list_launcher_releases`,
  then call `list_launcher_files`. Archived files include a download `url`.
- `get_item_demand` looks up demand by Chinese item name (e.g. `固源岩`).
All tools are read-only.";

#[derive(Clone)]
pub struct AkAssetMcpServer {
    state: Arc<AppState>,
    tool_router: Arc<ToolRouter<Self>>,
    metrics: Option<McpMetrics>,
}

impl AkAssetMcpServer {
    pub(super) fn new(state: AppState, metrics: Option<McpMetrics>) -> Self {
        let tool_router = Self::tool_router();
        if let Some(metrics) = &metrics {
            for tool in tool_router.list_all() {
                metrics.initialize_tool(&tool.name);
            }
            metrics.initialize_tool(UNKNOWN_TOOL);
        }
        Self {
            state: Arc::new(state),
            tool_router: Arc::new(tool_router),
            metrics,
        }
    }
}

/// `version_id` wins over `res_version`; when neither is given, tools that
/// need a version fall back to the latest one with an imported manifest.
#[derive(Deserialize, JsonSchema)]
struct VersionSelector {
    /// Numeric version id from `list_versions`; validated against the
    /// database. Takes precedence over `res_version`.
    version_id: Option<i32>,
    /// Resource version string from `list_versions`, e.g. `25-01-01-...`.
    res_version: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ListVersionsParams {
    /// Only include versions whose manifest import finished (status `ready`).
    ready_only: Option<bool>,
    /// Only include versions whose gamedata extraction finished
    /// (`gamedataStatus` `ready`), i.e. complete and safe to download.
    gamedata_ready_only: Option<bool>,
    /// Maximum number of versions returned (1-200, default 50).
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct SearchManifestParams {
    /// Case-insensitive substring of the asset name, e.g. `avg_npc_009` or
    /// `char_002_amiya`.
    q: String,
    #[serde(flatten)]
    version: VersionSelector,
}

#[derive(Deserialize, JsonSchema)]
struct ListManifestChildrenParams {
    /// Parent directory path from a previous `list_manifest_children` or
    /// `search_manifest` result; empty or omitted lists the manifest root.
    dir: Option<String>,
    /// Opaque `next_cursor` from the previous page; keep the directory and version unchanged.
    cursor: Option<String>,
    /// Maximum number of entries returned (1-200, default 50).
    limit: Option<u32>,
    #[serde(flatten)]
    version: VersionSelector,
}

#[derive(Deserialize, JsonSchema)]
struct GetManifestDetailParams {
    /// Full asset name (the `path` field of a `search_manifest` result).
    asset_name: String,
    #[serde(flatten)]
    version: VersionSelector,
}

#[derive(Deserialize, JsonSchema)]
struct SearchBundlesParams {
    /// Substring matched against bundle paths (matched literally).
    path: Option<String>,
    /// Exact bundle file hash.
    hash: Option<String>,
    /// Bundle file id.
    file_id: Option<i32>,
    /// Restrict to this version id. Unlike the other tools, omitting both
    /// `version_id` and `res_version` searches every version — then one of
    /// `path`/`hash`/`file_id` is required.
    version_id: Option<i32>,
    /// Restrict to this res version string; `version_id` wins when both
    /// are given.
    res_version: Option<String>,
    /// Maximum number of bundles returned (1-200, default 50).
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct ListFilesParams {
    /// Directory below the raw asset root, e.g. `raw/char_arts`; empty or
    /// omitted lists the root. Must be relative without `..`.
    path: Option<String>,
    /// Maximum number of entries returned (1-200, default 50).
    limit: Option<u32>,
    /// Opaque `next_cursor` from the previous page; keep the path unchanged.
    cursor: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct SearchFilesParams {
    /// Case-sensitive literal substring of the relative asset path.
    q: String,
    /// Only return paths starting with this literal relative prefix, e.g.
    /// `raw/` or `gamedata/<res_version>/`. `gamedata/latest/` resolves to
    /// the version the latest alias points at.
    path_prefix: Option<String>,
    /// Maximum entries returned (1-200, default 100). No pagination.
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct ListLauncherFilesParams {
    /// Numeric PC release id from `list_launcher_releases`.
    release_id: i64,
    #[serde(flatten)]
    query: launcher::FileQuery,
}

#[derive(Deserialize, JsonSchema)]
struct ListStoryResourcesParams {
    /// Restrict to one resource type: `background`, `image`, `item` or `character`.
    resource_type: Option<String>,
    /// Case-insensitive substring filter on the resource id.
    q: Option<String>,
    /// Opaque cursor from a previous response (`next_cursor`).
    cursor: Option<String>,
    /// Page size (1-200, default 50).
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct GetStoryResourceUsagesParams {
    /// Resource type: `background`, `image`, `item` or `character`.
    resource_type: String,
    /// Exact resource id as returned by `list_story_resources`. Characters
    /// are `base#expression` for one expression or the body form `base$body`
    /// for every expression of the body.
    id: String,
    /// Opaque cursor from a previous response (`next_cursor`).
    cursor: Option<String>,
    /// Page size (1-200, default 50).
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct GetItemDemandParams {
    /// Item name in Chinese, e.g. `固源岩` or `技巧概要·卷3`.
    item_name: String,
}

/// `list_versions` entry: the REST summary plus the gamedata status.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct McpVersionSummary {
    #[serde(flatten)]
    summary: VersionSummary,
    gamedata_status: GamedataStatus,
}

/// Version details for the MCP surface: the REST `hot_update_list` raw
/// string is megabytes, so it is replaced by per-key entry counts.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct McpVersionDetails {
    id: i32,
    client_version: String,
    res_version: String,
    is_ready: bool,
    asset_mapping_status: String,
    /// `ready` once torappu finished extracting this version's gamedata;
    /// `unmarked`: a directory without the ready marker (still extracting,
    /// or extracted before markers existed); `missing`: no directory.
    gamedata_status: GamedataStatus,
    /// Per-key summary of the hot-update list: array values become
    /// `{"count": n}`, scalar values pass through.
    hot_update_summary: Option<serde_json::Value>,
}

/// An asset entry plus its public download URL (files only).
#[derive(Serialize)]
struct McpAssetEntry {
    #[serde(flatten)]
    entry: AssetEntry,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

impl McpAssetEntry {
    fn new(host: &str, entry: AssetEntry) -> Self {
        let url = asset_url(host, &entry.path, entry.is_dir);
        Self { entry, url }
    }
}

#[derive(Serialize)]
struct McpSearchResults {
    results: Vec<McpAssetEntry>,
    truncated: bool,
    /// The prefix actually applied, after resolving `gamedata/latest`.
    #[serde(skip_serializing_if = "Option::is_none")]
    path_prefix: Option<String>,
}

#[derive(Serialize)]
struct McpLauncherFile {
    #[serde(flatten)]
    file: LauncherFile,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct McpLauncherFilePage {
    files: Vec<McpLauncherFile>,
    next_after: Option<String>,
}

/// Wraps an unbounded query result, cutting it at `limit` so a single tool
/// call cannot flood the model context.
#[derive(Serialize)]
struct TruncatedResults<T> {
    results: Vec<T>,
    total: usize,
    truncated: bool,
}

impl<T> TruncatedResults<T> {
    fn new(results: Vec<T>, limit: u32) -> Self {
        let total = results.len();
        Self {
            results: results.into_iter().take(limit as usize).collect(),
            total,
            truncated: total > limit as usize,
        }
    }
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
enum DirectoryScope {
    Files { path: String },
    Manifest { dir: String, version_id: i32 },
}

#[derive(Deserialize, Serialize)]
struct DirectoryCursor {
    scope: DirectoryScope,
    offset: usize,
}

impl cursor::CursorPayload for DirectoryCursor {
    fn is_valid(&self) -> bool {
        let path = match &self.scope {
            DirectoryScope::Files { path } => path,
            DirectoryScope::Manifest { dir, .. } => dir,
        };
        !path.contains('\0')
    }
}

#[derive(Serialize)]
struct DirectoryPage<T> {
    results: Vec<T>,
    total: usize,
    truncated: bool,
    next_cursor: Option<String>,
}

/// Both directory queries already return a deterministically sorted listing.
/// Scope the offset to its directory/version so a cursor cannot silently skip
/// entries in a different listing.
fn directory_page<T>(
    entries: Vec<T>,
    limit: u32,
    cursor_value: Option<&str>,
    scope: DirectoryScope,
) -> Result<DirectoryPage<T>, ErrorData> {
    let after = decode_cursor::<DirectoryCursor>(cursor_value)?;
    let offset = if let Some(after) = after {
        if after.scope != scope {
            return Err(bad_request(
                "cursor does not match this directory or version",
            ));
        }
        after.offset
    } else {
        0
    };
    let total = entries.len();
    if offset > total {
        return Err(bad_request(
            "directory changed or cursor is out of range; restart without cursor",
        ));
    }
    let results: Vec<_> = entries
        .into_iter()
        .skip(offset)
        .take(limit as usize)
        .collect();
    let next_offset = offset + results.len();
    let truncated = next_offset < total;
    let next_cursor = truncated.then(|| {
        cursor::encode(&DirectoryCursor {
            scope,
            offset: next_offset,
        })
    });
    Ok(DirectoryPage {
        results,
        total,
        truncated,
        next_cursor,
    })
}

/// Public URL of an extracted file, following the static routes in
/// `router.rs`: `/assets` serves `raw/` and `/gamedata` serves `gamedata/`.
/// Directories get none — the static routes do not list them.
fn asset_url(host: &str, path: &str, is_dir: bool) -> Option<String> {
    if is_dir {
        return None;
    }
    let (route, rest) = path
        .strip_prefix("raw/")
        .map(|rest| ("assets", rest))
        .or_else(|| {
            path.strip_prefix("gamedata/")
                .map(|rest| ("gamedata", rest))
        })?;
    if rest.is_empty() {
        return None;
    }
    let mut url = format!("{}/{route}", host.trim_end_matches('/'));
    for segment in rest.split('/') {
        url.push('/');
        percent_encode_segment(&mut url, segment);
    }
    Some(url)
}

/// Percent-encodes everything but RFC 3986 unreserved characters, so names
/// such as `illust_char_002_amiya_epoque#4` or `[uc]lua` stay one segment.
fn percent_encode_segment(out: &mut String, segment: &str) {
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
}

/// A `path_prefix` for `search_files`: relative, without `.`/`..` segments.
/// A leading `gamedata/latest` is replaced by the version the alias links
/// to, because the index skips the alias itself.
fn resolve_search_prefix(torappu: &TorappuClient, prefix: &str) -> Result<String, ErrorData> {
    ensure_no_nul("path_prefix", prefix)?;
    torappu
        .resolve_search_prefix(prefix)
        .map_err(|error| match error {
            SearchPrefixError::NotRelative => bad_request(
                "path_prefix must be a relative path such as raw/ or gamedata/<res_version>/ \
                 without . or .. segments",
            ),
            SearchPrefixError::LatestUnlinked => bad_request(
                "gamedata/latest does not link to a version; use gamedata/<res_version>/ \
                 with a res_version from list_versions",
            ),
        })
}

fn join_error(error: tokio::task::JoinError) -> ErrorData {
    mcp_error(&AppError::Application(error.into()))
}

fn mcp_error(error: &AppError) -> ErrorData {
    match error {
        // Rejected input is safe to echo back and recoverable.
        AppError::InvalidInput(message) => bad_request(message.clone()),
        // Both cases are retryable. Expected rejections stay below Sentry's
        // WARN threshold, as they do for HTTP 429.
        AppError::RateLimited(message) => {
            tracing::info!(reason = %message, "MCP tool rate limited");
            ErrorData::new(ErrorCode(-32003), *message, None)
        }
        AppError::Unavailable(message) => {
            warn!(reason = %message, "MCP tool temporarily unavailable");
            ErrorData::new(ErrorCode(-32003), message.clone(), None)
        }
        // Everything else may carry SQL text or internals; log the details
        // and return a fixed message, mirroring the REST error policy.
        other => {
            warn!(error = %other, "MCP tool failed");
            ErrorData::internal_error("internal error".to_string(), None)
        }
    }
}

fn bad_request(message: impl Into<String>) -> ErrorData {
    ErrorData::invalid_params(message.into(), None)
}

/// A tool result the caller can use to correct its arguments and retry.
fn tool_error(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.into())])
}

fn json_result<T: Serialize>(value: T) -> Result<CallToolResult, ErrorData> {
    Ok(CallToolResult::success(vec![ContentBlock::json(value)?]))
}

fn ensure_no_nul(field: &str, value: &str) -> Result<(), ErrorData> {
    if value.contains('\0') {
        return Err(bad_request(format!(
            "{field} must not contain NUL characters"
        )));
    }
    Ok(())
}

fn parse_resource_type(value: &str) -> Result<StoryResourceType, ErrorData> {
    match value {
        "background" => Ok(StoryResourceType::Background),
        "image" => Ok(StoryResourceType::Image),
        "item" => Ok(StoryResourceType::Item),
        "character" => Ok(StoryResourceType::Character),
        _ => Err(bad_request(
            "resource_type must be one of background, image, item, character",
        )),
    }
}

/// A character id that is neither the expression form (`base#expression`)
/// nor the body form (`base$body`) — most likely a manifest-style bare name
/// that will silently match nothing.
fn is_bare_character_id(id: &str) -> bool {
    !id.contains('#') && !id.contains('$')
}

fn decode_cursor<T: for<'de> Deserialize<'de> + cursor::CursorPayload>(
    cursor_value: Option<&str>,
) -> Result<Option<T>, ErrorData> {
    cursor::decode(cursor_value).map_err(|err: WebError| bad_request(err.to_string()))
}

/// The version a selector resolved to.
struct ResolvedVersion {
    id: i32,
    status: AssetMappingStatus,
}

impl ResolvedVersion {
    fn from_row(row: &VersionRow) -> Option<Self> {
        Some(Self {
            id: row.id?,
            status: row.asset_mapping_status,
        })
    }
}

/// Recoverable-miss message for a version selector that matched nothing.
fn version_miss_message(version: &VersionSelector) -> String {
    version.version_id.map_or_else(
        || {
            version.res_version.as_deref().map_or_else(
                || "no version with an imported manifest yet".to_owned(),
                |res_version| {
                    format!("no version with res_version {res_version:?}; call list_versions")
                },
            )
        },
        |id| format!("version {id} not found; call list_versions for ids"),
    )
}

/// `isError` result for a version whose manifest import has not finished.
fn manifest_unready_error(version: &ResolvedVersion) -> Option<CallToolResult> {
    (version.status != AssetMappingStatus::Ready).then(|| {
        tool_error(format!(
            "version {} has no imported manifest yet (status: {}); pick a ready version from list_versions",
            version.id,
            version.status.as_str()
        ))
    })
}

#[tool_router]
impl AkAssetMcpServer {
    /// List game resource versions, newest first, with their numeric id,
    /// client/res version strings, readiness, manifest import status and
    /// gamedata status. Start here to pick a version for other tools; pass
    /// `ready_only` to list only versions with an imported manifest, or
    /// `gamedata_ready_only` for versions whose gamedata extraction finished
    /// (download those files through their `url`).
    #[tool]
    async fn list_versions(
        &self,
        Parameters(params): Parameters<ListVersionsParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let limit = story::page_limit(params.limit).map_err(|error| mcp_error(&error))?;
        let mut versions = self
            .state
            .database
            .query_versions()
            .await
            .map_err(|error| mcp_error(&error))?;
        versions.reverse();
        if params.ready_only.unwrap_or(false) {
            versions.retain(|version| version.asset_mapping_status == "ready");
        }
        let gamedata_ready_only = params.gamedata_ready_only.unwrap_or(false);
        let torappu = self.state.torappu.clone();
        // One or two stats per version; a few hundred versions in total.
        let versions = tokio::task::spawn_blocking(move || {
            let mut versions: Vec<_> = versions
                .into_iter()
                .map(|summary| McpVersionSummary {
                    gamedata_status: torappu.gamedata_status(&summary.res_version),
                    summary,
                })
                .collect();
            if gamedata_ready_only {
                versions.retain(|version| version.gamedata_status == GamedataStatus::Ready);
            }
            versions
        })
        .await
        .map_err(join_error)?;
        json_result(TruncatedResults::new(versions, limit))
    }

    /// Get one version's details, including its gamedata status. The
    /// hot-update list is summarized to per-key entry counts — the raw list
    /// is megabytes. Defaults to the latest version with an imported
    /// manifest.
    #[tool]
    async fn get_version(
        &self,
        Parameters(version): Parameters<VersionSelector>,
    ) -> Result<CallToolResult, ErrorData> {
        let Some(row) = self.fetch_version(&version).await? else {
            return Ok(tool_error(version_miss_message(&version)));
        };
        let Some(id) = row.id else {
            return Err(ErrorData::internal_error(
                "version row without id".to_string(),
                None,
            ));
        };
        json_result(McpVersionDetails {
            id,
            gamedata_status: self.state.torappu.gamedata_status(&row.res),
            client_version: row.client,
            res_version: row.res,
            is_ready: row.is_ready,
            asset_mapping_status: row.asset_mapping_status.as_str().to_string(),
            hot_update_summary: summarize_hot_update_list(&row.hot_update_list),
        })
    }

    /// Search manifest entries by asset name substring and get the bundle
    /// each asset lives in. The primary way to locate an asset. `q` matches
    /// literally; returns at most 200 matches, with `truncated` set when
    /// that cap was hit — refine `q` then.
    #[tool]
    async fn search_manifest(
        &self,
        Parameters(params): Parameters<SearchManifestParams>,
    ) -> Result<CallToolResult, ErrorData> {
        ensure_no_nul("q", &params.q)?;
        let Some(version) = self.resolve_version(&params.version).await? else {
            return Ok(tool_error(version_miss_message(&params.version)));
        };
        if let Some(error) = manifest_unready_error(&version) {
            return Ok(error);
        }
        // One row past the cap as the has-more probe, same trick as the
        // paginated tools.
        let nodes = self
            .state
            .database
            .search_manifest(
                version.id,
                &escape_like(&params.q),
                i64::from(story::MAX_PAGE_LIMIT) + 1,
            )
            .await
            .map_err(|error| mcp_error(&error))?;
        json_result(TruncatedResults::new(nodes, story::MAX_PAGE_LIMIT))
    }

    /// Browse the manifest directory tree one level at a time: given a
    /// directory path, list its files and subdirectories. Pass `next_cursor`
    /// back as `cursor` with the same directory and version to continue.
    #[tool]
    async fn list_manifest_children(
        &self,
        Parameters(params): Parameters<ListManifestChildrenParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let limit = story::page_limit(params.limit).map_err(|error| mcp_error(&error))?;
        let dir = params.dir.unwrap_or_default();
        ensure_no_nul("dir", &dir)?;
        let Some(version) = self.resolve_version(&params.version).await? else {
            return Ok(tool_error(version_miss_message(&params.version)));
        };
        if let Some(error) = manifest_unready_error(&version) {
            return Ok(error);
        }
        let nodes = self
            .state
            .database
            .list_manifest_children(version.id, &dir)
            .await
            .map_err(|error| mcp_error(&error))?;
        json_result(directory_page(
            nodes,
            limit,
            params.cursor.as_deref(),
            DirectoryScope::Manifest {
                dir,
                version_id: version.id,
            },
        )?)
    }

    /// Get one manifest entry: which bundle contains the asset, and that
    /// bundle's size and hash. Use the full asset name (the `path` of a
    /// `search_manifest` result).
    #[tool]
    async fn get_manifest_detail(
        &self,
        Parameters(params): Parameters<GetManifestDetailParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let asset_name = params.asset_name;
        ensure_no_nul("asset_name", &asset_name)?;
        let Some(version) = self.resolve_version(&params.version).await? else {
            return Ok(tool_error(version_miss_message(&params.version)));
        };
        if let Some(error) = manifest_unready_error(&version) {
            return Ok(error);
        }
        let Some(detail) = self
            .state
            .database
            .get_asset_mapping_detail(version.id, &asset_name)
            .await
            .map_err(|error| mcp_error(&error))?
        else {
            return Ok(tool_error(format!(
                "no manifest entry {asset_name:?} in this version; try search_manifest"
            )));
        };
        json_result(detail)
    }

    /// Filter bundles by path substring (matched literally), exact hash,
    /// file id and/or an explicit version, newest version first and then by
    /// path ascending. At least one of `path`, `hash`, `file_id` or
    /// `version_id`/`res_version` is required — omitting the version
    /// searches every version.
    #[tool]
    async fn search_bundles(
        &self,
        Parameters(params): Parameters<SearchBundlesParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let limit = story::page_limit(params.limit).map_err(|error| mcp_error(&error))?;
        if let Some(path) = params.path.as_deref() {
            ensure_no_nul("path", path)?;
        }
        if let Some(hash) = params.hash.as_deref() {
            ensure_no_nul("hash", hash)?;
        }
        let selector = VersionSelector {
            version_id: params.version_id,
            res_version: params.res_version,
        };
        let explicit_version = selector.version_id.is_some() || selector.res_version.is_some();
        let version_filter = if explicit_version {
            let Some(version) = self.resolve_version(&selector).await? else {
                return Ok(tool_error(version_miss_message(&selector)));
            };
            Some(version.id)
        } else {
            None
        };
        // Blank path/hash match everything, so they count as absent
        // (surrounding whitespace is trimmed) — same rule as the REST
        // /bundle endpoint.
        let path_filter = params
            .path
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let hash_filter = params
            .hash
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if version_filter.is_none()
            && path_filter.is_none()
            && hash_filter.is_none()
            && params.file_id.is_none()
        {
            return Err(bad_request(
                "provide at least one of path, hash, file_id or an explicit version; \
                 without a filter every bundle in the database matches",
            ));
        }
        // limit + 1 rows so `truncated` reflects whether more matches exist
        // beyond the page. Use the same query and order as REST /bundle.
        let bundles = self
            .state
            .database
            .query_bundles_with_details_page(
                &BundleFilter {
                    path: path_filter.map(escape_like),
                    hash: hash_filter.map(str::to_string),
                    file: params.file_id,
                    version: version_filter,
                },
                None,
                i64::from(limit) + 1,
            )
            .await
            .map_err(|error| mcp_error(&error))?;
        json_result(TruncatedResults::new(bundles, limit))
    }

    /// List the entries of one directory in the extracted asset tree, e.g.
    /// `raw/char_arts` or `gamedata/latest/excel`. Omit `path` to list the
    /// root. File entries carry a public `url`. Pass `next_cursor` back as
    /// `cursor` with the same path to continue.
    #[tool]
    async fn list_files(
        &self,
        Parameters(params): Parameters<ListFilesParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let limit = story::page_limit(params.limit).map_err(|error| mcp_error(&error))?;
        let path = params.path.unwrap_or_default();
        let dir = self
            .state
            .torappu
            .list_asset(&path)
            .map_err(|error| mcp_error(&error))?;
        let host = &self.state.settings.server.host;
        json_result(directory_page(
            dir.children
                .into_iter()
                .map(|entry| McpAssetEntry::new(host, entry))
                .collect(),
            limit,
            params.cursor.as_deref(),
            DirectoryScope::Files { path },
        )?)
    }

    /// Search extracted assets by relative path substring, at any depth.
    /// Returns results (file entries carry a public `url`) and truncated,
    /// without a total or pagination; narrow `q` or `path_prefix` when
    /// `truncated` is true. Gamedata exists once per version and unscoped
    /// matches come oldest version first, so to search current gamedata
    /// pass `path_prefix` `gamedata/latest/` (or `gamedata/<res_version>/`);
    /// use `raw/` for art and audio.
    #[tool]
    async fn search_files(
        &self,
        Parameters(params): Parameters<SearchFilesParams>,
    ) -> Result<CallToolResult, ErrorData> {
        ensure_no_nul("q", &params.q)?;
        let path_prefix = params
            .path_prefix
            .as_deref()
            .filter(|prefix| !prefix.is_empty())
            .map(|prefix| resolve_search_prefix(&self.state.torappu, prefix))
            .transpose()?;
        // Fail fast when the shared search budget (also used by REST) is
        // exhausted; the permit moves into the blocking task so it is held
        // until the search finishes.
        let permit = self
            .state
            .search_gate
            .try_acquire()
            .map_err(|error| mcp_error(&error))?;
        let index = self.state.plocate.clone();
        let prefix = path_prefix.clone();
        let entries = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            index.search(&params.q, prefix.as_deref(), params.limit)
        })
        .await
        .map_err(join_error)?
        .map_err(|error| mcp_error(&error))?;
        let host = &self.state.settings.server.host;
        json_result(McpSearchResults {
            results: entries
                .results
                .into_iter()
                .map(|entry| McpAssetEntry::new(host, entry))
                .collect(),
            truncated: entries.truncated,
            path_prefix,
        })
    }

    /// List PC launcher releases and archive progress, newest package version first.
    /// Use a release's `id` with `list_launcher_files`. Set `pending` to true for
    /// incomplete releases only. Pass `nextBefore` as `before` with the same filter
    /// to get the next page. The limit is 1-200 (default 100).
    #[tool]
    async fn list_launcher_releases(
        &self,
        Parameters(query): Parameters<launcher::ReleaseQuery>,
    ) -> Result<CallToolResult, ErrorData> {
        let page = launcher::list_releases_page(&self.state.database, query)
            .await
            .map_err(|error| mcp_error(&error))?;
        json_result(page)
    }

    /// List original installation files for one PC launcher release, including
    /// files still being archived. Archived files include a download `url`.
    /// Filter by a literal, case-sensitive path substring `q`. Pass `nextAfter`
    /// as `after` with the same release and filter to get the next page.
    /// The limit is 1-200 (default 100).
    #[tool]
    async fn list_launcher_files(
        &self,
        Parameters(params): Parameters<ListLauncherFilesParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let ListLauncherFilesParams { release_id, query } = params;
        ensure_no_nul("after", query.after.as_deref().unwrap_or_default())?;
        ensure_no_nul("q", query.q.as_deref().unwrap_or_default())?;
        let Some(page) = launcher::list_files_page(&self.state.database, release_id, query)
            .await
            .map_err(|error| mcp_error(&error))?
        else {
            return Ok(tool_error(format!(
                "PC launcher release {release_id} not found; call list_launcher_releases for ids"
            )));
        };

        let host = self.state.settings.server.host.trim_end_matches('/');
        let files = page
            .files
            .into_iter()
            .map(|file| McpLauncherFile {
                url: file
                    .sha256
                    .as_deref()
                    .map(|hash| format!("{host}/storage/{}", launcher_blob_path(hash))),
                file,
            })
            .collect();
        json_result(McpLauncherFilePage {
            files,
            next_after: page.next_after,
        })
    }

    /// List story resources (backgrounds, images, items, characters) with the
    /// number of scripts using each. Characters are listed at body
    /// granularity (`base$body`). Supports cursor pagination.
    #[tool]
    async fn list_story_resources(
        &self,
        Parameters(params): Parameters<ListStoryResourcesParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let resource_type = params
            .resource_type
            .as_deref()
            .map(parse_resource_type)
            .transpose()?;
        let limit = story::page_limit(params.limit).map_err(|error| mcp_error(&error))?;
        if let Some(q) = params.q.as_deref() {
            ensure_no_nul("q", q)?;
        }
        let pattern = params
            .q
            .as_deref()
            .filter(|value| !value.is_empty())
            .map(escape_like);
        let after = decode_cursor::<ResourceCursor>(params.cursor.as_deref())?;
        let response = story::list_story_resources_page(
            &self.state.database,
            resource_type,
            pattern.as_deref(),
            after
                .as_ref()
                .map(|cursor| (cursor.resource_type.as_str(), cursor.resource_id.as_str())),
            limit,
        )
        .await
        .map_err(|error| mcp_error(&error))?;
        json_result(response)
    }

    /// Find the story scripts that use one resource, with display names.
    /// For characters, `base#expression` targets one expression while
    /// `base$body` returns every expression of the body (with a `faces`
    /// list per script). Supports cursor pagination.
    #[tool]
    async fn get_story_resource_usages(
        &self,
        Parameters(params): Parameters<GetStoryResourceUsagesParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let resource_type = parse_resource_type(&params.resource_type)?;
        let limit = story::page_limit(params.limit).map_err(|error| mcp_error(&error))?;
        ensure_no_nul("id", &params.id)?;
        if resource_type == StoryResourceType::Character && is_bare_character_id(&params.id) {
            return Ok(tool_error(format!(
                "{:?} is not a valid character id; use list_story_resources to get the exact id \
                 — characters are either `base#expression` or the body form `base$body`",
                params.id
            )));
        }
        let after = decode_cursor::<UsageCursor>(params.cursor.as_deref())?;
        let after_path = after.as_ref().map(|cursor| cursor.script_path.as_str());
        let response = story::story_resource_usages_page(
            &self.state.database,
            resource_type,
            &params.id,
            after_path,
            limit,
        )
        .await
        .map_err(|error| mcp_error(&error))?;
        json_result(response)
    }

    /// Get the aggregated demand for one item across game systems (returned
    /// as the stored JSON document).
    #[tool]
    async fn get_item_demand(
        &self,
        Parameters(params): Parameters<GetItemDemandParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let item_name = params.item_name;
        ensure_no_nul("item_name", &item_name)?;
        let Some(usage) = self
            .state
            .database
            .query_usage_by_item_name(&item_name)
            .await
            .map_err(|error| mcp_error(&error))?
        else {
            return Ok(tool_error(format!("no demand data for item {item_name:?}")));
        };
        serde_json::from_str::<serde_json::Value>(&usage).map_or_else(
            |_| Ok(CallToolResult::success(vec![ContentBlock::text(usage)])),
            json_result,
        )
    }

    /// Fetches the selected version row: by id, by res version, or the
    /// latest one with an imported manifest. `None` means the selector
    /// matched nothing (recoverable).
    async fn fetch_version(
        &self,
        version: &VersionSelector,
    ) -> Result<Option<VersionRow>, ErrorData> {
        if let Some(id) = version.version_id {
            return self
                .state
                .database
                .get_version_by_id(id)
                .await
                // MCP gamedata status and manifest lookup use the CN tree.
                .map(|version| version.filter(|row| row.region == crate::config::Region::Cn))
                .map_err(|error| mcp_error(&error));
        }
        if let Some(res_version) = version.res_version.as_deref() {
            ensure_no_nul("res_version", res_version)?;
            return self
                .state
                .database
                .get_version_by_res(crate::config::Region::Cn, res_version)
                .await
                .map_err(|error| mcp_error(&error));
        }
        self.state
            .database
            .get_latest_ready_version()
            .await
            .map_err(|error| mcp_error(&error))
    }

    /// Like `fetch_version`, reduced to what version-scoped queries need.
    async fn resolve_version(
        &self,
        version: &VersionSelector,
    ) -> Result<Option<ResolvedVersion>, ErrorData> {
        Ok(self
            .fetch_version(version)
            .await?
            .as_ref()
            .and_then(ResolvedVersion::from_row))
    }
}

/// Reduces the raw hot-update list JSON to per-key entry counts (arrays) and
/// pass-through scalars; `None` when the stored value is not a JSON object.
fn summarize_hot_update_list(raw: &str) -> Option<serde_json::Value> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let serde_json::Value::Object(map) = value else {
        return None;
    };
    let mut summary = serde_json::Map::new();
    for (key, value) in map {
        let value = match value {
            serde_json::Value::Array(items) => serde_json::json!({ "count": items.len() }),
            other => other,
        };
        summary.insert(key, value);
    }
    Some(serde_json::Value::Object(summary))
}

#[expect(
    clippy::unused_async_trait_impl,
    reason = "rmcp's tool_handler macro generates async trait methods without await"
)]
#[tool_handler(router = self.tool_router)]
impl ServerHandler for AkAssetMcpServer {
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let tool = self.tool_router.get(&request.name);
        let started = Instant::now();
        let response = match self
            .tool_router
            .call(ToolCallContext::new(self, request, context))
            .await
        {
            // The router also uses INVALID_PARAMS for unknown tools, a protocol error.
            Err(error) if tool.is_some() && error.code == ErrorCode::INVALID_PARAMS => {
                Ok(tool_error(error.message).into())
            }
            response => response,
        };
        let Some(metrics) = &self.metrics else {
            return response;
        };
        let success = match &response {
            Ok(CallToolResponse::Complete(result)) => result.is_error != Some(true),
            Err(_) => false,
            // An intermediate result has not completed the call.
            _ => return response,
        };
        metrics.observe(
            tool.map_or(UNKNOWN_TOOL, |tool| tool.name.as_ref()),
            success,
            started.elapsed(),
        );
        response
    }

    fn get_info(&self) -> rmcp::model::ServerConfig {
        rmcp::model::ServerConfig::new(
            rmcp::model::ServerCapabilities::builder()
                .enable_tools()
                .build(),
        )
        // `from_build_env` reports rmcp's own crate name, since the env!
        // lookups are compiled inside that crate.
        .with_server_info(rmcp::model::Implementation::new(
            "ak-asset-storage",
            env!("CARGO_PKG_VERSION"),
        ))
        .with_instructions(INSTRUCTIONS.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_resource_type_accepts_known_types_only() {
        assert!(matches!(
            parse_resource_type("background").expect("background"),
            StoryResourceType::Background
        ));
        assert!(matches!(
            parse_resource_type("character").expect("character"),
            StoryResourceType::Character
        ));
        assert!(parse_resource_type("Background").is_err());
        assert!(parse_resource_type("audio").is_err());
    }

    #[test]
    fn mcp_error_only_marks_transient_conditions_retryable() {
        let busy = mcp_error(&AppError::RateLimited("search capacity is busy"));
        assert_eq!(busy.code, ErrorCode(-32003));
        assert_eq!(busy.message, "search capacity is busy");

        let unavailable = mcp_error(&AppError::Unavailable("index not ready".into()));
        assert_eq!(unavailable.code, ErrorCode(-32003));
        assert_eq!(unavailable.message, "index not ready");

        // Database/upstream failures are `ExternalService`; they must keep
        // the fixed internal-error reply, not the retryable search hint.
        let database = mcp_error(&AppError::ExternalService(anyhow::anyhow!(
            "relation \"versions\" does not exist"
        )));
        assert_eq!(database.code, ErrorCode::INTERNAL_ERROR);
        assert_eq!(database.message, "internal error");
    }

    #[test]
    fn truncated_results_reports_cut() {
        let results = TruncatedResults::new(vec![1, 2, 3], 2);
        assert_eq!(results.results, vec![1, 2]);
        assert_eq!(results.total, 3);
        assert!(results.truncated);

        let results = TruncatedResults::new(vec![1], 2);
        assert_eq!(results.results, vec![1]);
        assert!(!results.truncated);
    }

    #[test]
    fn directory_pages_visit_every_entry_once() {
        for manifest in [false, true] {
            for total in [0, 200, 201, 400, 401] {
                let mut cursor = None;
                let mut visited = Vec::new();
                loop {
                    let scope = if manifest {
                        DirectoryScope::Manifest {
                            dir: "chararts".into(),
                            version_id: 1,
                        }
                    } else {
                        DirectoryScope::Files {
                            path: "raw/char_arts".into(),
                        }
                    };
                    let page = directory_page((0..total).collect(), 200, cursor.as_deref(), scope)
                        .expect("valid page");
                    assert_eq!(page.total, total);
                    assert!(page.results.len() <= 200);
                    visited.extend(page.results);
                    assert_eq!(page.truncated, visited.len() < total);
                    assert_eq!(page.next_cursor.is_some(), page.truncated);
                    cursor = page.next_cursor;
                    if cursor.is_none() {
                        break;
                    }
                    assert!(!visited.is_empty());
                }
                assert_eq!(visited, (0..total).collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn directory_pages_reject_invalid_or_mismatched_cursors() {
        let scope = || DirectoryScope::Manifest {
            dir: "chararts".into(),
            version_id: 1,
        };
        let first = directory_page(vec![1, 2], 1, None, scope()).expect("first page");
        for other_scope in [
            DirectoryScope::Manifest {
                dir: "other".into(),
                version_id: 1,
            },
            DirectoryScope::Manifest {
                dir: "chararts".into(),
                version_id: 2,
            },
            DirectoryScope::Files {
                path: "chararts".into(),
            },
        ] {
            assert!(
                directory_page(vec![1, 2], 1, first.next_cursor.as_deref(), other_scope).is_err()
            );
        }
        assert!(directory_page(vec![1, 2], 1, Some("invalid!"), scope()).is_err());
        let out_of_range = cursor::encode(&DirectoryCursor {
            scope: scope(),
            offset: usize::MAX,
        });
        assert!(directory_page(vec![1, 2], 1, Some(&out_of_range), scope()).is_err());
    }

    #[test]
    fn version_selector_flattens_into_tool_arguments() {
        let params: SearchManifestParams = serde_json::from_value(serde_json::json!({
            "q": "avg_npc_009",
            "res_version": "25-01-01-10-00-00-000000"
        }))
        .expect("flatten");
        assert_eq!(params.q, "avg_npc_009");
        assert_eq!(
            params.version.res_version.as_deref(),
            Some("25-01-01-10-00-00-000000")
        );
        assert!(params.version.version_id.is_none());
    }

    #[test]
    fn search_bundles_params_take_top_level_version_fields() {
        let params: SearchBundlesParams = serde_json::from_value(serde_json::json!({
            "path": "ab_avg",
            "version_id": 7
        }))
        .expect("top-level version fields");
        assert_eq!(params.version_id, Some(7));
        assert!(params.res_version.is_none());
        assert_eq!(params.path.as_deref(), Some("ab_avg"));
    }

    #[test]
    fn bare_character_ids_are_flagged() {
        assert!(is_bare_character_id("avg_npc_009"));
        assert!(!is_bare_character_id("avg_npc_009#avg_npc_009"));
        assert!(!is_bare_character_id("avg_npc_009$body"));
    }

    #[test]
    fn hot_update_summary_counts_arrays_and_keeps_scalars() {
        let summary = summarize_hot_update_list(
            r#"{"abInfos":[{"a":1},{"a":2}],"packInfos":[1],"versionId":"25-01-01","time":1}"#,
        )
        .expect("parses");
        assert_eq!(
            summary,
            serde_json::json!({
                "abInfos": {"count": 2},
                "packInfos": {"count": 1},
                "versionId": "25-01-01",
                "time": 1
            })
        );
        assert!(summarize_hot_update_list("[]").is_none());
        assert!(summarize_hot_update_list("not json").is_none());
    }

    #[test]
    fn miss_messages_point_at_list_versions() {
        let message = version_miss_message(&VersionSelector {
            version_id: Some(42),
            res_version: None,
        });
        assert!(message.contains("42"), "{message}");
        assert!(message.contains("list_versions"), "{message}");

        let message = version_miss_message(&VersionSelector {
            version_id: None,
            res_version: Some("bogus".to_string()),
        });
        assert!(message.contains("bogus"), "{message}");

        let message = version_miss_message(&VersionSelector {
            version_id: None,
            res_version: None,
        });
        assert!(message.contains("imported manifest"), "{message}");
    }

    #[test]
    fn asset_urls_follow_static_routes_and_encode_segments() {
        let host = "https://torappu.prts.wiki/";
        assert_eq!(
            asset_url(
                host,
                "raw/char_arts/illust_char_002_amiya_epoque#4.png",
                false
            )
            .as_deref(),
            Some("https://torappu.prts.wiki/assets/char_arts/illust_char_002_amiya_epoque%234.png")
        );
        assert_eq!(
            asset_url(host, "gamedata/26-10-14/[uc]lua/a b+c.lua", false).as_deref(),
            Some("https://torappu.prts.wiki/gamedata/26-10-14/%5Buc%5Dlua/a%20b%2Bc.lua")
        );
        assert_eq!(
            asset_url(host, "raw/audio/语音.mp3", false).as_deref(),
            Some("https://torappu.prts.wiki/assets/audio/%E8%AF%AD%E9%9F%B3.mp3")
        );
        assert!(
            asset_url(host, "raw/char_arts", true).is_none(),
            "directories"
        );
        assert!(asset_url(host, "raw/", false).is_none());
        assert!(
            asset_url(host, "assetbundle/x.ab", false).is_none(),
            "not served"
        );
    }

    #[test]
    fn mcp_asset_entries_add_url_next_to_entry_fields() {
        let entry = AssetEntry {
            name: "a.png".to_string(),
            path: "raw/a.png".to_string(),
            size: 1,
            create_at: String::new(),
            modified_at: String::new(),
            is_dir: false,
        };
        let json = serde_json::to_value(McpAssetEntry::new("http://h", entry.clone())).unwrap();
        assert_eq!(json["path"], "raw/a.png");
        assert_eq!(json["url"], "http://h/assets/a.png");
        let dir = AssetEntry {
            is_dir: true,
            ..entry
        };
        let json = serde_json::to_value(McpAssetEntry::new("http://h", dir)).unwrap();
        assert!(json.get("url").is_none());
    }

    #[test]
    fn version_summaries_gain_gamedata_status() {
        let json = serde_json::to_value(McpVersionSummary {
            summary: VersionSummary {
                id: 1,
                client_version: "2.7.81".to_string(),
                res_version: "26-10-14".to_string(),
                is_ready: true,
                asset_mapping_status: "ready".to_string(),
            },
            gamedata_status: GamedataStatus::Unmarked,
        })
        .unwrap();
        assert_eq!(json["resVersion"], "26-10-14");
        assert_eq!(json["gamedataStatus"], "unmarked");
    }

    struct GamedataFixture {
        root: std::path::PathBuf,
        torappu: TorappuClient,
    }

    impl GamedataFixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "ak-mcp-gamedata-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            let torappu = TorappuClient {
                asset_base_path: root.join("assets"),
            };
            let write = |path: &str, content: &str| {
                let path = torappu.asset_base_path.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, content).unwrap();
            };
            write(
                "gamedata/v1/.gamedata-ready.json",
                r#"{"schema_version":1}"#,
            );
            std::os::unix::fs::symlink("./v1", torappu.asset_base_path.join("gamedata/latest"))
                .unwrap();
            Self { root, torappu }
        }
    }

    impl Drop for GamedataFixture {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.root).unwrap();
        }
    }

    #[test]
    fn search_prefixes_resolve_the_latest_alias() {
        let fixture = GamedataFixture::new();
        let resolve = |prefix| resolve_search_prefix(&fixture.torappu, prefix);
        assert_eq!(resolve("raw/").unwrap(), "raw/");
        assert_eq!(resolve("gamedata/latest/").unwrap(), "gamedata/v1/");
        assert_eq!(resolve("gamedata/latest").unwrap(), "gamedata/v1");
        assert_eq!(
            resolve("gamedata/latest/excel").unwrap(),
            "gamedata/v1/excel"
        );
        assert_eq!(
            resolve("gamedata/latest_backup/").unwrap(),
            "gamedata/latest_backup/",
            "only the alias segment itself is replaced"
        );
        for invalid in ["../secret", "/etc", "./raw", "raw/../gamedata", "raw\0"] {
            assert!(resolve(invalid).is_err(), "{invalid:?}");
        }
        std::fs::remove_file(fixture.torappu.asset_base_path.join("gamedata/latest")).unwrap();
        assert!(resolve("gamedata/latest/").is_err());
    }
}
