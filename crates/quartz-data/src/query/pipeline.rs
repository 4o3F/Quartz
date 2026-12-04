//! Pure, resumable boundary sweep and day/timeline aggregation.

mod aggregate;
mod arena;
mod sweep;
mod timeline;

pub(crate) use aggregate::DayAccumulator;
#[cfg(test)]
pub(crate) use aggregate::DayAggregation;
pub(crate) use arena::CategorySource;
pub use arena::{Activity, DerivedSegment, DerivedSegments, SegmentFacts};
pub use sweep::Pipeline;
#[cfg(test)]
pub(super) use timeline::PROJECTED_SEGMENTS;
pub use timeline::TimelineProjection;

/// Bounds each compute turn independently of the size of the query range.
pub(crate) const QUERY_BATCH_ROWS: usize = 256;

#[derive(Debug, snafu::Snafu)]
pub enum DeriveSegmentsError {
    #[snafu(display("capture row has no enclosing clock segment"))]
    MissingClock,
    #[snafu(display("capture row has invalid segment-local boundaries"))]
    InvalidSpan,
}
