use std::fmt;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;

use quartz_schema::browser::BrowserKind;

use super::files::path_to_utf8;
use super::manifest::{manifest_file_name, serialize_manifest};
use super::refresh::StatusSnapshot;
use super::status::ALL_BROWSERS;
use super::{
    BrowserHostFs, BrowserHostRegistry, FilePresence, ManageBrowserHostsError, RegistryHostEntry,
};

/// Manages Native Messaging manifests and registry entries for all supported browsers.
pub struct NativeHostManager<R, F> {
    pub(super) registry: R,
    pub(super) fs: F,
    pub(super) manifests_dir: PathBuf,
    pub(super) resolve_host_exe:
        Box<dyn Fn() -> Result<PathBuf, ManageBrowserHostsError> + Send + Sync>,
    pub(super) serialize_ops: Mutex<()>,
    pub(super) snapshot: tokio::sync::watch::Sender<StatusSnapshot>,
    pub(super) refresh_generation: AtomicU64,
    pub(super) refresh: crossbeam_channel::Sender<()>,
    pub(super) refresh_requests: crossbeam_channel::Receiver<()>,
}

impl<R, F> fmt::Debug for NativeHostManager<R, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeHostManager")
            .field("manifests_dir", &self.manifests_dir)
            .finish_non_exhaustive()
    }
}

impl<R: BrowserHostRegistry, F: BrowserHostFs> NativeHostManager<R, F> {
    /// Creates a Native Messaging host manager backed by `registry`, `fs`, and `manifests_dir`.
    pub fn new(
        registry: R,
        fs: F,
        manifests_dir: PathBuf,
        resolve_host_exe: impl Fn() -> Result<PathBuf, ManageBrowserHostsError> + Send + Sync + 'static,
    ) -> Self {
        let (refresh, refresh_requests) = crossbeam_channel::bounded(1);
        Self {
            registry,
            fs,
            manifests_dir,
            resolve_host_exe: Box::new(resolve_host_exe),
            serialize_ops: Mutex::new(()),
            snapshot: tokio::sync::watch::channel(StatusSnapshot {
                generation: 0,
                response: None,
            })
            .0,
            refresh_generation: AtomicU64::new(0),
            refresh,
            refresh_requests,
        }
    }

    pub(super) fn manifest_path(&self, browser: BrowserKind) -> PathBuf {
        self.manifests_dir.join(manifest_file_name(browser))
    }
}

impl<R: BrowserHostRegistry, F: BrowserHostFs> NativeHostManager<R, F> {
    fn register_browser(&self, browser: BrowserKind, host_exe_str: &str) {
        let manifest_path = self.manifest_path(browser);
        let manifest_path_str = match path_to_utf8(&manifest_path, || {
            ManageBrowserHostsError::EncodeManifestPath
        }) {
            Ok(path) => path,
            Err(error) => {
                tracing::warn!(?browser, %error, "browser host manifest path is not valid UTF-8");
                return;
            }
        };
        let expected_manifest = match serialize_manifest(browser, host_exe_str) {
            Ok(json) => json,
            Err(error) => {
                tracing::warn!(?browser, %error, "could not serialize native host manifest");
                return;
            }
        };

        let needs_manifest_write = match self.fs.read_to_string(&manifest_path) {
            Ok(Some(existing)) => existing != expected_manifest,
            Ok(None) => true,
            Err(error) => {
                tracing::warn!(
                    ?browser,
                    %error,
                    "could not read existing native host manifest; attempting rewrite"
                );
                true
            }
        };
        if needs_manifest_write
            && let Err(error) = self.fs.write_atomic(&manifest_path, &expected_manifest)
        {
            tracing::warn!(?browser, %error, "could not write native host manifest");
            return;
        }

        let needs_registry_write = match self.registry.read_default_value(browser) {
            Ok(RegistryHostEntry::Value(existing)) => existing != manifest_path_str,
            Ok(RegistryHostEntry::Absent | RegistryHostEntry::WithoutStringValue) => true,
            Err(error) => {
                tracing::warn!(?browser, %error, "could not read native host registry key");
                return;
            }
        };
        if needs_registry_write
            && let Err(error) = self
                .registry
                .write_default_value(browser, manifest_path_str)
        {
            tracing::warn!(?browser, %error, "could not write native host registry key");
        }
    }
}

impl<R: BrowserHostRegistry, F: BrowserHostFs> NativeHostManager<R, F> {
    pub(super) fn register(&self) {
        let _guard = self
            .serialize_ops
            .lock()
            .expect("browser host manager lock");
        let host_exe = match (self.resolve_host_exe)() {
            Ok(path) => path,
            Err(error) => {
                tracing::warn!(
                    %error,
                    "could not resolve quartz-host.exe path; skipping browser host registration"
                );
                return;
            }
        };
        let host_exe_str = match path_to_utf8(&host_exe, || ManageBrowserHostsError::EncodeHostPath)
        {
            Ok(path) => path,
            Err(error) => {
                tracing::warn!(
                    %error,
                    "quartz-host.exe path is not valid UTF-8; skipping browser host registration"
                );
                return;
            }
        };
        if self.fs.file_presence(&host_exe) == FilePresence::Absent {
            tracing::warn!(
                path = %host_exe.display(),
                "quartz-host.exe not found beside quartz.exe; skipping automatic browser host registration"
            );
            return;
        }

        for browser in ALL_BROWSERS {
            self.register_browser(browser, host_exe_str);
        }
    }
}
