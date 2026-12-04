pub(in crate::app::shell) mod host;
mod rule_editor;
mod rule_import;
mod screen;
mod state;
mod unclassified;
pub(in crate::app::shell) mod view;
pub(in crate::app::shell) use screen::RulesContext;
pub(in crate::app::shell) use screen::RulesScreen;
mod app_icons;
#[cfg(feature = "preview")]
mod preview;
