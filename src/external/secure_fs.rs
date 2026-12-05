//! Descriptor-relative access to the extractor-writable asset tree.
//!
//! The configured root is trusted: an operator-chosen path or mount, which may
//! itself be reached through symlinks. Everything below it is written by the
//! extractor Job and is not. Each component below the root is opened from its
//! parent directory's descriptor with `O_NOFOLLOW`, so a symlink, including
//! one swapped in while a path is being walked, cannot redirect a read outside
//! the root. Only regular files and directories are exposed; other entries are
//! refused without being opened.
//!
//! The one link that may be followed is an optional alias such as
//! `gamedata/latest`: a symlink naming one sibling directory, which is opened
//! from the same parent descriptor the link was read from.

use crate::external::gamedata::latest_target_name;
use rustix::{
    fs::{AtFlags, Dir, FileType, Mode, OFlags},
    io::Errno,
};
use std::{
    ffi::{OsStr, OsString},
    fs::{File, Metadata},
    io,
    os::{
        fd::{AsFd, BorrowedFd, OwnedFd},
        unix::ffi::{OsStrExt, OsStringExt},
    },
    path::{Component, Path, PathBuf},
};
use tracing::debug;

const DIRECTORY: OFlags = OFlags::RDONLY.union(OFlags::DIRECTORY);

/// An asset tree below a trusted root. Every lookup reopens the root path,
/// so a remounted volume is picked up without a restart.
#[derive(Clone, Debug)]
pub struct SecureDir {
    root: PathBuf,
    alias: Option<PathBuf>,
}

/// A listed regular file or directory. The validated alias carries its
/// target directory's metadata.
#[derive(Debug)]
pub struct SecureEntry {
    pub name: OsString,
    pub metadata: Metadata,
}

/// A [`SecureDir`] whose root is open, for several lookups in one tree.
#[derive(Debug)]
pub struct OpenSecureDir<'a> {
    root: OwnedFd,
    alias: Option<&'a Path>,
}

/// Where a walk ends: at the root, or at a name inside an opened parent.
enum Target {
    Root(OwnedFd),
    Child {
        parent: OwnedFd,
        name: OsString,
        via_alias: bool,
    },
}

impl SecureDir {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            alias: None,
        }
    }

    /// Like [`new`](Self::new), but `alias` (relative to the root) is followed
    /// when it is a symlink naming one sibling directory.
    pub fn with_latest_alias(root: impl Into<PathBuf>, alias: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            alias: Some(alias.into()),
        }
    }

    pub fn open(&self) -> io::Result<OpenSecureDir<'_>> {
        // The root is configuration, not extractor output: following links
        // on the way to it is intended.
        let root = rustix::fs::open(&self.root, DIRECTORY | OFlags::CLOEXEC, Mode::empty())?;
        Ok(OpenSecureDir {
            root,
            alias: self.alias.as_deref(),
        })
    }

    pub fn open_file(&self, path: &Path) -> io::Result<File> {
        self.open()?.open_file(path)
    }

    pub fn metadata(&self, path: &Path) -> io::Result<Metadata> {
        self.open()?.metadata(path)
    }

    pub fn read_dir(&self, path: &Path) -> io::Result<(Metadata, Vec<SecureEntry>)> {
        self.open()?.read_dir(path)
    }
}

impl OpenSecureDir<'_> {
    /// Opens a regular file for reading.
    pub fn open_file(&self, path: &Path) -> io::Result<File> {
        let Target::Child {
            parent,
            name,
            via_alias: false,
        } = self.walk(&relative_components(path)?)?
        else {
            // The root and the alias's target are directories.
            return Err(unsafe_file_type());
        };
        let stat = rustix::fs::statat(&parent, name.as_os_str(), AtFlags::SYMLINK_NOFOLLOW)?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
            return Err(unsafe_file_type());
        }
        // `O_NONBLOCK` keeps a FIFO swapped in after the check from blocking.
        let file = File::from(open_at(
            parent.as_fd(),
            &name,
            OFlags::RDONLY | OFlags::NONBLOCK,
        )?);
        if !file.metadata()?.is_file() {
            return Err(unsafe_file_type());
        }
        Ok(file)
    }

    /// Metadata of a regular file or directory.
    pub fn metadata(&self, path: &Path) -> io::Result<Metadata> {
        match self.walk(&relative_components(path)?)? {
            Target::Root(root) => File::from(root).metadata(),
            Target::Child {
                parent,
                name,
                via_alias,
            } => child_metadata(parent.as_fd(), &name, via_alias),
        }
    }

    /// The directory's own metadata and its regular files and directories.
    /// Links, special files, an invalid alias, and entries removed while
    /// listing are left out instead of failing the whole listing.
    pub fn read_dir(&self, path: &Path) -> io::Result<(Metadata, Vec<SecureEntry>)> {
        let components = relative_components(path)?;
        let directory = File::from(match self.walk(&components)? {
            Target::Root(root) => root,
            Target::Child { parent, name, .. } => open_at(parent.as_fd(), &name, DIRECTORY)?,
        });
        let metadata = directory.metadata()?;
        let logical = components.iter().collect::<PathBuf>();

        let mut entries = Vec::new();
        for entry in Dir::read_from(&directory)? {
            let entry = entry?;
            let name = OsStr::from_bytes(entry.file_name().to_bytes());
            if name == "." || name == ".." {
                continue;
            }
            let metadata =
                self.resolve(directory.as_fd(), &logical, name)
                    .and_then(|(target, via_alias)| {
                        child_metadata(directory.as_fd(), &target, via_alias)
                    });
            match metadata {
                Ok(metadata) => entries.push(SecureEntry {
                    name: name.to_owned(),
                    metadata,
                }),
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                    ) =>
                {
                    debug!(entry = ?logical.join(name), error = %err, "skipping asset entry");
                }
                Err(err) => return Err(err),
            }
        }
        Ok((metadata, entries))
    }

    fn walk(&self, components: &[&OsStr]) -> io::Result<Target> {
        let mut directory = self.root.try_clone()?;
        let Some((last, ancestors)) = components.split_last() else {
            return Ok(Target::Root(directory));
        };
        let mut logical = PathBuf::new();
        for component in ancestors {
            let (name, _) = self.resolve(directory.as_fd(), &logical, component)?;
            directory = open_at(directory.as_fd(), &name, DIRECTORY)?;
            logical.push(component);
        }
        let (name, via_alias) = self.resolve(directory.as_fd(), &logical, last)?;
        Ok(Target::Child {
            parent: directory,
            name,
            via_alias,
        })
    }

    /// The name to open for `name` inside `parent` (whose path below the root
    /// is `parent_path`), and whether it was reached through the alias.
    fn resolve(
        &self,
        parent: BorrowedFd<'_>,
        parent_path: &Path,
        name: &OsStr,
    ) -> io::Result<(OsString, bool)> {
        let is_alias = self.alias.is_some_and(|alias| {
            alias.parent() == Some(parent_path) && alias.file_name() == Some(name)
        });
        if is_alias {
            match rustix::fs::readlinkat(parent, name, Vec::new()) {
                Ok(target) => {
                    let target = PathBuf::from(OsString::from_vec(target.into_bytes()));
                    let target = latest_target_name(&target).ok_or_else(unsafe_alias)?;
                    return Ok((target.into(), true));
                }
                // Not a symlink: an ordinary entry under the usual rules.
                Err(Errno::INVAL) => {}
                Err(err) => return Err(err.into()),
            }
        }
        Ok((name.to_owned(), false))
    }
}

fn child_metadata(parent: BorrowedFd<'_>, name: &OsStr, via_alias: bool) -> io::Result<Metadata> {
    // Linux opens an `O_PATH` descriptor inertly, even for a FIFO or device.
    #[cfg(target_os = "linux")]
    let flags = OFlags::PATH;
    // Elsewhere opening is not inert: check the type first, and keep
    // `O_NONBLOCK` so a FIFO swapped in after the check cannot block.
    #[cfg(not(target_os = "linux"))]
    let flags = {
        let stat = rustix::fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
        if !matches!(
            FileType::from_raw_mode(stat.st_mode),
            FileType::RegularFile | FileType::Directory
        ) {
            return Err(unsafe_file_type());
        }
        OFlags::RDONLY | OFlags::NONBLOCK
    };
    // `std` metadata (rather than a raw `stat`) keeps the creation time.
    let metadata = File::from(open_at(parent, name, flags)?).metadata()?;
    if via_alias && !metadata.is_dir() {
        return Err(unsafe_alias());
    }
    if !metadata.is_file() && !metadata.is_dir() {
        return Err(unsafe_file_type());
    }
    Ok(metadata)
}

/// Opens one name inside `directory` without following a symlink.
fn open_at(directory: BorrowedFd<'_>, name: &OsStr, flags: OFlags) -> io::Result<OwnedFd> {
    rustix::fs::openat(
        directory,
        name,
        flags | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|err| {
        // Linux refuses a symlink opened with `O_DIRECTORY` as `ENOTDIR`;
        // other opens (and other systems) report `ELOOP`, which has no
        // stable `ErrorKind` and would otherwise surface as a server error.
        if err == Errno::LOOP {
            unsafe_file_type()
        } else {
            err.into()
        }
    })
}

fn relative_components(path: &Path) -> io::Result<Vec<&OsStr>> {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(Ok(name)),
            Component::CurDir => None,
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                Some(Err(invalid_relative_path()))
            }
        })
        .collect()
}

fn invalid_relative_path() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "asset path must stay relative to its root",
    )
}

fn unsafe_alias() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "latest alias must name one sibling version directory",
    )
}

fn unsafe_file_type() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "asset path must be a regular file or directory without symbolic links",
    )
}

#[cfg(test)]
mod tests {
    use super::{OFlags, SecureDir, open_at};
    use std::{
        io::{ErrorKind, Read},
        os::{fd::AsFd, unix::fs::symlink},
        path::Path,
        process::Command,
    };

    struct Fixture {
        _temp: tempfile::TempDir,
        assets: std::path::PathBuf,
        outside: std::path::PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let assets = temp.path().join("assets");
            let outside = temp.path().join("outside");
            for dir in ["raw/ordinary", "gamedata/v1/excel"] {
                std::fs::create_dir_all(assets.join(dir)).unwrap();
            }
            std::fs::create_dir_all(&outside).unwrap();
            std::fs::write(assets.join("raw/ordinary/file.txt"), b"public").unwrap();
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
            SecureDir::with_latest_alias(&self.assets, "gamedata/latest")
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

    fn assert_refused<T: std::fmt::Debug>(result: std::io::Result<T>) {
        let err = result.unwrap_err();
        assert!(
            matches!(
                err.kind(),
                ErrorKind::PermissionDenied | ErrorKind::NotADirectory | ErrorKind::NotFound
            ),
            "{err:?}"
        );
    }

    #[test]
    fn regular_entries_are_served_and_links_are_refused() {
        let fixture = Fixture::new();
        fixture.link(fixture.outside.join("secret"), "raw/direct.txt");
        fixture.link(&fixture.outside, "raw/intermediate");
        // Links that stay inside the tree are refused as well.
        fixture.link("ordinary/file.txt", "raw/inner.txt");
        let dir = fixture.dir();

        let mut content = String::new();
        dir.open_file(Path::new("raw/ordinary/file.txt"))
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "public");
        assert!(dir.metadata(Path::new("raw/ordinary")).unwrap().is_dir());
        assert!(dir.metadata(Path::new("")).unwrap().is_dir());

        for path in ["raw/direct.txt", "raw/inner.txt", "raw/intermediate/secret"] {
            assert_refused(dir.open_file(Path::new(path)));
            assert_refused(dir.metadata(Path::new(path)));
        }
        assert_refused(dir.read_dir(Path::new("raw/intermediate")));
        assert_eq!(fixture.names("raw"), ["ordinary"]);

        for path in ["../outside/secret", "/etc/passwd", "raw/../../outside"] {
            let err = dir.metadata(Path::new(path)).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::InvalidInput, "{path}");
        }
    }

    #[test]
    fn refused_symlinks_report_permission_denied() {
        let fixture = Fixture::new();
        fixture.link("ordinary/file.txt", "raw/inner.txt");
        let raw = std::fs::File::open(fixture.assets.join("raw")).unwrap();

        // A plain `O_NOFOLLOW` open fails with ELOOP, which must not surface
        // as an unclassified (500) error.
        let err = open_at(raw.as_fd(), "inner.txt".as_ref(), OFlags::RDONLY).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::PermissionDenied);
    }

    #[test]
    fn special_files_are_refused_without_blocking() {
        let fixture = Fixture::new();
        let status = Command::new("mkfifo")
            .arg(fixture.assets.join("raw/pipe"))
            .status()
            .unwrap();
        assert!(status.success());
        let dir = fixture.dir();

        assert_refused(dir.open_file(Path::new("raw/pipe")));
        assert_refused(dir.metadata(Path::new("raw/pipe")));
        assert_eq!(fixture.names("raw"), ["ordinary"]);
    }

    #[test]
    fn the_trusted_root_may_be_reached_through_a_link() {
        let fixture = Fixture::new();
        let root = fixture.outside.join("assets-link");
        symlink(&fixture.assets, &root).unwrap();

        let (_, entries) = SecureDir::new(root).read_dir(Path::new("raw")).unwrap();
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn latest_alias_follows_one_sibling_directory() {
        let fixture = Fixture::new();
        fixture.link("./v1", "gamedata/latest");
        let dir = fixture.dir();

        assert!(dir.metadata(Path::new("gamedata/latest")).unwrap().is_dir());
        dir.open_file(Path::new("gamedata/latest/excel/table.json"))
            .unwrap();
        assert_eq!(fixture.names("gamedata/latest/excel"), ["table.json"]);
        assert_eq!(fixture.names("gamedata"), ["latest", "v1"]);
        assert_refused(dir.open_file(Path::new("gamedata/latest")));

        // Only the configured alias is followed.
        fixture.link("./v1", "gamedata/other");
        assert_refused(dir.metadata(Path::new("gamedata/other/excel")));
        assert_refused(SecureDir::new(&fixture.assets).metadata(Path::new("gamedata/latest")));
    }

    #[test]
    fn invalid_latest_alias_is_refused_without_breaking_the_listing() {
        let fixture = Fixture::new();
        std::fs::write(fixture.assets.join("gamedata/plain"), b"file").unwrap();
        fixture.link("./v1", "gamedata/linked");
        let outside = fixture.outside.to_str().unwrap().to_owned();

        for target in [
            outside.as_str(),
            "./missing",
            "./plain",
            "./linked",
            "../raw",
        ] {
            fixture.link(target, "gamedata/latest");
            let dir = fixture.dir();
            assert_refused(dir.read_dir(Path::new("gamedata/latest")));
            assert_refused(dir.metadata(Path::new("gamedata/latest")));
            assert_refused(dir.open_file(Path::new("gamedata/latest/excel/table.json")));
            assert_eq!(fixture.names("gamedata"), ["plain", "v1"], "{target}");
        }
    }

    #[test]
    fn a_real_latest_directory_is_an_ordinary_entry() {
        let fixture = Fixture::new();
        std::fs::create_dir(fixture.assets.join("gamedata/latest")).unwrap();
        std::fs::write(fixture.assets.join("gamedata/latest/table.json"), b"{}").unwrap();

        assert_eq!(fixture.names("gamedata/latest"), ["table.json"]);
        assert_eq!(fixture.names("gamedata"), ["latest", "v1"]);
    }
}
