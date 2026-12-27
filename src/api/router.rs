#![allow(clippy::needless_for_each)]

use crate::api::{
    AppState, embed, handlers, launcher, mcp,
    metrics::McpMetrics,
    middleware::{apply_axum_middleware, serve_asset_dir},
    story_explorer,
};
use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::get};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use std::{path::PathBuf, sync::Arc};
use tracing::info;
use utoipa::OpenApi;
use utoipa_axum::{router::OpenApiRouter, routes};
use utoipa_scalar::{Scalar, Servable};

#[derive(OpenApi)]
#[openapi(
    components(schemas(crate::config::LauncherRegion)),
    tags(
        (name = "version", description = "Version management endpoints"),
        (name = "bundle", description = "Bundle management endpoints"),
        (name = "item", description = "Item demand endpoints"),
        (name = "health", description = "Health check endpoints"),
        (name = "files", description = "File system endpoints"),
        (name = "docker", description = "Docker container management endpoints"),
        (name = "manifest", description = "Manifest browser endpoints"),
        (name = "story", description = "Story resource usage endpoints"),
        (name = "launcher", description = "PC launcher releases and original installation files"),
    ),
)]
pub struct ApiDoc;

pub fn build_router(state: AppState) -> Router {
    let (api_routes, mut openapi) = OpenApiRouter::with_openapi(ApiDoc::openapi())
        .routes(routes!(handlers::ping))
        .routes(routes!(launcher::list_releases))
        .routes(routes!(launcher::get_release))
        .routes(routes!(launcher::list_files))
        .routes(routes!(launcher::diff))
        .routes(routes!(launcher::diff_files))
        .routes(routes!(launcher::manifest))
        .routes(routes!(handlers::health))
        .routes(routes!(handlers::list_asset))
        .route("/files/", get(handlers::list_root_asset))
        .routes(routes!(handlers::search_assets_by_path))
        .routes(routes!(handlers::list_version))
        .routes(routes!(handlers::get_version))
        .routes(routes!(handlers::get_files_by_version))
        .routes(routes!(handlers::get_bundle))
        .routes(routes!(handlers::bundle_history))
        .routes(routes!(handlers::filter_bundle))
        .routes(routes!(handlers::list_manifest_children))
        .routes(routes!(handlers::get_manifest_detail))
        .routes(routes!(handlers::search_manifest))
        .routes(routes!(handlers::get_item_demand))
        .routes(routes!(handlers::get_story_resource_usages))
        .routes(routes!(handlers::list_story_resources))
        .routes(routes!(story_explorer::explore_story_resources))
        .routes(routes!(handlers::launch_container))
        .split_for_parts();

    openapi.paths.paths = openapi
        .paths
        .paths
        .into_iter()
        .map(|(path, item)| (format!("/api/v1{path}"), item))
        .collect::<utoipa::openapi::path::PathsMap<_, _>>();

    let asset_path = PathBuf::from(&state.settings.torappu.asset_base_path);
    let router = Router::new()
        .nest("/api/v1", api_routes)
        .merge(Scalar::with_url("/api/v1/scalar", openapi.clone()))
        .route("/api/v1/openapi.json", get(|| async move { Json(openapi) }))
        .nest_service("/assets", serve_asset_dir(asset_path.clone(), "raw"))
        .nest_service("/gamedata", serve_asset_dir(asset_path, "gamedata"));

    let metrics = state.settings.metrics.enable.then(McpMetrics::new);
    let router = if state.settings.mcp.enable {
        let mcp_server = mcp::AkAssetMcpServer::new(state.clone(), metrics.clone());
        // Host restrictions are enforced by the gateway, not the SDK's
        // default loopback-only allowlist.
        // Read-only tools need no session affinity when requests cross backend replicas.
        let mcp_config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .disable_allowed_hosts();
        let mcp_service = StreamableHttpService::new(
            move || Ok(mcp_server.clone()),
            Arc::new(NeverSessionManager::default()),
            mcp_config,
        );
        info!("MCP endpoint enabled at /mcp");
        router.route_service("/mcp", mcp_service)
    } else {
        router
    };

    if metrics.is_some() {
        info!("Prometheus endpoint enabled at /metrics");
    }
    let router = router
        .route(
            "/metrics",
            get(move || async move {
                // Reserve this path when disabled so the SPA fallback cannot
                // return index.html to a scrape request.
                metrics
                    .as_ref()
                    .map_or_else(|| StatusCode::NOT_FOUND.into_response(), McpMetrics::scrape)
            }),
        )
        .merge(embed::router())
        .with_state(state);

    apply_axum_middleware(router)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::AppSettings, database::launcher::LauncherEntry,
        external::plocate::binaries_available_for_tests,
    };
    use axum::{
        body::{Body, to_bytes},
        http::{Request, header},
        response::Response,
    };
    use serde_json::{Value, json};
    use sqlx::ConnectOptions;
    use tower::ServiceExt;

    async fn mcp_request(router: &Router, method: &str, params: Value) -> Value {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let request = Request::post("/mcp")
            .header(header::HOST, "localhost")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header("mcp-protocol-version", "2025-11-25")
            .body(Body::from(body.to_string()))
            .unwrap();
        request_json(router, request).await
    }

    async fn request_json(router: &Router, request: Request<Body>) -> Value {
        let response = router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        serde_json::from_slice(&body).unwrap()
    }

    async fn scrape(router: Router) -> Response {
        router
            .oneshot(Request::get("/metrics").body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    async fn mcp_test_state(pool: &sqlx::PgPool, temp: &tempfile::TempDir) -> AppState {
        let assets = temp.path().join("assets");
        std::fs::create_dir(&assets).unwrap();
        let mut config: toml::Table = toml::from_str(include_str!("../../example.toml")).unwrap();
        config.remove("metrics");
        let mut settings: AppSettings = config.try_into().unwrap();
        settings.database.uri = pool.connect_options().to_url_lossy().to_string();
        settings.torappu.kubernetes = None;
        settings.torappu.asset_base_path = assets.to_str().unwrap().into();
        settings.torappu.plocate.database_path =
            Some(temp.path().join("plocate.db").to_str().unwrap().into());
        settings.mcp.enable = true;
        AppState::from_settings(Arc::new(settings)).await.unwrap()
    }

    async fn mcp_call(router: &Router, name: &str, arguments: Value) -> Value {
        mcp_request(
            router,
            "tools/call",
            json!({"name": name, "arguments": arguments}),
        )
        .await
    }

    fn mcp_call_json(response: &Value) -> Value {
        assert_eq!(response["result"]["isError"], false, "{response}");
        serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    fn bundle_ids(rows: &Value) -> Vec<i64> {
        rows.as_array()
            .unwrap()
            .iter()
            .map(|b| b["id"].as_i64().unwrap())
            .collect()
    }

    #[sqlx::test(fixtures("bundle_ui"))]
    async fn bundle_history_and_version_search(pool: sqlx::PgPool) {
        if !binaries_available_for_tests() {
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let router = build_router(mcp_test_state(&pool, &temp).await);
        let get = |uri: &str| request_json(&router, Request::get(uri).body(Body::empty()).unwrap());

        // Oldest to newest the files are A, A, B, A. Keep the reversion,
        // the change and the first appearance, excluding the prefixed path.
        assert_eq!(get("/api/v1/version").await.as_array().unwrap().len(), 3);
        assert_eq!(get("/api/v1/version?region=JP").await[0]["id"], 4);
        assert_eq!(bundle_ids(&get("/api/v1/version/4/files").await), [7]);
        assert_eq!(
            bundle_ids(&get("/api/v1/bundle/history?path=a%25_.ab&region=JP").await),
            [7]
        );
        let history = get("/api/v1/bundle/history?path=a%25_.ab").await;
        assert_eq!(bundle_ids(&history), [3, 4, 1]);
        assert_eq!(get("/api/v1/bundle/history?path=missing").await, json!([]));
        let blank = Request::get("/api/v1/bundle/history?path=%20")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            router.clone().oneshot(blank).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );

        // The version search matches literal substrings. Continue the first
        // page with the regular cursor, including the tie on path.
        let url = "/api/v1/bundle?version=1&path=a%25_.ab";
        assert_eq!(bundle_ids(&get(url).await["bundles"]), [3, 4, 5]);
        let first = get(&format!("{url}&limit=1")).await;
        assert_eq!(bundle_ids(&first["bundles"]), [3]);
        let cursor = first["nextCursor"].as_str().unwrap();
        let next = get(&format!("{url}&cursor={cursor}")).await;
        assert_eq!(bundle_ids(&next["bundles"]), [4, 5]);
        assert!(next["nextCursor"].is_null());
        assert_eq!(
            bundle_ids(&get(&format!("{url}&file=2")).await["bundles"]),
            [4]
        );
    }

    #[sqlx::test(fixtures("bundle_ui"))]
    async fn bundle_filters_page_in_release_order_and_match_mcp(pool: sqlx::PgPool) {
        if !binaries_available_for_tests() {
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let router = build_router(mcp_test_state(&pool, &temp).await);
        let get = |uri: &str| request_json(&router, Request::get(uri).body(Body::empty()).unwrap());
        let hash = "a".repeat(64);

        // Page across a path tie and then backfilled releases with higher IDs.
        for (filter, expected) in [
            ("version=1".to_owned(), vec![3, 4, 6, 5]),
            ("version=4&file=1".to_owned(), vec![7]),
            ("path=a%25_.ab".to_owned(), vec![3, 4, 5, 2, 1]),
            ("file=1&path=a%25_.ab".to_owned(), vec![3, 5, 2, 1]),
            (format!("hash={hash}&path=a%25_.ab"), vec![3, 5, 2, 1]),
            (
                format!("version=1&hash={hash}&file=1&path=a%25_.ab"),
                vec![3, 5],
            ),
            (format!("hash={hash}&file=2"), vec![]),
            ("version=3&file=2".to_owned(), vec![]),
        ] {
            let url = format!("/api/v1/bundle?{filter}&limit=1");
            let mut page = get(&url).await;
            let mut ids = bundle_ids(&page["bundles"]);
            assert_eq!(ids.len(), expected.len().min(1), "{filter}");
            while let Some(cursor) = page["nextCursor"].as_str() {
                assert!(ids.len() < expected.len(), "{filter}");
                page = get(&format!("{url}&cursor={cursor}")).await;
                let next = bundle_ids(&page["bundles"]);
                assert_eq!(next.len(), 1, "{filter}");
                ids.extend(next);
            }
            assert_eq!(ids, expected, "{filter}");
        }

        let args = json!({"path": "a%_.ab", "hash": hash, "limit": 2});
        let mcp = mcp_call_json(&mcp_call(&router, "search_bundles", args).await);
        let rest = get(&format!("/api/v1/bundle?path=a%25_.ab&hash={hash}&limit=2")).await;
        assert_eq!(mcp["results"], rest["bundles"]);
        assert_eq!(mcp["truncated"], true);
    }

    #[sqlx::test]
    async fn mcp_lists_pc_launcher_releases_and_files(pool: sqlx::PgPool) {
        if !binaries_available_for_tests() {
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let mut state = mcp_test_state(&pool, &temp).await;
        Arc::make_mut(&mut state.settings).server.host = "https://assets.example.test/".into();
        let db = &state.database;
        let entries = [
            ("a%/client.dll", "1"),
            ("b%/client.dll", "2"),
            ("c/client.dll", "3"),
        ]
        .map(|(path, digest_digit)| LauncherEntry {
            path: path.into(),
            checksum: digest_digit.repeat(32),
            size: 1,
        });
        let newest = db
            .import_launcher_release(
                "79.0.0",
                "2.7.91",
                "https://example.com/files",
                &"1".repeat(32),
                b"manifest",
                &entries,
            )
            .await
            .unwrap();
        let archived = db.claim_launcher_blob(60).await.unwrap().unwrap();
        assert_eq!(archived.checksum, entries[0].checksum);
        let sha256 = format!("1234{}", "0".repeat(60));
        archived.complete(&sha256).await.unwrap();
        // Existing archives can contain worker diagnostics recorded by older versions.
        let failed = db.claim_launcher_blob(60).await.unwrap().unwrap();
        assert_eq!(failed.checksum, entries[1].checksum);
        failed
            .fail("private storage diagnostic", 60, 0)
            .await
            .unwrap();
        let older = db
            .import_launcher_release(
                "9.0.0",
                "2.7.91",
                "https://example.com/files",
                &"2".repeat(32),
                b"manifest",
                &entries[..1],
            )
            .await
            .unwrap();

        let router = build_router(state);
        let list = mcp_request(&router, "tools/list", json!({})).await;
        let tools = list["result"]["tools"].as_array().unwrap();
        for name in ["list_launcher_releases", "list_launcher_files"] {
            assert!(
                tools.iter().any(|tool| tool["name"] == name),
                "missing {name}"
            );
        }

        let releases = |args| mcp_call(&router, "list_launcher_releases", args);
        let first = mcp_call_json(&releases(json!({"limit": 1})).await);
        assert_eq!(first["releases"][0]["id"], newest);
        assert_eq!(first["releases"][0]["archivedFiles"], 1);
        assert_eq!(first["nextBefore"], newest);
        let next =
            mcp_call_json(&releases(json!({"limit": 1, "before": first["nextBefore"]})).await);
        assert_eq!(next["releases"][0]["id"], older);
        assert_eq!(next["nextBefore"], Value::Null);
        let pending = mcp_call_json(&releases(json!({"pending": true})).await);
        assert_eq!(pending["releases"].as_array().unwrap().len(), 1);
        assert_eq!(pending["releases"][0]["id"], newest);

        let files = |args| mcp_call(&router, "list_launcher_files", args);
        let first =
            mcp_call_json(&files(json!({"release_id": newest, "q": "%", "limit": 1})).await);
        assert_eq!(first["files"][0]["path"], entries[0].path);
        assert_eq!(
            first["files"][0]["url"],
            format!(
                "https://assets.example.test/storage/launcher/blobs/12/34/{}",
                "0".repeat(60)
            )
        );
        assert_eq!(first["nextAfter"], entries[0].path);
        let next = mcp_call_json(
            &files(
                json!({"release_id": newest, "q": "%", "limit": 1, "after": first["nextAfter"]}),
            )
            .await,
        );
        assert_eq!(next["files"][0]["path"], entries[1].path);
        assert_eq!(next["files"][0]["lastError"], "Archive attempt failed");
        assert_eq!(next["files"][0]["attempts"], 1);
        assert_eq!(next["files"][0]["retriesExhausted"], true);
        assert!(next["files"][0].get("url").is_none());
        assert_eq!(next["nextAfter"], Value::Null);

        let rest = Request::get(format!("/api/v1/launcher/releases/{newest}/files?q=b"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            request_json(&router, rest).await["files"][0],
            next["files"][0]
        );

        let missing = files(json!({"release_id": i64::MAX})).await;
        assert_eq!(missing["result"]["isError"], true, "{missing}");
    }

    #[sqlx::test]
    async fn regional_releases_are_filterable_and_serve_the_original_manifest(pool: sqlx::PgPool) {
        use crate::{
            config::LauncherRegion, database::launcher::LauncherImport, external::launcher::yostar,
        };
        if !binaries_available_for_tests() {
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let state = mcp_test_state(&pool, &temp).await;
        let raw = br#"{"source":"/game","file":[{"path":"//test","hash":"0","size":"0"}]}"#;
        let (_, entries) = yostar::parse_manifest(raw).unwrap();
        let id = state
            .database
            .import_regional_release(&LauncherImport {
                region: LauncherRegion::En,
                package_version: "043.0.0",
                game_version: "043.0.0",
                file_path: "https://example.com/game",
                backup_file_path: None,
                manifest_md5: &"f".repeat(32),
                raw_manifest: raw,
                entries: &entries,
            })
            .await
            .unwrap();
        let tw_bytes = include_bytes!("../../tests/fixtures/launcher/game_files");
        let tw_entries = crate::external::launcher::parse_manifest(include_str!(
            "../../tests/fixtures/launcher/old.jsonl"
        ))
        .unwrap();
        let tw = state
            .database
            .import_regional_release(&LauncherImport {
                region: LauncherRegion::Tw,
                package_version: "74.0.1",
                game_version: "37.7.41",
                file_path: "https://example.com/tw",
                backup_file_path: None,
                manifest_md5: &"e".repeat(32),
                raw_manifest: tw_bytes,
                entries: &tw_entries,
            })
            .await
            .unwrap();
        let router = build_router(state);
        let req = Request::get("/api/v1/launcher/releases?region=EN")
            .body(Body::empty())
            .unwrap();
        let page = request_json(&router, req).await;
        assert_eq!(page["releases"][0]["region"], "EN");
        assert_eq!(page["releases"][0]["packageVersion"], "043.0.0");
        let kr = mcp_call_json(
            &mcp_call(&router, "list_launcher_releases", json!({"region":"KR"})).await,
        );
        assert_eq!(kr["releases"], json!([]));
        let tw_page = mcp_call_json(
            &mcp_call(&router, "list_launcher_releases", json!({"region":"TW"})).await,
        );
        assert_eq!(tw_page["releases"][0]["id"], tw);
        let req = Request::get(format!("/api/v1/launcher/releases/{tw}/manifest"))
            .body(Body::empty())
            .unwrap();
        let response = router.clone().oneshot(req).await.unwrap();
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/octet-stream"
        );
        assert_eq!(
            response.headers()[header::CONTENT_DISPOSITION],
            "attachment; filename=\"game_files\""
        );
        assert_eq!(
            to_bytes(response.into_body(), 1024).await.unwrap().as_ref(),
            tw_bytes
        );
        let req = Request::get(format!("/api/v1/launcher/releases/{id}/manifest"))
            .body(Body::empty())
            .unwrap();
        let response = router.oneshot(req).await.unwrap();
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        assert_eq!(
            to_bytes(response.into_body(), 1024).await.unwrap().as_ref(),
            raw
        );
    }

    #[sqlx::test]
    async fn mcp_returns_argument_errors_to_the_tool_caller(pool: sqlx::PgPool) {
        if !binaries_available_for_tests() {
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let router = build_router(mcp_test_state(&pool, &temp).await);
        for (tool, args, message) in [
            ("list_launcher_releases", json!({"limit": 0}), "limit"),
            (
                "list_launcher_files",
                json!({"release_id": 1, "limit": 201}),
                "limit",
            ),
            ("search_bundles", json!({}), "provide at least one"),
            ("list_manifest_children", json!({"limit": 0}), "limit"),
            ("search_files", json!({"q": "raw", "limit": 0}), "limit"),
        ] {
            let response = mcp_call(&router, tool, args).await;
            assert_eq!(response["result"]["isError"], true, "{tool}: {response}");
            let text = response["result"]["content"][0]["text"].as_str().unwrap();
            assert!(text.contains(message), "{tool}: {text}");
        }
    }

    #[sqlx::test]
    async fn prometheus_reports_completed_mcp_calls(pool: sqlx::PgPool) {
        if !binaries_available_for_tests() {
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let mut state = mcp_test_state(&pool, &temp).await;
        assert_eq!(
            scrape(build_router(state.clone())).await.status(),
            StatusCode::NOT_FOUND
        );

        Arc::make_mut(&mut state.settings).metrics.enable = true;
        let router = build_router(state.clone());
        let list = mcp_request(&router, "tools/list", json!({})).await;
        assert!(list["result"]["tools"].is_array(), "{list}");

        let success = mcp_call(&router, "list_files", json!({})).await;
        assert_eq!(success["result"]["isError"], false, "{success}");
        let invalid = mcp_call(&router, "list_files", json!({"path": 1})).await;
        assert_eq!(invalid["result"]["isError"], true, "{invalid}");
        let missing = mcp_call(&router, "list_files", json!({"path": "missing"})).await;
        assert_eq!(missing["result"]["isError"], true, "{missing}");
        for name in ["unregistered_tool_1", "unregistered_tool_2"] {
            let unknown = mcp_call(&router, name, json!({})).await;
            assert_eq!(unknown["error"]["code"], -32602, "{unknown}");
        }

        let response = scrape(router).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/plain; version=0.0.4"
        );
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let text = std::str::from_utf8(&body).unwrap();
        let nonzero_counts: Vec<_> = text
            .lines()
            .filter(|line| {
                line.starts_with("ak_asset_storage_mcp_tool_call_duration_seconds_count{")
                    && !line.ends_with(" 0")
            })
            .collect();
        assert_eq!(nonzero_counts.len(), 3, "{nonzero_counts:?}");
        for (tool, result, count) in [
            ("list_files", "success", 1),
            ("list_files", "error", 2),
            ("unknown", "error", 2),
        ] {
            let expected = format!(
                "ak_asset_storage_mcp_tool_call_duration_seconds_count{{result=\"{result}\",tool=\"{tool}\"}} {count}"
            );
            assert!(
                nonzero_counts.contains(&expected.as_str()),
                "{nonzero_counts:?}"
            );
        }

        Arc::make_mut(&mut state.settings).mcp.enable = false;
        let response = scrape(build_router(state)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(to_bytes(response.into_body(), 0).await.unwrap().is_empty());
    }
}
