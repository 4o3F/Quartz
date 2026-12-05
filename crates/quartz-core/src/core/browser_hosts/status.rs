use quartz_schema::{
    browser::BrowserKind,
    browser_hosts::{
        BrowserHostConnection, BrowserHostEntry, BrowserHostRegistration,
        BrowserHostsStatusResponse,
    },
};

use super::files::path_to_utf8;
use super::manifest::manifest_matches;
use super::{
    BrowserHostFs, BrowserHostRegistry, FilePresence, ManageBrowserHostsError, NativeHostManager,
    RegistryHostEntry,
};

/// Fixed order of browsers returned in `browser_hosts.status` responses.
pub(super) const ALL_BROWSERS: [BrowserKind; 3] =
    [BrowserKind::Chrome, BrowserKind::Edge, BrowserKind::Firefox];

impl<R: BrowserHostRegistry, F: BrowserHostFs> NativeHostManager<R, F> {
    fn evaluate_registration(
        &self,
        browser: BrowserKind,
        expected_host_exe: &str,
    ) -> Result<BrowserHostRegistration, ManageBrowserHostsError> {
        let manifest_path = self.manifest_path(browser);
        let expected_manifest = path_to_utf8(&manifest_path, || {
            ManageBrowserHostsError::EncodeManifestPath
        })?;

        let entry = match self.registry.read_default_value(browser) {
            Ok(entry) => entry,
            Err(error) => {
                tracing::warn!(
                    ?browser,
                    %error,
                    "native host registry key could not be read; reporting needs_repair"
                );
                return Ok(BrowserHostRegistration::NeedsRepair);
            }
        };

        match entry {
            RegistryHostEntry::Absent | RegistryHostEntry::WithoutStringValue => {
                Ok(BrowserHostRegistration::NeedsRepair)
            }
            RegistryHostEntry::Value(registered_path) => {
                if registered_path != expected_manifest {
                    return Ok(BrowserHostRegistration::NeedsRepair);
                }
                let raw_manifest = match self.fs.read_to_string(&manifest_path) {
                    Ok(Some(contents)) => contents,
                    Ok(None) => return Ok(BrowserHostRegistration::NeedsRepair),
                    Err(error) => {
                        tracing::warn!(
                            ?browser,
                            %error,
                            "native host manifest could not be read; reporting needs_repair"
                        );
                        return Ok(BrowserHostRegistration::NeedsRepair);
                    }
                };
                if manifest_matches(browser, &raw_manifest, expected_host_exe) {
                    Ok(BrowserHostRegistration::Registered)
                } else {
                    Ok(BrowserHostRegistration::NeedsRepair)
                }
            }
        }
    }

    pub(super) fn collect_status(
        &self,
    ) -> Result<BrowserHostsStatusResponse, ManageBrowserHostsError> {
        let host_exe = (self.resolve_host_exe)()?;
        let expected_host_exe =
            path_to_utf8(&host_exe, || ManageBrowserHostsError::EncodeHostPath)?;
        let host_presence = self.fs.file_presence(&host_exe);
        let mut hosts = Vec::with_capacity(ALL_BROWSERS.len());
        for browser in ALL_BROWSERS {
            let registration = match host_presence {
                FilePresence::Absent => BrowserHostRegistration::HostMissing,
                FilePresence::Present => self.evaluate_registration(browser, expected_host_exe)?,
            };
            hosts.push(BrowserHostEntry {
                browser,
                registration,
                connected: BrowserHostConnection::Disconnected,
            });
        }
        Ok(BrowserHostsStatusResponse { hosts })
    }
}
