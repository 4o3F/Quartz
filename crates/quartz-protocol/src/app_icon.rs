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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Op, Role, client_request::CoreRequest as _};
    #[test]
    fn app_icon_is_ui_only_and_rejects_extra_fields() {
        assert!(Role::Ui.authorize(Op::AppIcon).is_ok());
        for role in [Role::Cli, Role::Browser, Role::External] {
            assert!(role.authorize(Op::AppIcon).is_err());
        }
        let request = AppIconRequest {
            app_id: ApplicationId(42),
        };
        assert_eq!(
            request.body().expect("body"),
            serde_json::json!({"app_id":42})
        );
        assert!(
            serde_json::from_value::<AppIconRequest>(
                serde_json::json!({"app_id":42,"path":"foreign.exe"})
            )
            .is_err()
        );
    }
}
