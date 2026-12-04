//! Locale-aware text: typed message ids and the formatter that fills them (10 section 6.1).

mod bytes;
mod formatter;
mod message;
#[cfg(any(test, feature = "preview"))]
pub(crate) mod preview;

pub(crate) use formatter::Formatter;
#[cfg(windows)]
pub(crate) use formatter::SourceText;
pub(crate) use message::{Arg, Msg};
