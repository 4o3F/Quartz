//! Snapshot fact inputs and duration clipping for pipeline-internal segments.

pub use quartz_domain::facts::QueryRange;
pub(crate) use quartz_domain::facts::{
    Availability, CaptureLevel, ClockSegment, FactId, Foreground, ForegroundKind,
};

impl super::pipeline::DerivedSegment {
    pub(crate) fn duration_within(&self, range: QueryRange) -> i64 {
        self.span.within(range)
    }
}

#[cfg(test)]
pub(crate) use quartz_domain::facts::FactSpan;

pub use crate::store::query::InputRow;
pub(crate) use crate::store::query::QueryAnnotation;
