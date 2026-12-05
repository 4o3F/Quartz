use quartz_schema::browser::BrowserKind;
use quartz_types::{CHROMIUM_EXTENSION_ID, FIREFOX_EXTENSION_ID};
use serde::{Deserialize, Serialize};

use super::ManageBrowserHostsError;

/// Native Messaging host name shared by Chrome, Edge, and Firefox (05 §2.1).
pub(crate) const NATIVE_HOST_NAME: &str = "dev.4o3f.quartz";

/// Human-readable description written into Native Messaging host manifests.
const NATIVE_HOST_DESCRIPTION: &str = "Quartz browser activity host";

/// Native Messaging transport type required by all supported browsers.
const NATIVE_HOST_TYPE: &str = "stdio";

/// Shared manifest file name used by Chrome and Edge under `native-hosts/`.
pub(crate) const CHROMIUM_MANIFEST_FILE: &str = "dev.4o3f.quartz.chrome.json";

/// Manifest file name used by Firefox under `native-hosts/`.
pub(crate) const FIREFOX_MANIFEST_FILE: &str = "dev.4o3f.quartz.firefox.json";

/// Returns the manifest file name used by a browser family.
#[must_use]
pub(crate) const fn manifest_file_name(browser: BrowserKind) -> &'static str {
    match browser {
        BrowserKind::Chrome | BrowserKind::Edge => CHROMIUM_MANIFEST_FILE,
        BrowserKind::Firefox => FIREFOX_MANIFEST_FILE,
    }
}

/// Returns the Chromium `allowed_origins` entry for the fixed Quartz extension ID.
#[must_use]
pub(crate) fn chromium_allowed_origin() -> String {
    format!("chrome-extension://{CHROMIUM_EXTENSION_ID}/")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ChromiumHostManifest {
    name: String,
    description: String,
    path: String,
    #[serde(rename = "type")]
    host_type: String,
    allowed_origins: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FirefoxHostManifest {
    name: String,
    description: String,
    path: String,
    #[serde(rename = "type")]
    host_type: String,
    allowed_extensions: Vec<String>,
}

pub(super) fn serialize_manifest(
    browser: BrowserKind,
    host_exe: &str,
) -> Result<String, ManageBrowserHostsError> {
    let rendered = match browser {
        BrowserKind::Chrome | BrowserKind::Edge => {
            serde_json::to_string_pretty(&ChromiumHostManifest {
                name: NATIVE_HOST_NAME.to_owned(),
                description: NATIVE_HOST_DESCRIPTION.to_owned(),
                path: host_exe.to_owned(),
                host_type: NATIVE_HOST_TYPE.to_owned(),
                allowed_origins: vec![chromium_allowed_origin()],
            })
        }
        BrowserKind::Firefox => serde_json::to_string_pretty(&FirefoxHostManifest {
            name: NATIVE_HOST_NAME.to_owned(),
            description: NATIVE_HOST_DESCRIPTION.to_owned(),
            path: host_exe.to_owned(),
            host_type: NATIVE_HOST_TYPE.to_owned(),
            allowed_extensions: vec![FIREFOX_EXTENSION_ID.to_owned()],
        }),
    }
    .map_err(|source| ManageBrowserHostsError::SerializeManifest { source })?;
    Ok(format!("{rendered}\n"))
}

pub(super) fn manifest_matches(
    browser: BrowserKind,
    raw_json: &str,
    expected_host_exe: &str,
) -> bool {
    match browser {
        BrowserKind::Chrome | BrowserKind::Edge => {
            let Ok(parsed) = serde_json::from_str::<ChromiumHostManifest>(raw_json) else {
                return false;
            };
            parsed.name == NATIVE_HOST_NAME
                && parsed.host_type == NATIVE_HOST_TYPE
                && parsed.path == expected_host_exe
                && parsed.allowed_origins.as_slice() == [chromium_allowed_origin()]
        }
        BrowserKind::Firefox => {
            let Ok(parsed) = serde_json::from_str::<FirefoxHostManifest>(raw_json) else {
                return false;
            };
            parsed.name == NATIVE_HOST_NAME
                && parsed.host_type == NATIVE_HOST_TYPE
                && parsed.path == expected_host_exe
                && parsed.allowed_extensions.as_slice() == [FIREFOX_EXTENSION_ID]
        }
    }
}
