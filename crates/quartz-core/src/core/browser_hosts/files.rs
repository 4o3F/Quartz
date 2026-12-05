use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::ManageBrowserHostsError;

/// Maximum attempts to create a collision-free temporary file in `native-hosts/`.
const MAX_TEMP_FILE_ATTEMPTS: usize = 16;

/// Whether a required file currently exists as a regular file on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilePresence {
    /// A regular file exists at the path.
    Present,
    /// No regular file exists at the path.
    Absent,
}

/// Filesystem operations used for manifest files and host-executable presence checks.
pub trait BrowserHostFs: Send + Sync {
    /// Reports whether `path` exists as a regular file.
    fn file_presence(&self, path: &Path) -> FilePresence;
    /// Reads `path` as UTF-8 text, returning `Ok(None)` when the file does not exist.
    fn read_to_string(&self, path: &Path) -> Result<Option<String>, ManageBrowserHostsError>;
    /// Atomically writes `contents` to `path` via a temporary file in the same directory.
    fn write_atomic(&self, path: &Path, contents: &str) -> Result<(), ManageBrowserHostsError>;
}

/// Production filesystem backing using `std::fs` with atomic same-directory renames.
#[derive(Debug, Default, Clone, Copy)]
pub struct StdBrowserHostFs;

impl StdBrowserHostFs {
    fn next_temp_path(target: &Path) -> Result<PathBuf, ManageBrowserHostsError> {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let parent = target
            .parent()
            .ok_or_else(|| ManageBrowserHostsError::WriteManifestFile {
                path: target.to_path_buf(),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "manifest path has no parent directory",
                ),
            })?;
        let file_name = target
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("manifest.json");
        let pid = std::process::id();
        let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        Ok(parent.join(format!(".{file_name}.{pid}.{seq}.tmp")))
    }
}

impl BrowserHostFs for StdBrowserHostFs {
    fn file_presence(&self, path: &Path) -> FilePresence {
        match fs::metadata(path) {
            Ok(meta) if meta.is_file() => FilePresence::Present,
            Ok(_) | Err(_) => FilePresence::Absent,
        }
    }

    fn read_to_string(&self, path: &Path) -> Result<Option<String>, ManageBrowserHostsError> {
        match fs::read_to_string(path) {
            Ok(contents) => Ok(Some(contents)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(ManageBrowserHostsError::ReadManifestFile {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    fn write_atomic(&self, path: &Path, contents: &str) -> Result<(), ManageBrowserHostsError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| {
                ManageBrowserHostsError::CreateManifestDir {
                    path: parent.to_path_buf(),
                    source,
                }
            })?;
        }

        let mut last_error = None;
        for _ in 0..MAX_TEMP_FILE_ATTEMPTS {
            let temp_path = Self::next_temp_path(path)?;
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_path)
            {
                Ok(mut file) => {
                    let write_result = file
                        .write_all(contents.as_bytes())
                        .and_then(|()| file.sync_all());
                    drop(file);
                    if let Err(source) = write_result {
                        let _ = fs::remove_file(&temp_path);
                        return Err(ManageBrowserHostsError::WriteManifestFile {
                            path: path.to_path_buf(),
                            source,
                        });
                    }
                    if let Err(source) = fs::rename(&temp_path, path) {
                        let _ = fs::remove_file(&temp_path);
                        return Err(ManageBrowserHostsError::WriteManifestFile {
                            path: path.to_path_buf(),
                            source,
                        });
                    }
                    return Ok(());
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    last_error = Some(error);
                }
                Err(source) => {
                    return Err(ManageBrowserHostsError::WriteManifestFile {
                        path: path.to_path_buf(),
                        source,
                    });
                }
            }
        }

        Err(ManageBrowserHostsError::WriteManifestFile {
            path: path.to_path_buf(),
            source: last_error.unwrap_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "exhausted temporary manifest names",
                )
            }),
        })
    }
}

pub(super) fn path_to_utf8(
    path: &Path,
    error: fn() -> ManageBrowserHostsError,
) -> Result<&str, ManageBrowserHostsError> {
    path.to_str().ok_or_else(error)
}
