//! The subject selected in the details sidebar.
use super::{application::AppId, ranking::DocumentId, segment::SegmentId, time::TimeSpan};

/// What the details sidebar is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum DetailsSubject {
    Segment(SegmentId),
    MainBlock(TimeSpan),
    App(AppId),
    Document(DocumentId),
}
