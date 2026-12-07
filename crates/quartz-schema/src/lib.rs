//! Serializable IPC request, response, event, and shared value types.

pub mod annotations;
pub mod app_icon;
pub mod browser;
pub mod browser_hosts;
pub mod categories;
pub mod data;
pub mod facts;
mod handshake;
pub mod query;
pub mod rules;
pub mod selfreg;
pub mod settings;
pub mod startup_error;
pub mod state;
pub mod status;
pub mod timed;
pub mod topic;
mod version;

pub use handshake::{
    ClientVersion, CoreVersion, HelloResponse, InstanceId, NegotiateProtoError,
    ParseProtoRangeError, ProtoRange, ProtoVersion, UiHello, UiState,
};
pub use quartz_types::{
    BuiltinCategory, CategoryColor, CategoryTendency, GenerateUuidError, PaletteSlot,
    ParseUuidError, RuleField, RuleOperator, Uuid, WebPageKind,
};
pub use version::RuleSetVersion;
