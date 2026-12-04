//! IPC envelopes, operation bindings, framing, and authorization.

/// Maximum outstanding requests per connection, shared by the core and browser host (04 §2).
pub const MAX_IN_FLIGHT_REQUESTS: usize = 64;

/// Maximum encoded JSON bytes for rule diagnostics and mutation responses (200 KiB, 04 §6.3.1, §6.3.3).
pub const MAX_RULE_RESPONSE_BYTES: usize = 200 * 1024;

pub mod client_request;
mod envelope;
mod error;
mod frame;
mod handshake;
mod op;
mod role;

pub use envelope::{
    Envelope, Event, EventSeq, Progress, Request, RequestId, Response, ResponseOutcome,
};
pub use error::{ErrorKind, ProtocolError};
pub use frame::{
    BROWSER_MAX_FRAME_LEN, DecodeJsonError, EncodeFrameError, MAX_FRAME_LEN, decode_json,
    encode_json, encode_json_with_limit,
};
#[cfg(feature = "codec")]
pub use frame::{browser_frame_codec, frame_codec, frame_codec_with_max_len};
pub use handshake::{Hello, HelloRole, PROTOCOL_VERSION, ParseHelloError};
pub use op::{ControlBody, ControlOp, Op, OpFamily};

pub use role::{AuthorizeOpError, AuthorizeTopicError, Role};
/// Raw JSON at the protocol envelope boundary.
pub use serde_json::{Error as JsonError, Value as JsonValue};
