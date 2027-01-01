//! Read access to the extractor-writable asset tree that cannot leave it.
//!
//! The configured root is trusted: an operator-chosen path or mount, which may
//! itself be reached through symlinks. Everything below it is written by the
//! extractor Job. Paths are resolved by `cap-std` against a handle on the
//! root, so symlinks inside the tree work (the audio bank links to shared
//! clips, and `gamedata/latest` names the current version), while a link that
//! is absolute or climbs out of the root is refused, even one swapped in
//! during a lookup. On Linux the kernel enforces this with
//! `openat2(RESOLVE_BENEATH)`. Only regular files and directories are exposed:
//! metadata and listings refuse anything else from its `stat`, and
//! [`OpenSecureDir::open_file`] returns only a file whose opened handle is a
//! regular file. A special file swapped in between that `stat` and the open
//! can still be opened briefly (without blocking, on Unix) before the handle
//! check refuses it.

use cap_std::{
    ambient_authority,
    fs::{Dir, Metadata, OpenOptions},
};
use std::{
    ffi::OsString,
    fs::File,
    io,
    path::{Component, Path, PathBuf},
    time::SystemTime,
};
use tracing::debug;

/// An asset tree below a trusted root. Every lookup reopens the root path,
/// so a remounted volume is picked up without a restart.
#[derive(Clone, Debug)]
pub struct SecureDir {
    root: PathBuf,
}

/// A [`SecureDir`] whose root is open, for several lookups in one tree.
#[derive(Debug)]
pub struct OpenSecureDir {
    dir: Dir,
}

/// The metadata callers need from a regular file or directory.
#[derive(Clone, Copy, Debug)]
pub struct AssetMetadata {
    pub is_dir: bool,
    pub len: u64,
    pub modified: SystemTime,
    /// `None` where the filesystem (e.g. SSHFS) records no creation time.
    pub created: Option<SystemTime>,
}

/// A listed regular file or directory; a link carries its target's metadata.
#[derive(Debug)]
pub struct SecureEntry {
    pub name: OsString,
    pub metadata: AssetMetadata,
}

impl SecureDir {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn open(&self) -> io::Result<OpenSecureDir> {
        // The root is configuration, not extractor output: following links
        // on the way to it is intended.
        let dir = Dir::open_ambient_dir(&self.root, ambient_authority())?;
        Ok(OpenSecureDir { dir })
    }

    pub fn open_file(&self, path: &Path) -> io::Result<File> {
        self.open()?.open_file(path)
    }

    pub fn read_link(&self, path: &Path) -> io::Result<PathBuf> {
        self.open()?.dir.read_link(relative_path(path)?)
    }

    pub fn metadata(&self, path: &Path) -> io::Result<AssetMetadata> {
        self.open()?.metadata(path)
    }

    pub fn read_dir(&self, path: &Path) -> io::Result<(AssetMetadata, Vec<SecureEntry>)> {
        self.open()?.read_dir(path)
    }
}

impl OpenSecureDir {
    /// Opens a regular file for reading.
    pub fn open_file(&self, path: &Path) -> io::Result<File> {
        let path = relative_path(path)?;
        if !self.stat(&path)?.is_file() {
            return Err(unsafe_file_type());
        }
        let mut options = OpenOptions::new();
        options.read(true);
        // A FIFO swapped in after the check must not block the open.
        #[cfg(unix)]
        cap_std::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
        let file = self
            .dir
            .open_with(&path, &options)
            .map_err(classify)?
            .into_std();
        if !file.metadata()?.is_file() {
            return Err(unsafe_file_type());
        }
        Ok(file)
    }

    /// Metadata of a regular file or directory, following links that stay
    /// inside the tree.
    pub fn metadata(&self, path: &Path) -> io::Result<AssetMetadata> {
        AssetMetadata::checked(&self.stat(&relative_path(path)?)?)
    }

    /// The directory's own metadata and its regular files and directories.
    /// Links that escape, loop, dangle, or pass through a regular file,
    /// special files, and entries removed while listing are left out instead
    /// of failing the whole listing.
    pub fn read_dir(&self, path: &Path) -> io::Result<(AssetMetadata, Vec<SecureEntry>)> {
        let path = relative_path(path)?;
        let metadata = AssetMetadata::checked(&self.stat(&path)?)?;
        if !metadata.is_dir {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        let listing = if path.as_os_str().is_empty() {
            self.dir.entries()
        } else {
            self.dir.read_dir(&path)
        }
        .map_err(classify)?;

        let mut entries = Vec::new();
        for entry in listing {
            let name = entry?.file_name();
            // Resolve from the root, not from this directory: an audio bank
            // link such as `../audio/…` leaves the directory but not the tree.
            let entry_path = path.join(&name);
            match self
                .stat(&entry_path)
                .and_then(|metadata| AssetMetadata::checked(&metadata))
            {
                Ok(metadata) => entries.push(SecureEntry { name, metadata }),
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::NotFound
                            | io::ErrorKind::PermissionDenied
                            | io::ErrorKind::NotADirectory
                    ) =>
                {
                    debug!(entry = %entry_path.display(), error = %err, "skipping asset entry");
                }
                Err(err) => return Err(err),
            }
        }
        Ok((metadata, entries))
    }

    fn stat(&self, path: &Path) -> io::Result<Metadata> {
        if path.as_os_str().is_empty() {
            self.dir.dir_metadata()
        } else {
            self.dir.metadata(path)
        }
        .map_err(classify)
    }
}

impl AssetMetadata {
    pub fn from_std(metadata: &std::fs::Metadata) -> io::Result<Self> {
        Ok(Self {
            is_dir: metadata.is_dir(),
            len: metadata.len(),
            modified: metadata.modified()?,
            created: metadata.created().ok(),
        })
    }

    /// Converts metadata, refusing anything but a regular file or directory.
    fn checked(metadata: &Metadata) -> io::Result<Self> {
        if !metadata.is_file() && !metadata.is_dir() {
            return Err(unsafe_file_type());
        }
        Ok(Self {
            is_dir: metadata.is_dir(),
            len: metadata.len(),
            modified: metadata.modified()?.into_std(),
            created: metadata
                .created()
                .ok()
                .map(cap_std::time::SystemTime::into_std),
        })
    }
}

/// Callers name paths below the root; `..` is refused even where it would
/// stay inside, so a path means what it says.
fn relative_path(path: &Path) -> io::Result<PathBuf> {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(Ok(name)),
            Component::CurDir => None,
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                Some(Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "asset path must stay relative to its root",
                )))
            }
        })
        .collect()
}

/// Reports a symlink loop as a refusal, like an escape: `ELOOP` has no
/// stable `ErrorKind` and would otherwise surface as a server error.
#[cfg_attr(not(unix), allow(clippy::missing_const_for_fn))]
fn classify(err: io::Error) -> io::Error {
    #[cfg(unix)]
    if err.raw_os_error() == Some(libc::ELOOP) {
        return io::Error::new(io::ErrorKind::PermissionDenied, err);
    }
    err
}

fn unsafe_file_type() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "asset path must be a regular file or directory",
    )
}

#[cfg(all(test, unix))]
mod tests {
    use super::SecureDir;
    use std::{
        io::{ErrorKind, Read},
        os::unix::fs::symlink,
        path::{Path, PathBuf},
        process::Command,
    };

    struct Fixture {
        _temp: tempfile::TempDir,
        assets: PathBuf,
        outside: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let assets = temp.path().join("assets");
            let outside = temp.path().join("outside");
            for dir in [
                "raw/ordinary",
                "raw/audio",
                "raw/audio_bank",
                "gamedata/v1/excel",
            ] {
                std::fs::create_dir_all(assets.join(dir)).unwrap();
            }
            std::fs::create_dir_all(&outside).unwrap();
            std::fs::write(assets.join("raw/ordinary/file.txt"), b"public").unwrap();
            std::fs::write(assets.join("raw/audio/clip.mp3"), b"clip").unwrap();
            std::fs::write(assets.join("gamedata/v1/excel/table.json"), b"{}").unwrap();
            std::fs::write(outside.join("secret"), b"secret").unwrap();
            Self {
                _temp: temp,
                assets,
                outside,
            }
        }

        fn link(&self, target: impl AsRef<Path>, path: &str) {
            let path = self.assets.join(path);
            let _ = std::fs::remove_file(&path);
            symlink(target, path).unwrap();
        }

        fn dir(&self) -> SecureDir {
            SecureDir::new(&self.assets)
        }

        fn read(&self, path: &str) -> String {
            let mut content = String::new();
            self.dir()
                .open_file(Path::new(path))
                .unwrap()
                .read_to_string(&mut content)
                .unwrap();
            content
        }

        fn names(&self, path: &str) -> Vec<String> {
            let (_, entries) = self.dir().read_dir(Path::new(path)).unwrap();
            let mut names = entries
                .into_iter()
                .map(|entry| entry.name.into_string().unwrap())
                .collect::<Vec<_>>();
            names.sort();
            names
        }
    }

    fn assert_refused<T: std::fmt::Debug>(result: std::io::Result<T>, expected: ErrorKind) {
        let err = result.unwrap_err();
        assert_eq!(err.kind(), expected, "{err:?}");
    }

    #[test]
    fn links_inside_the_tree_are_followed() {
        let fixture = Fixture::new();
        // Shapes found in the production audio bank: a link into another
        // directory, a link to a sibling, and a link to a link.
        fixture.link("../audio/clip.mp3", "raw/audio_bank/to_audio.mp3");
        fixture.link("./to_audio.mp3", "raw/audio_bank/chained.mp3");
        fixture.link("ordinary", "raw/linked_dir");
        let dir = fixture.dir();

        assert_eq!(fixture.read("raw/ordinary/file.txt"), "public");
        assert_eq!(fixture.read("raw/audio_bank/to_audio.mp3"), "clip");
        assert_eq!(fixture.read("raw/audio_bank/chained.mp3"), "clip");
        assert_eq!(fixture.read("raw/linked_dir/file.txt"), "public");
        let metadata = dir
            .metadata(Path::new("raw/audio_bank/chained.mp3"))
            .unwrap();
        assert!(!metadata.is_dir);
        assert_eq!(metadata.len, 4);
        assert!(dir.metadata(Path::new("")).unwrap().is_dir);
        assert_eq!(
            fixture.names("raw/audio_bank"),
            ["chained.mp3", "to_audio.mp3"]
        );
        assert_eq!(fixture.names("raw/linked_dir"), ["file.txt"]);
    }

    #[test]
    fn links_out_of_the_tree_are_refused() {
        let fixture = Fixture::new();
        fixture.link(fixture.outside.join("secret"), "raw/absolute.txt");
        fixture.link("../../outside/secret", "raw/climbing.txt");
        fixture.link(&fixture.outside, "raw/outside_dir");
        fixture.link("loop_b", "raw/loop_a");
        fixture.link("loop_a", "raw/loop_b");
        let dir = fixture.dir();

        for path in [
            "raw/absolute.txt",
            "raw/climbing.txt",
            "raw/outside_dir/secret",
            "raw/loop_a",
        ] {
            assert_refused(dir.open_file(Path::new(path)), ErrorKind::PermissionDenied);
            assert_refused(dir.metadata(Path::new(path)), ErrorKind::PermissionDenied);
        }
        assert_refused(
            dir.read_dir(Path::new("raw/outside_dir")),
            ErrorKind::PermissionDenied,
        );
        assert_eq!(fixture.names("raw"), ["audio", "audio_bank", "ordinary"]);

        for path in ["../outside/secret", "/etc/passwd", "raw/../raw/ordinary"] {
            assert_refused(dir.metadata(Path::new(path)), ErrorKind::InvalidInput);
        }
    }

    #[test]
    fn dangling_links_and_special_files_are_left_out() {
        let fixture = Fixture::new();
        fixture.link("../audio/clip.mp3", "raw/audio_bank/kept.mp3");
        fixture.link("missing.mp3", "raw/audio_bank/dangling.mp3");
        // A regular file in the middle of the target fails with `ENOTDIR`.
        fixture.link(
            "../audio/clip.mp3/nested",
            "raw/audio_bank/through_file.mp3",
        );
        let status = Command::new("mkfifo")
            .arg(fixture.assets.join("raw/audio_bank/pipe"))
            .status()
            .unwrap();
        assert!(status.success());
        let dir = fixture.dir();

        assert_refused(
            dir.metadata(Path::new("raw/audio_bank/dangling.mp3")),
            ErrorKind::NotFound,
        );
        assert_refused(
            dir.metadata(Path::new("raw/audio_bank/through_file.mp3")),
            ErrorKind::NotADirectory,
        );
        // Refused from its `stat`, so the open never blocks on the FIFO.
        assert_refused(
            dir.open_file(Path::new("raw/audio_bank/pipe")),
            ErrorKind::PermissionDenied,
        );
        assert_eq!(fixture.names("raw/audio_bank"), ["kept.mp3"]);
    }

    #[test]
    fn the_trusted_root_may_be_reached_through_a_link() {
        let fixture = Fixture::new();
        let root = fixture.outside.join("assets-link");
        symlink(&fixture.assets, &root).unwrap();

        let (_, entries) = SecureDir::new(root).read_dir(Path::new("raw")).unwrap();
        assert_eq!(entries.len(), 3);
    }

    #[test]
    fn a_broken_latest_alias_hides_only_itself() {
        let fixture = Fixture::new();
        fixture.link("./v1", "gamedata/latest");
        assert_eq!(fixture.read("gamedata/latest/excel/table.json"), "{}");
        assert_eq!(fixture.names("gamedata"), ["latest", "v1"]);

        let outside = fixture.outside.to_str().unwrap().to_owned();
        for target in [outside.as_str(), "../../outside", "./missing"] {
            fixture.link(target, "gamedata/latest");
            assert!(
                fixture
                    .dir()
                    .read_dir(Path::new("gamedata/latest"))
                    .is_err()
            );
            assert_eq!(fixture.names("gamedata"), ["v1"], "{target}");
        }
    }
}
