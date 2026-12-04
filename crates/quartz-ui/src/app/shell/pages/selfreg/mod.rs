mod adjudicate_panel;
pub(in crate::app::shell) mod host;
mod policy_tree;
mod screen;
mod view;
pub(in crate::app::shell) use screen::SelfRegContext;
pub(in crate::app::shell) use screen::SelfRegScreen;
#[cfg(feature = "preview")]
mod preview;
