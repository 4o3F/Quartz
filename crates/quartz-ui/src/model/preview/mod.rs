//! Model support for fixed preview data and model tests.
pub(in crate::model) mod details;
pub(in crate::model) mod rule;
#[cfg(feature = "preview")]
pub(crate) mod sample;
