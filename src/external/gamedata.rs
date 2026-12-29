//! Per-version status of extracted gamedata and each region's `latest` alias.
//!
//! torappu decodes a version's gamedata into
//! `<asset_base>/gamedata/<res_version>/` and writes `.gamedata-ready.json`
//! once every table is written, so that marker — not `versions.is_ready`,
//! which only tracks bundle downloads — says whether the data is complete.
//! `gamedata/latest` is a symlink torappu repoints at the version it is
//! extracting *before* writing the marker, so it can name an unfinished
//! version.

use crate::{
    config::Region,
    external::{secure_fs::SecureDir, torappu::TorappuClient},
    service::story_usage::marker::MARKER_FILE_NAME,
};
use clap::ValueEnum;
use serde::Serialize;
use std::path::{Component, Path, PathBuf};

pub const LATEST_ALIAS: &str = "latest";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GamedataStatus {
    /// The ready marker exists: extraction finished.
    Ready,
    /// The directory exists without the marker: extraction is still
    /// running, or the version was extracted before torappu wrote markers.
    Unmarked,
    /// No gamedata directory for this version.
    Missing,
}

/// A version directory name: exactly one plain path segment, never the
/// floating `latest` alias.
pub(crate) fn is_version_name(name: &str) -> bool {
    let mut components = Path::new(name).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    ) && !name.contains(['/', '\\', '\0'])
        && name != LATEST_ALIAS
}

/// Split only the floating alias at a CN or regional gamedata root.
/// Keep the suffix verbatim: a trailing slash matters to the search index.
pub(super) fn split_latest_alias(path: &str) -> Option<(&str, &str)> {
    let (dir, rest) = path.split_once("/latest")?;
    if !rest.is_empty() && !rest.starts_with('/') {
        return None;
    }
    if dir != "gamedata" {
        let code = dir.strip_prefix("gamedata/")?;
        if Region::from_str(code, false).ok()? == Region::Cn {
            return None;
        }
    }
    Some((dir, rest))
}

impl TorappuClient {
    fn gamedata_root(&self) -> PathBuf {
        self.asset_base_path.join("gamedata")
    }

    /// Blocking: one or two `stat` calls.
    #[must_use]
    pub fn gamedata_status(&self, res_version: &str) -> GamedataStatus {
        if !is_version_name(res_version) {
            return GamedataStatus::Missing;
        }
        let dir = self.gamedata_root().join(res_version);
        if dir.join(MARKER_FILE_NAME).is_file() {
            GamedataStatus::Ready
        } else if dir.is_dir() {
            GamedataStatus::Unmarked
        } else {
            GamedataStatus::Missing
        }
    }

    /// The version directory `gamedata/latest` links to, if it is a symlink
    /// to a sibling version directory (torappu writes `./<res_version>`).
    #[must_use]
    pub fn gamedata_latest_target(&self) -> Option<String> {
        self.latest_target("gamedata")
    }

    fn latest_target(&self, dir: &str) -> Option<String> {
        let target = SecureDir::new(&self.asset_base_path)
            .read_link(&Path::new(dir).join(LATEST_ALIAS))
            .ok()?;
        let sibling = target
            .parent()
            .is_none_or(|parent| parent.as_os_str().is_empty() || parent == Path::new("."));
        let name = target.file_name()?.to_str()?;
        (sibling && is_version_name(name)).then(|| name.to_string())
    }

    /// Resolve the region's latest alias since the index skips symlinks.
    pub fn resolve_search_prefix(&self, prefix: &str) -> Result<String, SearchPrefixError> {
        let plain = Path::new(prefix)
            .components()
            .all(|component| matches!(component, Component::Normal(_)));
        if !plain {
            return Err(SearchPrefixError::NotRelative);
        }
        let Some((dir, rest)) = split_latest_alias(prefix) else {
            return Ok(prefix.to_string());
        };
        let target = self
            .latest_target(dir)
            .ok_or(SearchPrefixError::LatestUnlinked)?;
        Ok(format!("{dir}/{target}{rest}"))
    }
}

/// Why `resolve_search_prefix` rejected a prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchPrefixError {
    /// Absolute, or contains `.`/`..` segments.
    NotRelative,
    /// The requested region's latest alias does not link to a version.
    LatestUnlinked,
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        root: PathBuf,
        client: TorappuClient,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "ak-gamedata-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(root.join("assets/gamedata")).unwrap();
            let client = TorappuClient {
                asset_base_path: root.join("assets"),
            };
            Self { root, client }
        }

        fn write(&self, path: &str, content: &[u8]) -> PathBuf {
            let path = self.client.asset_base_path.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, content).unwrap();
            path
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.root).unwrap();
        }
    }

    #[test]
    fn status_distinguishes_ready_unmarked_and_missing() {
        let fixture = Fixture::new();
        fixture.write("gamedata/v2/.gamedata-ready.json", b"{}");
        fixture.write("gamedata/v1/excel/item_table.json", b"{}");
        assert_eq!(fixture.client.gamedata_status("v2"), GamedataStatus::Ready);
        assert_eq!(
            fixture.client.gamedata_status("v1"),
            GamedataStatus::Unmarked
        );
        assert_eq!(
            fixture.client.gamedata_status("v0"),
            GamedataStatus::Missing
        );
        for invalid in ["", "latest", "..", "v2/excel", "/v2"] {
            assert_eq!(
                fixture.client.gamedata_status(invalid),
                GamedataStatus::Missing,
                "{invalid:?}"
            );
        }
    }

    #[test]
    fn search_resolves_latest_within_the_selected_region() {
        let fixture = Fixture::new();
        for region in ["TW", "JP", "KR", "EN"] {
            let dir = format!("gamedata/{region}");
            fixture.write(&format!("{dir}/v2/excel/test.json"), b"{}");
            std::os::unix::fs::symlink(
                "./v2",
                fixture.client.asset_base_path.join(&dir).join("latest"),
            )
            .unwrap();
            for suffix in ["", "/", "/excel"] {
                assert_eq!(
                    fixture
                        .client
                        .resolve_search_prefix(&format!("{dir}/latest{suffix}")),
                    Ok(format!("{dir}/v2{suffix}"))
                );
            }
        }
        for path in [
            "gamedata/JP/latest_backup/",
            "gamedata/v1/latest/",
            "raw/JP/latest/",
        ] {
            assert_eq!(fixture.client.resolve_search_prefix(path).unwrap(), path);
        }
    }

    #[test]
    fn latest_alias_resolves_only_sibling_version_links() {
        let fixture = Fixture::new();
        let gamedata = fixture.client.asset_base_path.join("gamedata");
        std::fs::create_dir_all(gamedata.join("v2")).unwrap();
        assert_eq!(fixture.client.gamedata_latest_target(), None);
        std::os::unix::fs::symlink("./v2", gamedata.join("latest")).unwrap();
        assert_eq!(
            fixture.client.gamedata_latest_target().as_deref(),
            Some("v2")
        );
        std::fs::remove_file(gamedata.join("latest")).unwrap();
        std::os::unix::fs::symlink("/etc", gamedata.join("latest")).unwrap();
        assert_eq!(fixture.client.gamedata_latest_target(), None);
    }
}
