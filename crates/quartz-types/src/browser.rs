//! Browser families and extension window state values.

use serde::{Deserialize, Serialize};

const CHROME_EXE_NAME: &str = "chrome.exe";
const EDGE_EXE_NAME: &str = "msedge.exe";
const FIREFOX_EXE_NAME: &str = "firefox.exe";

/// Fixed Chromium (Chrome/Edge) extension ID derived from the manifest public key (05 §1.1).
pub const CHROMIUM_EXTENSION_ID: &str = "hmhnlfjafbcngnjgafhphcmljgldbakm";

/// Fixed Firefox add-on ID (05 §1.1).
pub const FIREFOX_EXTENSION_ID: &str = "quartz@4o3f.dev";

/// Returns the fixed extension identifier for a browser family (05 §1.1).
#[must_use]
pub const fn extension_id_for_browser(browser: BrowserKind) -> &'static str {
    match browser {
        BrowserKind::Chrome | BrowserKind::Edge => CHROMIUM_EXTENSION_ID,
        BrowserKind::Firefox => FIREFOX_EXTENSION_ID,
    }
}

/// Supported browser families reported by the extension (05 §1.1).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    strum::IntoStaticStr,
    strum::VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum BrowserKind {
    /// Google Chrome.
    Chrome,
    /// Microsoft Edge.
    Edge,
    /// Mozilla Firefox.
    Firefox,
}

/// Whether a browser window is currently focused (05 §1.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "bool", into = "bool")]
pub enum BrowserFocus {
    /// A window belonging to this browser profile has focus.
    Focused,
    /// No window belonging to this browser profile has focus.
    #[default]
    Unfocused,
}
impl From<bool> for BrowserFocus {
    fn from(value: bool) -> Self {
        if value {
            Self::Focused
        } else {
            Self::Unfocused
        }
    }
}
impl From<BrowserFocus> for bool {
    fn from(value: BrowserFocus) -> Self {
        value == BrowserFocus::Focused
    }
}

/// Browser window display state reported by the extension (05 §1.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserWindowState {
    /// Standard restored window.
    Normal,
    /// Maximized window.
    Maximized,
    /// Minimized window.
    Minimized,
    /// Fullscreen window.
    Fullscreen,
}

/// Whether the reported tab is producing audio (05 §1.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "bool", into = "bool")]
pub enum BrowserAudible {
    /// The tab is currently audible.
    Audible,
    /// The tab is silent.
    #[default]
    Silent,
}
impl From<bool> for BrowserAudible {
    fn from(value: bool) -> Self {
        if value { Self::Audible } else { Self::Silent }
    }
}
impl From<BrowserAudible> for bool {
    fn from(value: BrowserAudible) -> Self {
        value == BrowserAudible::Audible
    }
}

impl BrowserKind {
    /// Returns the lowercase Windows executable filename for this browser family.
    #[must_use]
    pub const fn exe_name(self) -> &'static str {
        match self {
            Self::Chrome => CHROME_EXE_NAME,
            Self::Edge => EDGE_EXE_NAME,
            Self::Firefox => FIREFOX_EXE_NAME,
        }
    }

    /// Maps an executable filename to a supported browser family.
    #[must_use]
    pub fn from_exe_name(exe_name: &str) -> Option<Self> {
        if exe_name.eq_ignore_ascii_case(CHROME_EXE_NAME) {
            Some(Self::Chrome)
        } else if exe_name.eq_ignore_ascii_case(EDGE_EXE_NAME) {
            Some(Self::Edge)
        } else if exe_name.eq_ignore_ascii_case(FIREFOX_EXE_NAME) {
            Some(Self::Firefox)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_extension_identities_remain_fixed() {
        for (browser, expected) in [
            (BrowserKind::Chrome, "hmhnlfjafbcngnjgafhphcmljgldbakm"),
            (BrowserKind::Edge, "hmhnlfjafbcngnjgafhphcmljgldbakm"),
            (BrowserKind::Firefox, "quartz@4o3f.dev"),
        ] {
            assert_eq!(extension_id_for_browser(browser), expected);
        }
    }
}
