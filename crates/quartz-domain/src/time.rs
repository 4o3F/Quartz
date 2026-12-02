//! Shared millisecond time units and range limits.

use crate::capture::limits::UTC_DAY_MS;

/// Milliseconds in one minute.
pub const MINUTE_MS: i64 = 60 * 1000;

/// UTC timeline ranges are bounded to one leap year to limit one job's retained inputs.
pub const MAX_QUERY_RANGE_MS: i64 = 366 * UTC_DAY_MS;
