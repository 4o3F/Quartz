//! Locale-aware text: typed message ids and the formatter that fills them (10 section 6.1).

mod bytes;
pub(crate) mod categories;
mod formatter;
mod message;
#[cfg(any(test, feature = "preview"))]
pub(crate) mod preview;
pub(crate) mod rules;
pub(crate) mod selfreg;
pub(crate) mod settings;
pub(crate) mod today;

pub(crate) use formatter::Formatter;
pub(crate) use message::{Arg, Msg};
#[cfg(windows)]
pub(crate) use today::SourceText;
