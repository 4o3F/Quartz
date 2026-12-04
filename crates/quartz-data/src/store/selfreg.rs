//! Self-regulation storage access, typed events, and versioned payloads.
use crate::store::settings::AccessSettingError;
use snafu::Snafu;

pub mod notice;
pub mod read;
pub mod redaction;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

mod access;
mod codec;
mod event_log;
mod evidence;
mod external;
mod history;
mod projections;
mod receipts;
mod settings;

use access::TransactionError;
pub use access::{SelfregDb, SelfregTx};
pub use codec::{PAYLOAD_VERSION, decode, encode};
pub use event_log::{Event, Metadata, StoredEvent};
pub(crate) use event_log::{insert_event, last_event_id, load_events};
pub(crate) use evidence::{availability_evidence, capture_evidence};
pub use external::ExternalSourceRecord;
pub(crate) use external::{
    external_source_id, insert_external_source, list_external_sources, load_external_source,
    touch_external_source, update_external_source,
};
pub use history::{HistoryEvent, HistoryProtocol, TaskWindow};
pub(crate) use history::{preview_dependencies, suspect_event_id, suspect_target, task_windows};
pub(crate) use projections::{object_id, save_objects};
pub use receipts::StoredRequest;
pub(crate) use receipts::{insert_request, request, save_receipt};
pub use settings::Enablement;
pub(crate) use settings::enabled;

#[derive(Debug, Snafu)]
#[snafu(module)]
pub enum Error {
    #[snafu(display("could not access protocol storage"))]
    Database { source: diesel::result::Error },
    #[snafu(display("invalid protocol json"))]
    Json { source: serde_json::Error },
    #[snafu(display("unsupported protocol payload version {version}"))]
    UnsupportedVersion { version: u32 },
    #[snafu(display("protocol columns do not match payload"))]
    InvalidRecord,
    #[snafu(display("external source does not exist or is disabled"))]
    ExternalSource,
    #[snafu(display("could not read selfreg setting"))]
    Setting { source: AccessSettingError },
}
impl From<diesel::result::Error> for Error {
    fn from(source: diesel::result::Error) -> Self {
        Self::Database { source }
    }
}
impl From<serde_json::Error> for Error {
    fn from(source: serde_json::Error) -> Self {
        Self::Json { source }
    }
}

#[cfg(test)]
mod tests;
