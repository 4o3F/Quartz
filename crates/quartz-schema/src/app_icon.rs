//! Lazy application icon requests.
use crate::query::ApplicationId;
use serde::{Deserialize, Serialize};

/// Requests a 32-pixel icon for a persisted application.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppIconRequest {
    /// Application identifier returned by a query.
    pub app_id: ApplicationId,
}
/// An RGBA PNG, or absence when the executable or its icon is unavailable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppIconResponse {
    /// Encoded PNG bytes; null means that the UI should retain its glyph.
    pub png: Option<Vec<u8>>,
}
