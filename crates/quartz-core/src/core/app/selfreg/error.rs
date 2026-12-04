//! Self-regulation request and persistence failures.
use super::Receipt;
use quartz_data::{
    rules::{registry::RunRegistryCommandError, selfreg::PreparePrecedentError},
    store::{rules::ExecutePrecedentWritesError, selfreg as storage},
};
use quartz_domain::selfreg::{ctdp, rsip};
use snafu::Snafu;

#[derive(Debug, Snafu)]
#[snafu(module)]
pub enum Error {
    #[snafu(display("stale protocol deadline"))]
    StaleDeadline,
    #[snafu(display("protocol request was deleted"))]
    RequestDeleted,
    #[snafu(display("protocol history requires user confirmation"))]
    HistoryIncomplete,
    #[snafu(display("protocol deadline has not elapsed"))]
    NotDue,
    #[snafu(display("monitor report requires a capture barrier"))]
    BarrierRequired,
    #[snafu(display("capture evidence has not committed"))]
    BarrierPending,
    #[snafu(display("capture barrier belongs to another run"))]
    StaleCapture,
    #[snafu(display("invalid monitor candidate"))]
    InvalidMonitor,
    #[snafu(display("monitor plan is stale"))]
    StaleMonitor,
    #[snafu(display("could not read monitor categories"))]
    MonitorCategories {
        source: quartz_data::store::ExecuteCategoryCommandError,
    },
    #[snafu(display("focus request rejected"))]
    Focus { kind: quartz_protocol::ErrorKind },
    #[snafu(display("busy"))]
    Busy,
    #[snafu(display("selfreg is disabled"))]
    Disabled,
    #[snafu(display("request_conflict"))]
    RequestConflict,
    #[snafu(display("version_conflict: expected {expected}, actual {actual}"))]
    VersionConflict { expected: i64, actual: i64 },
    #[snafu(display("request uuid does not match command"))]
    RequestIdentity,
    #[snafu(display("machine condition must use the dedicated user append command"))]
    MachineCondition,
    #[snafu(display("selfreg cache must be rebuilt"))]
    NotLoaded,
    #[snafu(display("protocol storage failed"))]
    Storage { source: storage::Error },
    #[snafu(display("ctdp command or replay failed"))]
    Ctdp { source: ctdp::Error },
    #[snafu(display("rsip command or replay failed"))]
    Rsip { source: rsip::Error },
    #[snafu(display("external signal failed"))]
    External {
        source: crate::selfreg_external::Error,
    },
    #[snafu(display("could not encode protocol request"))]
    Json { source: serde_json::Error },
    #[snafu(display("could not prepare machine precedent"))]
    PrepareRule { source: PreparePrecedentError },
    #[snafu(display("could not persist machine precedent"))]
    ExecuteRule { source: ExecutePrecedentWritesError },
    #[snafu(display("protocol clock is outside supported range"))]
    Clock {
        source: quartz_domain::capture::AdvanceTimeError,
    },
    #[snafu(display("could not resolve protocol logical day"))]
    Context {
        source: quartz_data::query::RunQueryError,
    },
    #[snafu(display("could not read protocol clock"))]
    ReadClock {
        source: crate::core::sources::ReadClockError,
    },
    #[snafu(display("could not evaluate policy checks"))]
    PolicyQuery {
        source: quartz_data::query::RunQueryError,
    },
    #[snafu(display("protocol generation is outside storage range"))]
    Generation,
    #[snafu(display("protocol committed but rule publication failed"))]
    PublishCommitted {
        receipt: Receipt,
        source: RunRegistryCommandError,
    },
}
impl From<storage::Error> for Error {
    fn from(source: storage::Error) -> Self {
        Self::Storage { source }
    }
}
impl From<serde_json::Error> for Error {
    fn from(source: serde_json::Error) -> Self {
        Self::Json { source }
    }
}
