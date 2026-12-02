use crate::{
    core::{app::SendMainCommandError, sources::ReadClockError},
    persistence::FlushWritesError,
};
use quartz_domain::capture::AdvanceTimeError;

#[derive(Debug, snafu::Snafu)]
#[snafu(module)]
pub(crate) enum RunDatabaseLoopError {
    #[snafu(display("could not refresh committed category references"))]
    RefreshReferences {
        source: crate::store::rules::LoadRulesError,
    },
    #[snafu(display("could not read database worker clock"))]
    Clock { source: ReadClockError },
    #[snafu(display("database command channel disconnected"))]
    Receive,
    #[snafu(display("could not publish database state"))]
    Publish { source: SendMainCommandError },
    #[snafu(display("capture feedback channel disconnected"))]
    Feedback,
    #[snafu(display("{source}"))]
    Stalled { source: FlushWritesError },
    #[snafu(display("query connection could not be returned to the database loop"))]
    Query { source: crate::query::RunQueryError },
    #[snafu(display("could not shut down database worker"))]
    Shutdown { source: Box<ShutdownDatabaseError> },
    #[snafu(display("could not initialize selfreg state"))]
    Selfreg {
        source: Box<crate::core::app::selfreg::Error>,
    },
    #[snafu(display("could not publish monitor plan"))]
    Monitor {
        source: crate::core::app::SelfregAdmissionError,
    },
    #[snafu(display("committed selfreg rule publication failed"))]
    SelfregPublication,
}
impl From<SendMainCommandError> for RunDatabaseLoopError {
    fn from(source: SendMainCommandError) -> Self {
        Self::Publish { source }
    }
}
#[derive(Debug, snafu::Snafu)]
#[snafu(module)]
pub(crate) enum ShutdownDatabaseError {
    #[snafu(display("database shutdown exceeded its deadline"))]
    Deadline,
    #[snafu(display("could not read shutdown clock"))]
    Clock { source: ReadClockError },
    #[snafu(display("shutdown clock precedes the observed shutdown event"))]
    Time { source: AdvanceTimeError },
    #[snafu(display("could not publish shutdown state"))]
    Publish { source: SendMainCommandError },
    #[snafu(display("database final transaction failed"))]
    Flush {
        source: crate::store::capture::ExecuteCaptureBatchError,
    },
    #[snafu(display("database retained failed writes at shutdown"))]
    RetainedWrites,
    #[snafu(display("{source}"))]
    Stalled { source: FlushWritesError },
    #[snafu(display("could not acknowledge database shutdown"))]
    Feedback,
}
impl From<SendMainCommandError> for ShutdownDatabaseError {
    fn from(source: SendMainCommandError) -> Self {
        Self::Publish { source }
    }
}
