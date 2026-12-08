//! Shared request values, query results and typed failures for the UI model and transport.

use num_traits::ToPrimitive as _;
use quartz_pipe::CallCoreError;
use quartz_protocol::ErrorKind;
use quartz_schema::{
    query::{
        ApplicationId, ApplicationRank, DayMetrics, DocumentRank, DocumentRef,
        EntityClassificationRule, EntityDailyDuration, EntityTitleDuration, HourStack, PendingAway,
        ReferenceRange, TimelineSegment, WebsiteRank, WindowInstanceRef,
    },
    topic::LocalDate,
};
use snafu::Snafu;

/// A typed failure from a view request.
#[derive(Debug, Snafu)]
pub enum RequestCoreError {
    #[snafu(display("UI pipe thread is unavailable"))]
    Closed,
    #[snafu(display("Quartz core is disconnected"))]
    Disconnected,
    #[snafu(display("UI request deadline expired"))]
    Timeout,
    #[snafu(display("UI request queue is full"))]
    Busy,
    #[snafu(display("could not call Quartz core"))]
    Call { source: CallCoreError },
}

#[derive(Debug, snafu::Snafu)]
pub enum LoadDataError {
    #[snafu(display("could not request view data"))]
    Request { source: RequestCoreError },
    #[snafu(display("could not decode valid view data"))]
    InvalidData,
    #[snafu(display("view data changed while loading"))]
    Stale,
    #[snafu(display("could not load a stable data version after retrying"))]
    StaleExhausted,
}
/// Local failures have a separate namespace from core protocol errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalFailureCode {
    Timeout,
    Connection,
    InvalidResponse,
    StaleExhausted,
}
impl LocalFailureCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Timeout => "timeout",
            Self::Connection => "connection_error",
            Self::InvalidResponse => "invalid_response",
            Self::StaleExhausted => "stale_exhausted",
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadDataErrorCode {
    Protocol(ErrorKind),
    Local(LocalFailureCode),
}
impl LoadDataErrorCode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Protocol(kind) => kind.code(),
            Self::Local(code) => code.as_str(),
        }
    }
}
impl std::fmt::Display for LoadDataErrorCode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}
impl LoadDataError {
    pub fn is_busy(&self) -> bool {
        matches!(self.code(), LoadDataErrorCode::Protocol(ErrorKind::Busy))
    }
    pub fn code(&self) -> LoadDataErrorCode {
        match self {
            Self::Request {
                source:
                    RequestCoreError::Call {
                        source: CallCoreError::Protocol { kind },
                    },
            } => LoadDataErrorCode::Protocol(kind.clone()),
            Self::Request {
                source: RequestCoreError::Busy,
            } => LoadDataErrorCode::Protocol(ErrorKind::Busy),
            Self::Request {
                source: RequestCoreError::Timeout,
            } => LoadDataErrorCode::Local(LocalFailureCode::Timeout),
            Self::Request { .. } => LoadDataErrorCode::Local(LocalFailureCode::Connection),
            Self::InvalidData => LoadDataErrorCode::Local(LocalFailureCode::InvalidResponse),
            Self::Stale | Self::StaleExhausted => {
                LoadDataErrorCode::Local(LocalFailureCode::StaleExhausted)
            }
        }
    }
    #[cfg(windows)]
    pub(crate) fn is_stale(&self) -> bool {
        matches!(self, Self::Stale)
    }
}
impl From<RequestCoreError> for LoadDataError {
    fn from(source: RequestCoreError) -> Self {
        Self::Request { source }
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct DayData {
    pub date: LocalDate,
    pub bounds: UtcRange,
    pub visible: UtcRange,
    pub reference_range: Option<ReferenceRange>,
    pub metrics: DayMetrics,
    pub hours: Vec<HourStack>,
    pub applications: Vec<ApplicationRank>,
    pub documents: Vec<DocumentRank>,
    pub websites: Vec<WebsiteRank>,
    pub truncated: bool,
    pub timeline_truncated: bool,
    pub categories: Vec<TimelineSegment>,
    pub raw: Vec<TimelineSegment>,
    pub pending: Vec<PendingAway>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct DayGeneration(u64);
impl DayGeneration {
    pub fn accepts(self, generation: Self) -> bool {
        self == generation
    }
    pub fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UtcRange {
    pub start: i64,
    pub end: i64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct DetailGeneration(DayGeneration);
impl DetailGeneration {
    pub fn next(self) -> Self {
        Self(self.0.next())
    }
    pub fn accepts(self, incoming: Self) -> bool {
        self == incoming
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetailTarget {
    Segment {
        range: UtcRange,
        app: Option<ApplicationId>,
        window_instance: Option<WindowInstanceRef>,
    },
    App(ApplicationId),
    Document {
        document_ref: DocumentRef,
        reference_range: ReferenceRange,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailRequest {
    pub date: LocalDate,
    pub target: DetailTarget,
}
impl DetailRequest {
    pub fn app(&self) -> Option<ApplicationId> {
        match &self.target {
            DetailTarget::App(app) | DetailTarget::Segment { app: Some(app), .. } => Some(*app),
            DetailTarget::Segment { app: None, .. } | DetailTarget::Document { .. } => None,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntityKey {
    App(ApplicationId),
    Document(DocumentRef),
}
#[derive(Debug)]
pub struct DetailData {
    pub request: DetailRequest,
    pub intervals: Vec<TimelineSegment>,
    pub entities: Vec<EntityData>,
}
#[derive(Debug)]
pub struct EntityData {
    pub entity: EntityKey,
    pub daily: Vec<EntityDailyDuration>,
    pub titles: Vec<EntityTitleDuration>,
    pub rules: Vec<EntityClassificationRule>,
}
/// Per-day progress reported by the core for an in-flight multi-day query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QueryProgress {
    /// Completed logical days so far.
    pub done: u32,
    /// Total logical days in the query.
    pub total: u32,
}

impl QueryProgress {
    /// Completed days clamped so display never exceeds `total`.
    #[must_use]
    pub const fn clamped_done(self) -> u32 {
        if self.done > self.total {
            self.total
        } else {
            self.done
        }
    }

    /// Completion fraction in `0.0..=1.0` for rendering a determinate progress bar.
    #[must_use]
    pub fn fraction(self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        (f64::from(self.clamped_done()) / f64::from(self.total))
            .to_f32()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0)
    }
}

impl From<quartz_protocol::Progress> for QueryProgress {
    fn from(progress: quartz_protocol::Progress) -> Self {
        Self {
            done: progress.done.min(progress.total),
            total: progress.total,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_codes_preserve_protocol_kinds_and_type_local_failures() {
        struct Case {
            failure: LoadDataError,
            expected: LoadDataErrorCode,
            shown: &'static str,
        }
        for case in [
            Case {
                failure: LoadDataError::Request {
                    source: RequestCoreError::Timeout,
                },
                expected: LoadDataErrorCode::Local(LocalFailureCode::Timeout),
                shown: "timeout",
            },
            Case {
                failure: LoadDataError::Request {
                    source: RequestCoreError::Disconnected,
                },
                expected: LoadDataErrorCode::Local(LocalFailureCode::Connection),
                shown: "connection_error",
            },
            Case {
                failure: LoadDataError::InvalidData,
                expected: LoadDataErrorCode::Local(LocalFailureCode::InvalidResponse),
                shown: "invalid_response",
            },
            Case {
                failure: LoadDataError::StaleExhausted,
                expected: LoadDataErrorCode::Local(LocalFailureCode::StaleExhausted),
                shown: "stale_exhausted",
            },
            Case {
                failure: LoadDataError::Request {
                    source: RequestCoreError::Busy,
                },
                expected: LoadDataErrorCode::Protocol(ErrorKind::Busy),
                shown: "busy",
            },
            Case {
                failure: LoadDataError::from(RequestCoreError::Call {
                    source: CallCoreError::Protocol {
                        kind: ErrorKind::InvalidRange,
                    },
                }),
                expected: LoadDataErrorCode::Protocol(ErrorKind::InvalidRange),
                shown: "invalid_range",
            },
        ] {
            assert_eq!(case.failure.code(), case.expected);
            assert_eq!(case.failure.code().as_str(), case.shown);
            assert_eq!(case.failure.code().to_string(), case.shown);
        }
    }
}
