//! Shared UTC and monotonic clipping calculations.

use quartz_domain::{capture::limits::UTC_DAY_MS, facts::QueryRange};

/// Linearly interpolates a monotonic timestamp with i128 intermediates.
pub(super) fn interpolate_mono(
    start_utc: i64,
    end_utc: i64,
    start_mono: i64,
    end_mono: i64,
    cut_utc: i64,
) -> i64 {
    if cut_utc <= start_utc || end_utc <= start_utc || end_mono <= start_mono {
        return start_mono;
    }
    if cut_utc >= end_utc {
        return end_mono;
    }
    let utc_span = i128::from(end_utc) - i128::from(start_utc);
    let mono_span = i128::from(end_mono) - i128::from(start_mono);
    let offset = i128::from(cut_utc) - i128::from(start_utc);
    let interpolated = i128::from(start_mono) + (mono_span * offset) / utc_span;
    i64::try_from(interpolated).expect("interpolated monotonic timestamp fits within i64 endpoints")
}

/// Splits a half-open UTC span along UTC-midnight boundaries (`k * UTC_DAY_MS`).
pub(super) fn utc_day_chunks(span: QueryRange) -> Vec<QueryRange> {
    let mut chunks = Vec::new();
    let mut cursor = span.start;
    while cursor < span.end {
        let next_midnight = (cursor.div_euclid(UTC_DAY_MS) + 1)
            .checked_mul(UTC_DAY_MS)
            .unwrap_or(span.end);
        let chunk_end = next_midnight.min(span.end);
        chunks.push(QueryRange {
            start: cursor,
            end: chunk_end,
        });
        cursor = chunk_end;
    }
    chunks
}

/// Time bounds of an open row after deleting the preceding range.
#[derive(Debug, Clone, Copy)]
pub(super) struct OpenTail {
    pub(super) start_mono: i64,
    pub(super) confirmed_utc: i64,
    pub(super) confirmed_mono: i64,
}
impl OpenTail {
    pub(super) fn clip(utc: QueryRange, mono: QueryRange, deleted_end: i64) -> Self {
        if utc.end > deleted_end {
            Self {
                start_mono: interpolate_mono(utc.start, utc.end, mono.start, mono.end, deleted_end),
                confirmed_utc: utc.end,
                confirmed_mono: mono.end,
            }
        } else {
            Self {
                start_mono: mono.end,
                confirmed_utc: deleted_end,
                confirmed_mono: mono.end,
            }
        }
    }
}
