//! Common ownership contract for cooperatively advanced snapshot queries.

use super::{
    QueryJob, QueryResponse, RunQueryError, preview::PreviewJob, selfreg::PolicyCheckJob,
    selfreg_preview,
};
use crate::store::ReadOnlyStore;

/// Advances a snapshot query and returns its reader after completion or cancellation.
pub trait ResumableQuery: Send {
    type Output;

    /// Performs one bounded turn, returning output once computation completes.
    fn step(&mut self) -> Result<Option<Self::Output>, RunQueryError>;

    /// Closes the snapshot and returns the reader to its owner.
    fn return_reader(self: Box<Self>) -> Result<ReadOnlyStore, RunQueryError>;
}

macro_rules! resumable_query {
    ($job:ty, $output:ty) => {
        impl ResumableQuery for $job {
            type Output = $output;
            fn step(&mut self) -> Result<Option<Self::Output>, RunQueryError> {
                self.advance()
            }
            fn return_reader(self: Box<Self>) -> Result<ReadOnlyStore, RunQueryError> {
                (*self).finish()
            }
        }
    };
}
resumable_query!(QueryJob, QueryResponse);
resumable_query!(PreviewJob, QueryResponse);
resumable_query!(PolicyCheckJob, Vec<super::selfreg::Suggestion>);
resumable_query!(
    selfreg_preview::Job,
    quartz_schema::selfreg::FocusPreviewAllowResponse
);
