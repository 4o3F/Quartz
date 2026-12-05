use std::path::{Path, PathBuf};
use std::sync::Mutex;

use quartz_schema::browser::BrowserKind;

use super::{
    BrowserHostFs, BrowserHostRegistry, BrowserHostsPort, FilePresence, ManageBrowserHostsError,
    NativeHostManager, RegistryHostEntry,
};

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Fault mode for the in-memory browser host registry fake.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum FakeBrowserHostRegistryFault {
    #[default]
    None,
    FailRead,
    FailWrite,
}

#[derive(Debug, Default)]
struct FakeRegistryState {
    entries: BTreeMap<BrowserKind, RegistryHostEntry>,
    faults: BTreeMap<BrowserKind, FakeBrowserHostRegistryFault>,
    write_count: usize,
}

/// In-memory `BrowserHostRegistry` fake so tests never touch HKCU.
#[derive(Debug, Clone, Default)]
pub struct FakeBrowserHostRegistry {
    state: Arc<Mutex<FakeRegistryState>>,
}

impl FakeBrowserHostRegistry {
    #[cfg(test)]
    pub fn set_entry(&self, browser: BrowserKind, entry: RegistryHostEntry) {
        let mut state = self.state.lock().expect("fake host registry lock");
        if entry == RegistryHostEntry::Absent {
            state.entries.remove(&browser);
        } else {
            state.entries.insert(browser, entry);
        }
    }

    #[cfg(test)]
    pub fn entry(&self, browser: BrowserKind) -> RegistryHostEntry {
        self.state
            .lock()
            .expect("fake host registry lock")
            .entries
            .get(&browser)
            .cloned()
            .unwrap_or(RegistryHostEntry::Absent)
    }

    #[cfg(test)]
    pub fn set_browser_fault(&self, browser: BrowserKind, fault: FakeBrowserHostRegistryFault) {
        let mut state = self.state.lock().expect("fake host registry lock");
        if fault == FakeBrowserHostRegistryFault::None {
            state.faults.remove(&browser);
        } else {
            state.faults.insert(browser, fault);
        }
    }

    #[cfg(test)]
    pub fn write_count(&self) -> usize {
        self.state
            .lock()
            .expect("fake host registry lock")
            .write_count
    }
}

impl BrowserHostRegistry for FakeBrowserHostRegistry {
    fn read_default_value(
        &self,
        browser: BrowserKind,
    ) -> Result<RegistryHostEntry, ManageBrowserHostsError> {
        let state = self.state.lock().expect("fake host registry lock");
        if state.faults.get(&browser).copied() == Some(FakeBrowserHostRegistryFault::FailRead) {
            return Err(ManageBrowserHostsError::ReadHostRegistry {
                browser,
                source: Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "simulated registry read failure",
                )),
            });
        }
        Ok(state
            .entries
            .get(&browser)
            .cloned()
            .unwrap_or(RegistryHostEntry::Absent))
    }

    fn write_default_value(
        &self,
        browser: BrowserKind,
        manifest_path: &str,
    ) -> Result<(), ManageBrowserHostsError> {
        let mut state = self.state.lock().expect("fake host registry lock");
        if state.faults.get(&browser).copied() == Some(FakeBrowserHostRegistryFault::FailWrite) {
            return Err(ManageBrowserHostsError::WriteHostRegistry {
                browser,
                source: Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "simulated registry write failure",
                )),
            });
        }
        state.write_count += 1;
        state
            .entries
            .insert(browser, RegistryHostEntry::Value(manifest_path.to_owned()));
        Ok(())
    }
}

#[derive(Debug, Default)]
struct FakeFsState {
    files: BTreeMap<PathBuf, String>,
    unreadable: BTreeSet<PathBuf>,
    write_count: usize,
}

/// In-memory `BrowserHostFs` fake so tests never touch `%LOCALAPPDATA%\Quartz`.
#[derive(Debug, Clone, Default)]
pub struct FakeBrowserHostFs {
    state: Arc<Mutex<FakeFsState>>,
}

impl FakeBrowserHostFs {
    pub fn insert_file(&self, path: impl Into<PathBuf>, contents: impl Into<String>) {
        self.state
            .lock()
            .expect("fake host fs lock")
            .files
            .insert(path.into(), contents.into());
    }

    #[cfg(test)]
    pub fn remove_file(&self, path: &Path) {
        self.state
            .lock()
            .expect("fake host fs lock")
            .files
            .remove(path);
    }

    #[cfg(test)]
    pub fn mark_unreadable(&self, path: impl Into<PathBuf>) {
        self.state
            .lock()
            .expect("fake host fs lock")
            .unreadable
            .insert(path.into());
    }

    #[cfg(test)]
    pub fn read_file(&self, path: &Path) -> Option<String> {
        self.state
            .lock()
            .expect("fake host fs lock")
            .files
            .get(path)
            .cloned()
    }

    pub fn exists(&self, path: &Path) -> bool {
        self.state
            .lock()
            .expect("fake host fs lock")
            .files
            .contains_key(path)
    }

    #[cfg(test)]
    pub fn write_count(&self) -> usize {
        self.state.lock().expect("fake host fs lock").write_count
    }
}

impl BrowserHostFs for FakeBrowserHostFs {
    fn file_presence(&self, path: &Path) -> FilePresence {
        if self.exists(path) {
            FilePresence::Present
        } else {
            FilePresence::Absent
        }
    }

    fn read_to_string(&self, path: &Path) -> Result<Option<String>, ManageBrowserHostsError> {
        let state = self.state.lock().expect("fake host fs lock");
        if state.unreadable.contains(path) {
            return Err(ManageBrowserHostsError::ReadManifestFile {
                path: path.to_path_buf(),
                source: std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "simulated unreadable manifest",
                ),
            });
        }
        Ok(state.files.get(path).cloned())
    }

    fn write_atomic(&self, path: &Path, contents: &str) -> Result<(), ManageBrowserHostsError> {
        let mut state = self.state.lock().expect("fake host fs lock");
        state.write_count += 1;
        state.files.insert(path.to_path_buf(), contents.to_owned());
        Ok(())
    }
}

/// Test fixture holding an in-memory `BrowserHostsPort` and its inspectable fakes.
#[derive(Clone)]
pub struct FakeBrowserHosts {
    pub port: Arc<dyn BrowserHostsPort>,
    pub registry: FakeBrowserHostRegistry,
    pub fs: FakeBrowserHostFs,
    pub manifests_dir: PathBuf,
    #[cfg(test)]
    host_exe: Arc<Mutex<PathBuf>>,
}

impl std::fmt::Debug for FakeBrowserHosts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeBrowserHosts")
            .field("registry", &self.registry)
            .field("fs", &self.fs)
            .field("manifests_dir", &self.manifests_dir)
            .finish_non_exhaustive()
    }
}

impl Default for FakeBrowserHosts {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeBrowserHosts {
    pub fn new() -> Self {
        let manifests_dir = PathBuf::from(r"C:\Users\test\AppData\Local\Quartz\native-hosts");
        let initial_host_exe = PathBuf::from(r"C:\Program Files\Quartz\quartz-host.exe");
        let registry = FakeBrowserHostRegistry::default();
        let fs = FakeBrowserHostFs::default();
        fs.insert_file(&initial_host_exe, "host-binary-placeholder");
        let host_exe = Arc::new(Mutex::new(initial_host_exe));
        let host_exe_for_closure = Arc::clone(&host_exe);
        let port: Arc<dyn BrowserHostsPort> = Arc::new(NativeHostManager::new(
            registry.clone(),
            fs.clone(),
            manifests_dir.clone(),
            move || Ok(host_exe_for_closure.lock().expect("host exe lock").clone()),
        ));
        Self {
            port,
            registry,
            fs,
            manifests_dir,
            #[cfg(test)]
            host_exe,
        }
    }

    #[cfg(test)]
    pub fn set_host_exe(&self, path: impl Into<PathBuf>) {
        *self.host_exe.lock().expect("host exe lock") = path.into();
    }

    #[cfg(test)]
    pub fn host_exe(&self) -> PathBuf {
        self.host_exe.lock().expect("host exe lock").clone()
    }
}

/// Builds a ready-to-use in-memory `BrowserHostsPort` for IPC and runtime tests.
pub fn in_memory_browser_hosts() -> Arc<dyn BrowserHostsPort> {
    FakeBrowserHosts::new().port
}
