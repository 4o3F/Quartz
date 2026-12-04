//! IPC byte limits supplied to data queries by the core application.
use quartz_data::query::QueryLimits;

/// Space for the response envelope fields (`t`, `id`, `ok`, `body`).
const QUERY_ENVELOPE_RESERVE_BYTES: usize = 256;

/// Query limits shared by production callers and development tools.
pub const QUERY_LIMITS: QueryLimits = QueryLimits {
    max_response_bytes: quartz_protocol::MAX_FRAME_LEN - QUERY_ENVELOPE_RESERVE_BYTES,
    max_rule_response_bytes: quartz_protocol::MAX_RULE_RESPONSE_BYTES,
    max_document_reference_bytes: quartz_protocol::MAX_FRAME_LEN,
};
