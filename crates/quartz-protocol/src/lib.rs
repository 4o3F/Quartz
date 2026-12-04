//! Shared IPC data types, framing, permissions, and startup failures.

/// Maximum outstanding requests per connection, shared by the core and browser host (04 §2).
pub const MAX_IN_FLIGHT_REQUESTS: usize = 64;

pub mod annotations;
pub mod app_icon;
pub mod browser;
pub mod browser_hosts;
pub mod categories;
pub mod client_request;
pub mod data;
mod envelope;
mod error;
pub mod facts;
mod frame;
mod handshake;
mod op;
pub mod query;
mod role;
pub mod rules;
pub mod selfreg;
pub mod settings;
pub mod startup_error;
pub mod state;
pub mod status;
pub mod timed;
pub mod topic;

pub use envelope::{
    Envelope, Event, EventSeq, Progress, Request, RequestId, Response, ResponseOutcome,
};
pub use error::{ErrorKind, ProtocolError, RuleSetVersion};
pub use frame::{
    BROWSER_MAX_FRAME_LEN, DecodeJsonError, EncodeFrameError, MAX_FRAME_LEN, decode_json,
    encode_json, encode_json_with_limit,
};
#[cfg(feature = "codec")]
pub use frame::{browser_frame_codec, frame_codec, frame_codec_with_max_len};
pub use handshake::{
    ClientVersion, CoreVersion, Hello, HelloResponse, HelloRole, InstanceId, NegotiateProtoError,
    PROTOCOL_VERSION, ParseHelloError, ParseProtoRangeError, ProtoRange, ProtoVersion, UiHello,
    UiState,
};
pub use op::{ControlBody, ControlOp, Op, OpFamily};
pub use quartz_types::{
    BuiltinCategory, CategoryColor, CategoryTendency, GenerateUuidError, PaletteSlot,
    ParseUuidError, RuleField, RuleOperator, Uuid,
};
pub use role::{AuthorizeOpError, AuthorizeTopicError, Role};
/// Raw JSON at the protocol envelope boundary.
pub use serde_json::{Error as JsonError, Value as JsonValue};
