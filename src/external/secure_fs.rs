//! Descriptor-relative access to the extractor-writable asset tree.
//!
//! Every untrusted component is opened relative to an already-open directory
//! with `O_NOFOLLOW`. Replacing a checked path with a symlink therefore cannot
//! redirect a later open outside the captured root.

#[cfg(target_os = "linux")]
mod platform {
    use crate::external::gamedata::latest_target_name;
    use std::{
        ffi::{CStr, CString, OsStr, OsString},
        fs::{File, Metadata, OpenOptions},
        io,
        os::{
            fd::{AsRawFd, FromRawFd, IntoRawFd, RawFd},
            unix::{
                ffi::{OsStrExt, OsStringExt},
                fs::OpenOptionsExt,
            },
        },
        path::{Component, Path, PathBuf},
    };

    const DIRECTORY_FLAGS: libc::c_int =
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW;
    const METADATA_FLAGS: libc::c_int = libc::O_PATH | libc::O_CLOEXEC | libc::O_NOFOLLOW;
    const FILE_FLAGS: libc::c_int =
        libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK;

    #[derive(Clone, Debug)]
    pub(crate) struct SecureDir {
        root: PathBuf,
        latest_alias: Option<PathBuf>,
    }

    #[derive(Debug)]
    pub(crate) struct SecureEntry {
        pub(crate) name: OsString,
        pub(crate) metadata: Metadata,
    }

    impl SecureDir {
        pub(crate) fn new(root: impl Into<PathBuf>) -> Self {
            Self {
                root: root.into(),
                latest_alias: None,
            }
        }

        pub(crate) fn with_latest_alias(
            root: impl Into<PathBuf>,
            alias: impl Into<PathBuf>,
        ) -> Self {
            Self {
                root: root.into(),
                latest_alias: Some(alias.into()),
            }
        }

        pub(crate) fn open_file(&self, path: &Path) -> io::Result<File> {
            let root = self.open_root()?;
            let path = self.resolve(&root, path)?;
            let file = open_beneath(&root, &path, FILE_FLAGS)?;
            if !file.metadata()?.is_file() {
                return Err(unsafe_file_type());
            }
            Ok(file)
        }

        pub(crate) fn metadata(&self, path: &Path) -> io::Result<Metadata> {
            let root = self.open_root()?;
            let path = self.resolve(&root, path)?;
            let metadata = open_beneath(&root, &path, METADATA_FLAGS)?.metadata()?;
            if !metadata.is_file() && !metadata.is_dir() {
                return Err(unsafe_file_type());
            }
            Ok(metadata)
        }

        pub(crate) fn read_dir(&self, path: &Path) -> io::Result<(Metadata, Vec<SecureEntry>)> {
            let root = self.open_root()?;
            let logical_path = normalize_relative(path)?;
            let resolved_path = self.resolve(&root, &logical_path)?;
            let directory = open_beneath(&root, &resolved_path, DIRECTORY_FLAGS)?;
            let metadata = directory.metadata()?;
            let mut stream = DirectoryStream::new(directory)?;
            let mut entries = Vec::new();

            while let Some(name) = stream.next_name()? {
                let entry = match open_one(stream.as_raw_fd(), &name, METADATA_FLAGS) {
                    Ok(entry) => entry,
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                        ) =>
                    {
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                let entry_metadata = entry.metadata()?;
                let logical_entry = logical_path.join(&name);
                if entry_metadata.file_type().is_symlink()
                    && self.latest_alias.as_deref() == Some(logical_entry.as_path())
                {
                    entries.push(SecureEntry {
                        name,
                        metadata: self.metadata(&logical_entry)?,
                    });
                    continue;
                }
                // `O_PATH | O_NOFOLLOW` opens a final symlink as the link
                // itself. Keeping only regular files and directories rejects
                // links, devices, sockets, and FIFOs without opening them.
                if entry_metadata.is_file() || entry_metadata.is_dir() {
                    entries.push(SecureEntry {
                        name,
                        metadata: entry_metadata,
                    });
                }
            }

            Ok((metadata, entries))
        }

        fn open_root(&self) -> io::Result<File> {
            OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW)
                .open(&self.root)
        }

        fn resolve(&self, root: &File, path: &Path) -> io::Result<PathBuf> {
            let path = normalize_relative(path)?;
            let Some(alias) = &self.latest_alias else {
                return Ok(path);
            };
            if !path.starts_with(alias) {
                return Ok(path);
            }

            let alias_name = alias.file_name().ok_or_else(invalid_relative_path)?;
            let alias_parent = alias.parent().unwrap_or_else(|| Path::new(""));
            let parent = open_beneath(root, alias_parent, DIRECTORY_FLAGS)?;
            let target = read_link_at(&parent, alias_name)?;
            let target_name = latest_target_name(&target).ok_or_else(unsafe_alias)?;
            let suffix = path
                .strip_prefix(alias)
                .map_err(|_| invalid_relative_path())?;
            Ok(alias_parent.join(target_name).join(suffix))
        }
    }

    fn normalize_relative(path: &Path) -> io::Result<PathBuf> {
        let mut normalized = PathBuf::new();
        for component in path.components() {
            match component {
                Component::Normal(component) => normalized.push(component),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(invalid_relative_path());
                }
            }
        }
        Ok(normalized)
    }

    fn open_beneath(root: &File, path: &Path, final_flags: libc::c_int) -> io::Result<File> {
        let path = normalize_relative(path)?;
        let components = path
            .components()
            .filter_map(|component| match component {
                Component::Normal(component) => Some(component),
                Component::CurDir => None,
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => None,
            })
            .collect::<Vec<_>>();
        if components.is_empty() {
            return root.try_clone();
        }

        let mut parent = root.try_clone()?;
        for (index, component) in components.iter().enumerate() {
            let last = index + 1 == components.len();
            let opened = open_one(
                parent.as_raw_fd(),
                component,
                if last { final_flags } else { DIRECTORY_FLAGS },
            )?;
            if last {
                return Ok(opened);
            }
            parent = opened;
        }
        unreachable!("non-empty component list always returns its last entry")
    }

    fn open_one(dir: RawFd, name: &OsStr, flags: libc::c_int) -> io::Result<File> {
        let name = CString::new(name.as_bytes()).map_err(|_| invalid_relative_path())?;
        // SAFETY: `dir` is an open directory descriptor, `name` is NUL
        // terminated, and no creation flag requiring a mode is supplied.
        let descriptor = unsafe { libc::openat(dir, name.as_ptr(), flags) };
        if descriptor < 0 {
            Err(io::Error::last_os_error())
        } else {
            // SAFETY: a successful `openat` returns a new owned descriptor.
            Ok(unsafe { File::from_raw_fd(descriptor) })
        }
    }

    fn read_link_at(dir: &File, name: &OsStr) -> io::Result<PathBuf> {
        let name = CString::new(name.as_bytes()).map_err(|_| invalid_relative_path())?;
        let mut buffer = vec![0_u8; 256];
        loop {
            // SAFETY: both buffers are valid for the supplied lengths;
            // `readlinkat` writes bytes without a trailing NUL.
            let length = unsafe {
                libc::readlinkat(
                    dir.as_raw_fd(),
                    name.as_ptr(),
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                )
            };
            if length < 0 {
                return Err(io::Error::last_os_error());
            }
            let length = usize::try_from(length).map_err(|_| unsafe_alias())?;
            if length < buffer.len() {
                buffer.truncate(length);
                return Ok(PathBuf::from(OsString::from_vec(buffer)));
            }
            buffer.resize(buffer.len() * 2, 0);
        }
    }

    struct DirectoryStream(*mut libc::DIR);

    impl DirectoryStream {
        fn new(directory: File) -> io::Result<Self> {
            let descriptor = directory.into_raw_fd();
            // SAFETY: `descriptor` owns an open directory and is transferred
            // to the returned DIR stream on success.
            let stream = unsafe { libc::fdopendir(descriptor) };
            if stream.is_null() {
                let error = io::Error::last_os_error();
                // SAFETY: `fdopendir` leaves the descriptor open on failure.
                unsafe { libc::close(descriptor) };
                Err(error)
            } else {
                Ok(Self(stream))
            }
        }

        fn next_name(&mut self) -> io::Result<Option<OsString>> {
            loop {
                // SAFETY: the stream is valid until `Drop`; clearing errno
                // distinguishes end-of-directory from a read error.
                unsafe { *libc::__errno_location() = 0 };
                // SAFETY: this method has exclusive access to the DIR stream.
                let entry = unsafe { libc::readdir(self.0) };
                if entry.is_null() {
                    // SAFETY: errno is thread-local and was cleared directly
                    // before this `readdir` call.
                    let errno = unsafe { *libc::__errno_location() };
                    return if errno == 0 {
                        Ok(None)
                    } else {
                        Err(io::Error::from_raw_os_error(errno))
                    };
                }
                // SAFETY: `readdir` returned a valid dirent whose `d_name` is
                // NUL-terminated for the lifetime of the next stream call.
                let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }.to_bytes();
                if name != b"." && name != b".." {
                    return Ok(Some(OsString::from_vec(name.to_vec())));
                }
            }
        }
    }

    impl AsRawFd for DirectoryStream {
        fn as_raw_fd(&self) -> RawFd {
            // SAFETY: the DIR stream is valid until `Drop`.
            unsafe { libc::dirfd(self.0) }
        }
    }

    impl Drop for DirectoryStream {
        fn drop(&mut self) {
            // SAFETY: this is the sole owner of the DIR stream.
            unsafe { libc::closedir(self.0) };
        }
    }

    fn invalid_relative_path() -> io::Error {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "asset path must remain relative to its root",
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
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use std::{
        ffi::OsString,
        fs::{File, Metadata},
        io,
        path::{Path, PathBuf},
    };

    #[derive(Clone, Debug)]
    pub(crate) struct SecureDir;

    #[derive(Debug)]
    pub(crate) struct SecureEntry {
        pub(crate) name: OsString,
        pub(crate) metadata: Metadata,
    }

    impl SecureDir {
        pub(crate) fn new(_root: impl Into<PathBuf>) -> Self {
            Self
        }

        pub(crate) fn with_latest_alias(
            _root: impl Into<PathBuf>,
            _alias: impl Into<PathBuf>,
        ) -> Self {
            Self
        }

        pub(crate) fn open_file(&self, _path: &Path) -> io::Result<File> {
            Err(unsupported())
        }

        pub(crate) fn metadata(&self, _path: &Path) -> io::Result<Metadata> {
            Err(unsupported())
        }

        pub(crate) fn read_dir(&self, _path: &Path) -> io::Result<(Metadata, Vec<SecureEntry>)> {
            Err(unsupported())
        }
    }

    fn unsupported() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "secure asset access requires Linux descriptor-relative filesystem APIs",
        )
    }
}

pub(crate) use platform::{SecureDir, SecureEntry};
