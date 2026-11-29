use crate::support::{
    self, BundleDetails, BundleListResponse, TestEnv, VersionDetails, VersionSummary,
};
use ak_asset_storage::database::row::{AssetMappingStatus, VersionRow};
use std::{collections::HashMap, fs};

#[tokio::test]
#[ignore = "e2e: requires PostgreSQL, RustFS, rc and plocate; see e2e/README.md"]
async fn seed_two_versions_then_query_real_server() {
    let env = TestEnv::bootstrap().await;

    env.run_seed().await;

    let (status, version_list): (_, Vec<VersionSummary>) = env.get_json("/api/v1/version").await;
    assert_eq!(status, axum::http::StatusCode::OK);
    assert_eq!(version_list.len(), env.fixture.versions.len());

    let expected_by_res = env
        .fixture
        .versions
        .iter()
        .map(|version| (version.res_version.as_str(), version))
        .collect::<HashMap<_, _>>();

    for version in &version_list {
        let expected = expected_by_res.get(version.res_version.as_str()).unwrap();
        assert_eq!(version.client_version, expected.client_version);
        assert!(version.is_ready);

        let (status, version_detail): (_, VersionDetails) = env
            .get_json(&format!("/api/v1/version/{}", version.id))
            .await;
        assert_eq!(status, axum::http::StatusCode::OK);
        assert_eq!(version_detail.hot_update_list, expected.hot_update_list);

        let (status, bundles): (_, Vec<BundleDetails>) = env
            .get_json(&format!("/api/v1/version/{}/files", version.id))
            .await;
        assert_eq!(status, axum::http::StatusCode::OK);
        assert_eq!(bundles.len(), expected.bundle_names.len());

        let mut bundle_paths = bundles
            .iter()
            .map(|bundle| bundle.path.clone())
            .collect::<Vec<_>>();
        bundle_paths.sort();
        assert_eq!(bundle_paths, expected.bundle_names);
        assert!(bundle_paths.iter().any(|path| path.contains('#')));
        assert!(bundle_paths.iter().any(|path| path.contains('/')));

        let query_bundles = env
            .get_all_bundle_pages(&format!("version={}", version.id))
            .await;
        assert_eq!(query_bundles.len(), bundles.len());

        for bundle in &query_bundles {
            let (status, detail): (_, BundleDetails) =
                env.get_json(&format!("/api/v1/bundle/{}", bundle.id)).await;
            assert_eq!(status, axum::http::StatusCode::OK);
            assert_eq!(detail.id, bundle.id);
            assert_eq!(detail.path, bundle.path);
            assert_eq!(detail.file_id, bundle.file_id);
            assert_eq!(detail.file_hash, bundle.file_hash);
            assert_eq!(detail.file_size, bundle.file_size);
            assert_eq!(detail.version_id, version.id);
            assert_eq!(detail.version_res, version.res_version);
            assert_eq!(detail.version_client, version.client_version);
            assert!(detail.version_is_ready);
        }
    }

    // The unfiltered dump is rejected; the whole-table invariants are
    // asserted against the database by assert_database_state below.
    let (status, body) = env.get_text("/api/v1/bundle").await;
    assert_eq!(status, axum::http::StatusCode::BAD_REQUEST);
    assert!(body.contains("provide at least one"));

    env.assert_database_state().await;
    env.assert_s3_state().await;

    env.shutdown().await;
}

#[tokio::test]
#[ignore = "e2e: requires PostgreSQL, RustFS, rc and plocate; see e2e/README.md"]
async fn backfills_an_older_version_in_release_order() {
    let env = TestEnv::bootstrap().await;
    let database = support::connect_database().await;
    let older = &env.fixture.versions[0];
    let newer = &env.fixture.versions[1];
    let csv = env.runtime_dir().join("versions.csv");
    // Already archived in this order, even though its resource timestamp is later.
    let first_id = database
        .create_version(VersionRow {
            id: None,
            res: "29-01-01-00-00-00-000001".into(),
            client: "0.7".into(),
            is_ready: true,
            asset_mapping_status: AssetMappingStatus::Pending,
            hot_update_list: r#"{"abInfos":[]}"#.into(),
        })
        .await
        .unwrap();

    fs::write(
        &csv,
        format!("{},{}\n", newer.res_version, newer.client_version),
    )
    .unwrap();
    assert!(env.seed_command(&csv).status().await.unwrap().success());
    let latest_id = database
        .get_latest_version()
        .await
        .unwrap()
        .unwrap()
        .id
        .unwrap();

    let pending_id = database
        .create_version(VersionRow {
            id: None,
            res: "19-04-01-12-34-56-000000".into(),
            client: "0.8.0".into(),
            is_ready: false,
            asset_mapping_status: AssetMappingStatus::Pending,
            hot_update_list: "invalid manifest for an unrelated version".into(),
        })
        .await
        .unwrap();
    let (_, first_page): (_, BundleListResponse) =
        env.get_json("/api/v1/bundle?path=.ab&limit=2").await;

    fs::write(
        &csv,
        format!("{},{}\r\n", older.res_version, older.client_version),
    )
    .unwrap();
    for _ in 0..2 {
        let status = env
            .seed_command(&csv)
            .args(["--backfill", "--before-version-id", &latest_id.to_string()])
            .status()
            .await
            .unwrap();
        assert!(status.success(), "backfill command failed: {status}");
    }

    let (status, versions): (_, Vec<VersionSummary>) = env.get_json("/api/v1/version").await;
    assert_eq!(status, axum::http::StatusCode::OK);
    let [first, historical, latest, pending] = versions.as_slice() else {
        panic!("expected exactly four versions: {versions:?}");
    };
    assert_eq!(first.id, first_id);
    assert_eq!(pending.id, pending_id);
    assert!(!pending.is_ready);
    assert_eq!(historical.res_version, older.res_version);
    assert!(historical.is_ready);
    assert_eq!(latest.id, latest_id);
    assert!(historical.id > latest.id, "the backfill was inserted later");

    for id in [historical.id, latest.id] {
        database
            .set_asset_mapping_status(id, AssetMappingStatus::Ready)
            .await
            .unwrap();
    }
    assert_eq!(
        database.get_latest_version().await.unwrap().unwrap().id,
        Some(pending_id)
    );
    assert_eq!(
        database
            .get_latest_ready_version()
            .await
            .unwrap()
            .unwrap()
            .id,
        Some(latest_id)
    );

    assert_bundle_pages_after_backfill(&env, [(latest, newer), (historical, older)], first_page)
        .await;
    env.shutdown().await;
}

async fn assert_bundle_pages_after_backfill(
    env: &TestEnv,
    versions: [(&VersionSummary, &support::FixtureVersion); 2],
    first_page: BundleListResponse,
) {
    let bundles = env.get_all_bundle_pages("path=.ab").await;
    let expected = versions
        .into_iter()
        .flat_map(|(version, fixture)| {
            fixture
                .bundle_names
                .iter()
                .map(|path| (version.id, path.as_str()))
        })
        .collect::<Vec<_>>();
    let actual = bundles
        .iter()
        .map(|bundle| (bundle.version_id, bundle.path.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(actual, expected);
    let cursor = first_page.next_cursor.unwrap();
    let (_, continued): (_, BundleListResponse) = env
        .get_json(&format!(
            "/api/v1/bundle?path=.ab&limit=200&cursor={cursor}"
        ))
        .await;
    let resumed: Vec<_> = first_page
        .bundles
        .iter()
        .chain(&continued.bundles)
        .map(|b| b.id)
        .collect();
    assert_eq!(resumed, bundles.iter().map(|b| b.id).collect::<Vec<_>>());
    let file = &bundles[0];
    let expected: Vec<_> = bundles
        .iter()
        .filter(|b| b.file_id == file.file_id)
        .map(|b| b.id)
        .collect();
    for filter in [
        format!("file={}", file.file_id),
        format!("hash={}", file.file_hash),
    ] {
        let page = env.get_all_bundle_pages(&filter).await;
        assert_eq!(page.iter().map(|b| b.id).collect::<Vec<_>>(), expected);
    }
}
