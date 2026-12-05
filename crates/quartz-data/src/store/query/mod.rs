//! Bounded typed snapshot reads for the query pipeline; Diesel stays in storage.

use crate::store::{ReadOnlyStore, query_error::ReadQueryError};
use quartz_domain::facts::{ApplicationId, ApplicationRef, ClockSegmentId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

mod cursor;
mod decode;
mod dictionary;
mod facts;
mod icons;
mod input;
mod lookup;
mod saved_annotations;
mod scans;
mod snapshot;
mod transaction;
mod web;

pub(super) use cursor::{AvailabilityCursor, ScanCursor, StartCursor, StoredRunId};
use dictionary::TextDictionary;
pub use icons::IconSource;
pub use input::{InputRow, QueryAnnotation, WebInterval};
pub(crate) use saved_annotations::AnnotationScan;
use transaction::SnapshotTransaction;
use web::WebScanCursor;

/// Bounds each SQLite fact scan before the database loop services pending writes.
pub(crate) const READ_BATCH_ROWS: usize = 1024;

/// Owns the read transaction across DB-loop turns, rolling it back on every exit path.
pub struct ReadSnapshot {
    reader: Option<ReadOnlyStore>,
    transaction: SnapshotTransaction,
    cursor: ScanCursor,
    web_cursor: WebScanCursor,
    applications: BTreeMap<ApplicationId, Arc<ApplicationRef>>,
    clocks: BTreeSet<ClockSegmentId>,
    titles: TextDictionary,
    window_classes: TextDictionary,
    domains: TextDictionary,
}
impl std::fmt::Debug for ReadSnapshot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReadSnapshot")
            .field("cursor", &self.cursor)
            .finish_non_exhaustive()
    }
}

#[cfg(any(test, feature = "test-support"))]
use crate::store::{
    Store,
    enums::{self, IntegerCode},
    rows::ClockSegmentsRow,
    schema::{applications, capture_runs, clock_segments, intervals, titles},
};
#[cfg(any(test, feature = "test-support"))]
use diesel::{ExpressionMethods, NullableExpressionMethods, QueryDsl, RunQueryDsl};
#[cfg(any(test, feature = "test-support"))]
use quartz_domain::capture::limits::UTC_DAY_MS;

#[cfg(test)]
use crate::store::{
    rows::AvailabilityIntervalsRow,
    schema::{availability_intervals, window_instances},
};
#[cfg(test)]
use dictionary::MAX_RETAINED_APPLICATIONS;
#[cfg(test)]
use diesel::SelectableHelper;
#[cfg(test)]
use quartz_domain::facts::{FactId, QueryRange};

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(test)]
mod tests;
