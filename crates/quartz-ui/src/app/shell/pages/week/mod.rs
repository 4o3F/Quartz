mod host;
mod logic;
mod screen;
mod view;
pub(in crate::app::shell) use screen::WeekScreen;
#[cfg(feature = "preview")]
mod preview;
