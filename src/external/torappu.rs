use crate::AppError;
use crate::{
    AppResult,
    external::{
        secure_fs::SecureDir,
        types::{AssetDirInfo, AssetEntry},
    },
};
use std::path::{Component, Path, PathBuf};

/// Validates a caller-supplied path as a plain relative path below the asset root.
///
/// `Path::join` does not normalize, so `..` segments (which arrive
/// percent-encoded as one route segment) or an absolute path would otherwise
/// escape `asset_base_path`.
pub fn relative_asset_path(path: &str) -> AppResult<&Path> {
    if path.contains('\0') {
        return Err(AppError::InvalidInput(
            "path must not contain NUL characters".to_string(),
        ));
    }
    let candidate = Path::new(path);
    let is_plain = candidate
        .components()
        .all(|component| matches!(component, Component::Normal(_) | Component::CurDir));
    if !is_plain {
        return Err(AppError::InvalidInput(
            "path must be relative and must not contain '..'".to_string(),
        ));
    }
    Ok(candidate)
}

#[derive(Debug, Clone)]
pub struct TorappuClient {
    pub asset_base_path: PathBuf,
}

impl TorappuClient {
    pub fn list_asset(&self, path: &str) -> AppResult<AssetDirInfo> {
        let relative_path = relative_asset_path(path)?;
        let target_path = self.asset_base_path.join(relative_path);
        let assets = SecureDir::new(&self.asset_base_path);
        // A missing/non-directory path is caller input to reject, not an
        // internal failure — the message must guide the caller (model or
        // frontend) to a directory that exists.
        let (metadata, entries) = match assets.read_dir(relative_path) {
            Ok(entries) => entries,
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::NotFound
                        | std::io::ErrorKind::NotADirectory
                        | std::io::ErrorKind::InvalidInput
                        | std::io::ErrorKind::PermissionDenied
                ) =>
            {
                return Err(AppError::InvalidInput(format!(
                    "no directory at {path:?}; list its parent to see valid names"
                )));
            }
            Err(err) => return Err(AppError::Application(err.into())),
        };
        let mut children = entries
            .into_iter()
            .map(|entry| {
                AssetEntry::from_metadata(
                    &target_path.join(entry.name),
                    &self.asset_base_path,
                    &entry.metadata,
                )
            })
            .collect::<AppResult<Vec<_>>>()?;
        children.sort_by(|left, right| left.name.cmp(&right.name));
        let dir = AssetEntry::from_metadata(&target_path, &self.asset_base_path, &metadata)?;
        Ok(AssetDirInfo { dir, children })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_asset_path_accepts_plain_relative_paths() {
        assert!(relative_asset_path("").is_ok());
        assert!(relative_asset_path("raw").is_ok());
        assert!(relative_asset_path("raw/chararts").is_ok());
        assert!(relative_asset_path("./raw").is_ok());
        assert!(relative_asset_path("dir with space/..name").is_ok());
    }

    #[test]
    fn relative_asset_path_rejects_escapes() {
        assert!(relative_asset_path("..").is_err());
        assert!(relative_asset_path("../etc").is_err());
        assert!(relative_asset_path("raw/../../etc").is_err());
        assert!(relative_asset_path("/etc").is_err());
        assert!(relative_asset_path("raw\0").is_err());
    }

    #[test]
    fn list_asset_cannot_leave_the_asset_root() {
        let root = tempdir();
        std::fs::create_dir_all(root.join("assets/raw")).unwrap();
        std::fs::create_dir_all(root.join("secret")).unwrap();
        std::fs::write(root.join("secret/flag"), b"x").unwrap();
        let client = TorappuClient {
            asset_base_path: root.join("assets"),
        };

        let listing = client.list_asset("raw").expect("in-root listing works");
        assert_eq!(listing.dir.path, "raw");

        let err = client.list_asset("../secret").unwrap_err();
        assert!(matches!(err, AppError::InvalidInput(_)), "{err:?}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn list_asset_follows_links_only_inside_the_tree() {
        use std::os::unix::fs::symlink;

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let assets = root.join("assets");
        let outside = root.join("outside");
        for dir in ["raw/audio", "raw/audio_bank", "gamedata/v1/excel"] {
            std::fs::create_dir_all(assets.join(dir)).unwrap();
        }
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(assets.join("raw/audio/clip.mp3"), b"clip").unwrap();
        std::fs::write(assets.join("gamedata/v1/excel/table.json"), b"{}").unwrap();
        symlink(
            "../audio/clip.mp3",
            assets.join("raw/audio_bank/shared.mp3"),
        )
        .unwrap();
        symlink(&outside, assets.join("raw/outside")).unwrap();
        symlink("./v1", assets.join("gamedata/latest")).unwrap();
        let client = TorappuClient {
            asset_base_path: assets.clone(),
        };

        let raw = client.list_asset("raw").expect("ordinary directory works");
        let names = raw
            .children
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["audio", "audio_bank"]);
        let bank = client.list_asset("raw/audio_bank").unwrap();
        assert_eq!(bank.children[0].path, "raw/audio_bank/shared.mp3");
        assert_eq!(bank.children[0].size, 4);
        for path in ["raw/outside", "raw/outside/nested"] {
            let err = client.list_asset(path).unwrap_err();
            assert!(matches!(err, AppError::InvalidInput(_)), "{path}: {err:?}");
        }

        let latest = client
            .list_asset("gamedata/latest/excel")
            .expect("latest alias works");
        assert_eq!(latest.dir.path, "gamedata/latest/excel");
        assert_eq!(latest.children[0].name, "table.json");
        let gamedata = client.list_asset("gamedata").unwrap();
        let alias = gamedata
            .children
            .iter()
            .find(|entry| entry.name == "latest")
            .expect("alias remains visible");
        assert!(alias.is_dir);

        // An escaping or dangling alias hides only itself.
        for target in [outside.as_path(), Path::new("./missing")] {
            std::fs::remove_file(assets.join("gamedata/latest")).unwrap();
            symlink(target, assets.join("gamedata/latest")).unwrap();
            let err = client.list_asset("gamedata/latest").unwrap_err();
            assert!(matches!(err, AppError::InvalidInput(_)), "{err:?}");
            let gamedata = client
                .list_asset("gamedata")
                .expect("other versions stay listed");
            let names = gamedata
                .children
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>();
            assert_eq!(names, ["v1"]);
        }
    }

    fn tempdir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ak-asset-storage-torappu-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
