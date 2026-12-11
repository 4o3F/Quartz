use quartz_types::McpPrivacy;

use super::{RowVisibility, SettingsEffect, SettingsPage, SettingsValues};
use crate::request::LoadDataError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum McpPrivacyConfirm {
    #[default]
    None,
    Pending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum McpWriteConfirm {
    #[default]
    None,
    Pending,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum McpBinaryStatus {
    Available(String),
    Missing(String),
    Unknown,
}

impl std::fmt::Debug for McpBinaryStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Available(_) => "Available([redacted])",
            Self::Missing(_) => "Missing([redacted])",
            Self::Unknown => "Unknown",
        })
    }
}

pub(crate) fn build_claude_desktop_config_json(exe_path: &str) -> String {
    let config = serde_json::json!({ "mcpServers": { "quartz": { "command": exe_path } } });
    serde_json::to_string_pretty(&config).expect("MCP config contains only JSON string values")
}

impl SettingsValues {
    pub(crate) const fn mcp_subrows_visibility(&self) -> RowVisibility {
        if self.mcp.enabled {
            RowVisibility::Visible
        } else {
            RowVisibility::Hidden
        }
    }
}

impl SettingsPage {
    pub(crate) fn set_mcp_binary(&mut self, status: McpBinaryStatus) {
        self.mcp_binary = status;
    }

    pub(crate) const fn mcp_binary(&self) -> &McpBinaryStatus {
        &self.mcp_binary
    }

    pub(crate) const fn saving_mcp(&self) -> bool {
        self.preferences.saving_mcp()
    }

    pub(crate) const fn saving_mcp_enabled(&self) -> bool {
        self.preferences.saving_mcp_enabled()
    }

    pub(crate) const fn saving_mcp_privacy(&self) -> bool {
        self.preferences.saving_mcp_privacy()
    }

    pub(crate) const fn saving_mcp_write(&self) -> bool {
        self.preferences.saving_mcp_write()
    }

    pub(crate) const fn mcp_error(&self) -> Option<&LoadDataError> {
        self.preferences.mcp_error()
    }

    pub(crate) const fn mcp_privacy_confirm(&self) -> McpPrivacyConfirm {
        self.preferences.mcp_privacy_confirm()
    }

    pub(crate) const fn mcp_write_confirm(&self) -> McpWriteConfirm {
        self.preferences.mcp_write_confirm()
    }

    pub(crate) const fn displayed_mcp_privacy(&self) -> Option<McpPrivacy> {
        self.preferences.displayed_mcp_privacy()
    }

    pub(crate) fn change_mcp_enabled(&mut self, enabled: bool) -> SettingsEffect {
        self.preferences.change_mcp_enabled(enabled)
    }

    pub(crate) fn select_mcp_privacy(&mut self, target: McpPrivacy) -> SettingsEffect {
        self.preferences.select_mcp_privacy(target)
    }

    pub(crate) fn confirm_mcp_privacy(&mut self) -> SettingsEffect {
        self.preferences.confirm_mcp_privacy()
    }

    pub(crate) fn cancel_mcp_privacy(&mut self) {
        self.preferences.cancel_mcp_privacy();
    }

    pub(crate) fn change_mcp_write(&mut self, allow_write: bool) -> SettingsEffect {
        self.preferences.change_mcp_write(allow_write)
    }

    pub(crate) fn confirm_mcp_write(&mut self) -> SettingsEffect {
        self.preferences.confirm_mcp_write()
    }

    pub(crate) fn cancel_mcp_write(&mut self) {
        self.preferences.cancel_mcp_write();
    }
}
