mod adjudicate_panel;
pub(in crate::app::shell) mod host;
mod policy_actions;
mod policy_tree;
mod screen;
mod view;
pub(in crate::app::shell) use screen::SelfRegScreen;
#[cfg(feature = "preview")]
mod preview;

mod lifecycle;

mod form_panel;
