use super::{
    enums::{ProtocolEventKind, ProtocolEventSource, ProtocolObjectKind},
    rows::{ProtocolEventsRow, ProtocolObjectsRow, ProtocolRequestsRow},
    schema::{external_sources, protocol_events, protocol_objects, protocol_requests},
    settings::{AccessSettingError, Settings},
};
use diesel::{
    ExpressionMethods, NullableExpressionMethods, OptionalExtension, QueryDsl, RunQueryDsl,
    SelectableHelper, SqliteConnection,
};
use quartz_domain::selfreg::common;
use quartz_domain::selfreg::{
    ctdp, rsip,
    signal::{ObjectId, RequestId, SignalSource, UtcMillis},
};
use quartz_protocol::selfreg::ChainId;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use snafu::Snafu;

pub mod notice;
pub mod read;
pub mod redaction;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

use quartz_domain::{capture::UtcInstant, facts::QueryRange};
use redaction::StoredDefinition;

/// Read access and transaction entry points on the writer connection.
pub struct SelfregDb<'connection> {
    access: SelfregTx<'connection>,
}

impl std::fmt::Debug for SelfregDb<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelfregDb").finish_non_exhaustive()
    }
}

/// Self-regulation operations inside an immediate or deferred transaction.
pub struct SelfregTx<'connection> {
    connection: &'connection mut SqliteConnection,
}

impl std::fmt::Debug for SelfregTx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelfregTx").finish_non_exhaustive()
    }
}

// Convert transaction-manager failures without requiring callers to depend on SQL errors.
enum TransactionError<E> {
    Operation(E),
    Storage(Error),
}

impl<E> From<diesel::result::Error> for TransactionError<E> {
    fn from(source: diesel::result::Error) -> Self {
        Self::Storage(source.into())
    }
}

impl<E: From<Error>> TransactionError<E> {
    fn into_error(self) -> E {
        match self {
            Self::Operation(error) => error,
            Self::Storage(error) => error.into(),
        }
    }
}

impl SelfregDb<'_> {
    /// Reads redaction-aware evidence before notification publication.
    pub fn notice_read(
        &mut self,
        pending: &ctdp::PendingViolation,
    ) -> Result<Option<notice::Observation>, Error> {
        self.access.notice_read(pending)
    }
    /// Borrows read-only operations without starting a new transaction.
    pub fn read(&mut self) -> read::SelfregRead<'_> {
        read::SelfregRead {
            connection: self.access.connection,
        }
    }
    /// Resolves committed availability rows into evidence.
    pub fn availability_evidence(
        &mut self,
        run: quartz_domain::capture::RunId,
        first: u64,
        last: u64,
    ) -> Result<Option<quartz_domain::selfreg::signal::Evidence>, Error> {
        self.access.availability_evidence(run, first, last)
    }

    /// Finds the latest suspected violation after a session started.
    pub fn last_suspected_report(
        &mut self,
        object: ChainId,
        session: &RequestId,
    ) -> Result<Option<RequestId>, Error> {
        self.access.last_suspected_report(object, session)
    }

    /// Resolves committed capture rows into evidence.
    pub fn capture_evidence(
        &mut self,
        run: quartz_domain::capture::RunId,
        first: quartz_domain::capture::RowId,
        last: quartz_domain::capture::RowId,
    ) -> Result<Option<quartz_domain::selfreg::signal::Evidence>, Error> {
        self.access.capture_evidence(run, first, last)
    }

    /// Reads whether self-regulation is enabled.
    pub fn enabled(&mut self) -> Result<bool, Error> {
        self.access.enabled()
    }

    /// Loads persisted events in replay order.
    pub fn load_events(&mut self) -> Result<Vec<StoredEvent>, Error> {
        self.access.load_events()
    }

    /// Reads the latest persisted event identifier.
    pub fn last_event_id(&mut self) -> Result<i64, Error> {
        self.access.last_event_id()
    }

    /// Resolves a focus chain or reservation UUID to its integer identity.
    pub fn chain_id(&mut self, uuid: &ObjectId) -> Result<ChainId, Error> {
        self.access.chain_id(uuid)
    }

    /// Resolves an external signal source to its storage identifier.
    pub fn external_source_id(&mut self, source: &SignalSource) -> Result<Option<i64>, Error> {
        self.access.external_source_id(source)
    }

    /// Loads a request and its persisted receipt.
    pub fn request(&mut self, uuid: &RequestId) -> Result<Option<StoredRequest>, Error> {
        self.access.request(uuid)
    }

    /// Loads an external source by UUID.
    pub fn load_external_source(
        &mut self,
        uuid: &str,
    ) -> Result<Option<ExternalSourceRecord>, Error> {
        self.access.load_external_source(uuid)
    }

    /// Loads a page of external sources ordered by UUID.
    #[cfg(any(test, feature = "test-support"))]
    pub fn list_external_sources(
        &mut self,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<ExternalSourceRecord>, Error> {
        self.access.list_external_sources(after, limit)
    }

    /// Resolves a suspected violation to its event identifier.
    pub fn suspect_event_id(&mut self, object: &ObjectId, request: &str) -> Result<i64, Error> {
        self.access.suspect_event_id(object, request)
    }

    /// Loads task windows for an object and time range.
    pub fn task_windows(
        &mut self,
        object: &ObjectId,
        start: i64,
        end: i64,
    ) -> Result<Vec<TaskWindow>, Error> {
        self.access.task_windows(object, start, end)
    }

    /// Loads the judgment target for a suspected violation.
    pub fn suspect_target(&mut self, id: i64) -> Result<ctdp::JudgmentTarget, Error> {
        self.access.suspect_target(id)
    }

    /// Hashes the storage state used to validate previews.
    pub fn preview_dependencies(&mut self) -> Result<String, Error> {
        self.access.preview_dependencies()
    }

    /// Checks whether a timestamp falls within deleted history.
    pub fn redaction_contains(&mut self, at: UtcMillis) -> Result<bool, Error> {
        self.access.redaction_contains(at)
    }

    /// Loads time ranges that reject new protocol events.
    pub fn redaction_ranges(&mut self) -> Result<Vec<QueryRange>, Error> {
        self.access.redaction_ranges()
    }

    /// Loads definitions retained after history redaction.
    pub fn redaction_objects(&mut self) -> Result<Vec<StoredDefinition>, Error> {
        self.access.redaction_objects()
    }

    /// Checks whether request evidence remains available in test fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn redaction_evidence_available(
        &mut self,
        request: &RequestId,
        evidence: &quartz_domain::selfreg::signal::Evidence,
    ) -> Result<bool, Error> {
        self.access.redaction_evidence_available(request, evidence)
    }

    /// Runs an IMMEDIATE transaction, including commit and rollback error conversion.
    pub fn immediate<T, E: From<Error>>(
        &mut self,
        execute: impl FnOnce(&mut SelfregTx<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.access
            .connection
            .immediate_transaction(|connection| {
                execute(&mut SelfregTx { connection }).map_err(TransactionError::Operation)
            })
            .map_err(TransactionError::into_error)
    }

    /// Reads and replays storage in one deferred transaction.
    pub fn transaction<T, E: From<Error>>(
        &mut self,
        execute: impl FnOnce(&mut SelfregTx<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        use diesel::Connection as _;
        self.access
            .connection
            .transaction(|connection| {
                execute(&mut SelfregTx { connection }).map_err(TransactionError::Operation)
            })
            .map_err(TransactionError::into_error)
    }
}

impl SelfregTx<'_> {
    /// Borrows read-only operations without starting a new transaction.
    pub fn read(&mut self) -> read::SelfregRead<'_> {
        read::SelfregRead {
            connection: self.connection,
        }
    }
    /// Borrows rule storage within the same transaction as self-regulation writes.
    pub fn rules(&mut self) -> super::rules::RuleSetTransaction<'_> {
        super::rules::RuleSetTransaction::new(self.connection)
    }
    /// Resolves committed availability rows into evidence.
    pub fn availability_evidence(
        &mut self,
        run: quartz_domain::capture::RunId,
        first: u64,
        last: u64,
    ) -> Result<Option<quartz_domain::selfreg::signal::Evidence>, Error> {
        availability_evidence(self.connection, run, first, last)
    }

    /// Finds the latest suspected violation after a session started.
    pub fn last_suspected_report(
        &mut self,
        object: ChainId,
        session: &RequestId,
    ) -> Result<Option<RequestId>, Error> {
        let connection = &mut *self.connection;
        let start = protocol_events::table
            .filter(protocol_events::object_id.eq(object.0))
            .filter(protocol_events::request_uuid.eq(session.as_str()))
            .filter(protocol_events::kind.eq(ProtocolEventKind::SessionStarted))
            .select(protocol_events::id.assume_not_null())
            .first::<i64>(connection)
            .optional()?;
        let Some(start) = start else {
            return Ok(None);
        };
        let report = protocol_events::table
            .filter(protocol_events::object_id.eq(object.0))
            .filter(protocol_events::id.gt(start))
            .filter(protocol_events::kind.eq(ProtocolEventKind::ViolationSuspected))
            .order(protocol_events::id.desc())
            .select(protocol_events::request_uuid)
            .first::<String>(connection)
            .optional()?;
        report
            .map(|uuid| uuid.parse().map_err(|_| Error::InvalidRecord))
            .transpose()
    }

    /// Resolves committed capture rows into evidence.
    pub fn capture_evidence(
        &mut self,
        run: quartz_domain::capture::RunId,
        first: quartz_domain::capture::RowId,
        last: quartz_domain::capture::RowId,
    ) -> Result<Option<quartz_domain::selfreg::signal::Evidence>, Error> {
        capture_evidence(self.connection, run, first, last)
    }

    /// Reads whether self-regulation is enabled.
    pub fn enabled(&mut self) -> Result<bool, Error> {
        enabled(self.connection)
    }

    /// Loads persisted events in replay order.
    pub fn load_events(&mut self) -> Result<Vec<StoredEvent>, Error> {
        load_events(self.connection)
    }

    /// Reads the latest persisted event identifier.
    pub fn last_event_id(&mut self) -> Result<i64, Error> {
        last_event_id(self.connection)
    }

    /// Resolves a focus chain or reservation UUID to its integer identity.
    pub fn chain_id(&mut self, uuid: &ObjectId) -> Result<ChainId, Error> {
        object_id(self.connection, uuid).map(ChainId)
    }

    /// Resolves an external signal source to its storage identifier.
    pub fn external_source_id(&mut self, source: &SignalSource) -> Result<Option<i64>, Error> {
        external_source_id(self.connection, source)
    }

    /// Loads a request and its persisted receipt.
    pub fn request(&mut self, uuid: &RequestId) -> Result<Option<StoredRequest>, Error> {
        request(self.connection, uuid)
    }

    /// Records a request before its events and receipt are saved.
    pub fn insert_request(
        &mut self,
        uuid: &RequestId,
        hash: &str,
        at: UtcMillis,
        source: Option<i64>,
    ) -> Result<(), Error> {
        insert_request(self.connection, uuid, hash, at, source)
    }

    /// Saves the versioned receipt for an existing request.
    pub fn save_receipt<T: Serialize>(
        &mut self,
        uuid: &RequestId,
        receipt: &T,
    ) -> Result<(), Error> {
        save_receipt(self.connection, uuid, receipt)
    }

    /// Persists an event and returns its storage identifier.
    pub fn insert_event(
        &mut self,
        event: &Event,
        index: usize,
        source: Option<i64>,
    ) -> Result<i64, Error> {
        insert_event(self.connection, event, index, source)
    }

    /// Persists object definitions from the candidate state.
    pub fn save_objects(
        &mut self,
        ctdp: &ctdp::State,
        rsip: &rsip::State,
        at: UtcMillis,
        excluded: &std::collections::BTreeSet<ObjectId>,
    ) -> Result<(), Error> {
        save_objects(self.connection, ctdp, rsip, at, excluded)
    }

    /// Loads an external source by UUID.
    pub fn load_external_source(
        &mut self,
        uuid: &str,
    ) -> Result<Option<ExternalSourceRecord>, Error> {
        load_external_source(self.connection, uuid)
    }

    /// Loads a page of external sources ordered by UUID.
    #[cfg(any(test, feature = "test-support"))]
    pub fn list_external_sources(
        &mut self,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<ExternalSourceRecord>, Error> {
        list_external_sources(self.connection, after, limit)
    }

    /// Persists a new external source.
    pub fn insert_external_source(&mut self, record: &ExternalSourceRecord) -> Result<(), Error> {
        insert_external_source(self.connection, record)
    }

    /// Updates an existing external source.
    pub fn update_external_source(&mut self, record: &ExternalSourceRecord) -> Result<(), Error> {
        update_external_source(self.connection, record)
    }

    /// Records the latest accepted signal time.
    pub fn touch_external_source(&mut self, id: i64, at: i64) -> Result<(), Error> {
        touch_external_source(self.connection, id, at)
    }

    /// Resolves a suspected violation to its event identifier.
    pub fn suspect_event_id(&mut self, object: &ObjectId, request: &str) -> Result<i64, Error> {
        suspect_event_id(self.connection, object, request)
    }

    /// Loads task windows for an object and time range.
    pub fn task_windows(
        &mut self,
        object: &ObjectId,
        start: i64,
        end: i64,
    ) -> Result<Vec<TaskWindow>, Error> {
        task_windows(self.connection, object, start, end)
    }

    /// Loads the judgment target for a suspected violation.
    pub fn suspect_target(&mut self, id: i64) -> Result<ctdp::JudgmentTarget, Error> {
        suspect_target(self.connection, id)
    }

    /// Hashes the storage state used to validate previews.
    pub fn preview_dependencies(&mut self) -> Result<String, Error> {
        preview_dependencies(self.connection)
    }

    /// Redacts self-regulation history in a time range.
    pub fn redaction_delete_range(
        &mut self,
        range: QueryRange,
        now: UtcInstant,
    ) -> Result<(), Error> {
        redaction::delete_range(self.connection, range, now)
    }

    /// Checks whether a timestamp falls within deleted history.
    pub fn redaction_contains(&mut self, at: UtcMillis) -> Result<bool, Error> {
        redaction::contains(self.connection, at)
    }

    /// Loads time ranges that reject new protocol events.
    pub fn redaction_ranges(&mut self) -> Result<Vec<QueryRange>, Error> {
        redaction::ranges(self.connection)?.collect()
    }

    /// Loads definitions retained after history redaction.
    pub fn redaction_objects(&mut self) -> Result<Vec<StoredDefinition>, Error> {
        redaction::objects(self.connection)
    }

    /// Checks whether request evidence remains available in test fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn redaction_evidence_available(
        &mut self,
        request: &RequestId,
        evidence: &quartz_domain::selfreg::signal::Evidence,
    ) -> Result<bool, Error> {
        redaction::evidence_available(self.connection, request, evidence)
    }
}

pub const PAYLOAD_VERSION: u32 = 1;

pub(crate) fn availability_evidence(
    connection: &mut SqliteConnection,
    run: quartz_domain::capture::RunId,
    first: u64,
    last: u64,
) -> Result<Option<quartz_domain::selfreg::signal::Evidence>, Error> {
    use super::schema::availability_intervals as rows;
    use quartz_domain::selfreg::signal::{Evidence, FactId};
    let run = i64::try_from(run.get()).map_err(|_| Error::InvalidRecord)?;
    let first = FactId::try_from(first).map_err(|_| Error::InvalidRecord)?;
    let last = FactId::try_from(last).map_err(|_| Error::InvalidRecord)?;
    let mut exists = |id: FactId| -> Result<bool, Error> {
        Ok(rows::table
            .filter(rows::run_id.eq(run))
            .filter(rows::id.eq(id.get()))
            .select(rows::id.assume_not_null())
            .first::<i64>(connection)
            .optional()?
            .is_some())
    };
    Ok(
        if first.get() > 0 && first <= last && exists(first)? && exists(last)? {
            Some(Evidence::AvailabilityRange { first, last })
        } else {
            None
        },
    )
}

pub(crate) fn capture_evidence(
    connection: &mut SqliteConnection,
    run: quartz_domain::capture::RunId,
    first: quartz_domain::capture::RowId,
    last: quartz_domain::capture::RowId,
) -> Result<Option<quartz_domain::selfreg::signal::Evidence>, Error> {
    use super::schema::intervals;
    use quartz_domain::selfreg::signal::{Evidence, FactId};
    let run = i64::try_from(run.get()).map_err(|_| Error::InvalidRecord)?;
    let mut resolve = |sequence: u64| -> Result<Option<FactId>, Error> {
        let sequence = i64::try_from(sequence).map_err(|_| Error::InvalidRecord)?;
        let id = intervals::table
            .filter(intervals::run_id.eq(run))
            .filter(intervals::sequence.eq(sequence))
            .select(intervals::id.assume_not_null())
            .first::<i64>(connection)
            .optional()?;
        id.map(|id| {
            if id < 0 {
                return Err(Error::InvalidRecord);
            }
            Ok(FactId::new(id))
        })
        .transpose()
    };
    if first.get() == 0 || first > last {
        return Err(Error::InvalidRecord);
    }
    Ok(match (resolve(first.get())?, resolve(last.get())?) {
        (Some(first), Some(last)) if first <= last => Some(Evidence::FactRange { first, last }),
        _ => None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enablement {
    Enabled,
    Disabled,
}

impl super::Store {
    /// Borrows self-regulation storage from the writer connection.
    pub fn selfreg(&mut self) -> SelfregDb<'_> {
        SelfregDb {
            access: SelfregTx {
                connection: &mut self.writer,
            },
        }
    }

    pub fn selfreg_enabled(&mut self) -> Result<bool, Error> {
        enabled(&mut self.writer)
    }

    pub fn selfreg_metadata_version(&mut self) -> Result<i64, Error> {
        Settings::new(&mut self.writer)
            .metadata_version()
            .map_err(|source| Error::Setting { source })
    }

    pub fn set_selfreg_enabled(&mut self, mode: Enablement) -> Result<(), Error> {
        use super::{schema::settings, settings::SettingKey};
        self.writer.immediate_transaction(|connection| {
            let value = match mode {
                Enablement::Enabled => "true",
                Enablement::Disabled => "false",
            };
            diesel::insert_into(settings::table)
                .values((
                    settings::key.eq(SettingKey::SelfregEnabled.as_str()),
                    settings::value.eq(value),
                ))
                .on_conflict(settings::key)
                .do_update()
                .set(settings::value.eq(value))
                .execute(connection)?;
            Ok(())
        })
    }
}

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

#[derive(Debug, Serialize, Deserialize)]
struct Envelope<T> {
    version: u32,
    data: T,
}

pub fn encode<T: Serialize>(data: &T) -> Result<String, Error> {
    Ok(serde_json::to_string(&Envelope {
        version: PAYLOAD_VERSION,
        data,
    })?)
}

pub fn decode<T: DeserializeOwned>(json: &str) -> Result<T, Error> {
    #[derive(Deserialize)]
    struct Header {
        version: u32,
    }
    let header: Header = serde_json::from_str(json)?;
    if header.version != PAYLOAD_VERSION {
        return Err(Error::UnsupportedVersion {
            version: header.version,
        });
    }
    match serde_json::from_str::<Envelope<T>>(json) {
        Ok(envelope) => Ok(envelope.data),
        Err(source) => {
            // Serde erases conversion error types. Inspect failed evidence values
            // to distinguish an invalid SQLite identity from other JSON errors.
            if source.is_data() {
                let envelope: Envelope<serde_json::Value> = serde_json::from_str(json)?;
                let evidence = envelope.data.pointer("/event/evidence");
                if let Some(evidence) = evidence
                    && matches!(
                        evidence.get("kind").and_then(|kind| kind.as_str()),
                        Some("fact_range" | "availability_range")
                    )
                    && ["first", "last"].into_iter().any(|field| {
                        evidence
                            .get(field)
                            .and_then(|value| value.as_u64())
                            .is_some_and(|id| quartz_domain::facts::FactId::try_from(id).is_err())
                    })
                {
                    return Err(Error::InvalidRecord);
                }
            }
            Err(Error::Json { source })
        }
    }
}

pub(crate) fn enabled(connection: &mut SqliteConnection) -> Result<bool, Error> {
    Settings::new(connection)
        .selfreg_enabled()
        .map_err(|source| Error::Setting { source })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "protocol", content = "event", rename_all = "snake_case")]
pub enum Event {
    Ctdp(ctdp::Event),
    Rsip(rsip::Event),
    HistoryRedacted {
        metadata: common::EventMetadata,
        start: i64,
        end: i64,
        affected: bool,
        generation: u64,
    },
}

#[derive(Debug)]
pub struct Metadata<'event> {
    pub object: &'event ObjectId,
    pub request_uuid: &'event RequestId,
    pub source: &'event SignalSource,
    pub at: UtcMillis,
    pub logical_date: &'event jiff::civil::Date,
}
impl Event {
    pub fn metadata(&self) -> Metadata<'_> {
        match self {
            Self::Ctdp(event) => {
                let metadata = event.metadata();
                Metadata {
                    object: &metadata.object,
                    request_uuid: &metadata.request_uuid,
                    source: &metadata.source,
                    at: metadata.context.at,
                    logical_date: &metadata.context.logical_day.date,
                }
            }
            Self::HistoryRedacted { metadata, .. } => Metadata {
                object: &metadata.object,
                request_uuid: &metadata.request_uuid,
                source: &metadata.source,
                at: metadata.context.at,
                logical_date: &metadata.context.logical_day.date,
            },
            Self::Rsip(event) => {
                let metadata = event.metadata();
                Metadata {
                    object: &metadata.common.object,
                    request_uuid: &metadata.common.request_uuid,
                    source: &metadata.common.source,
                    at: metadata.common.context.at,
                    logical_date: match event {
                        rsip::Event::EvidenceRecorded { day: Some(day), .. }
                        | rsip::Event::PolicyGroupMemberFailed { day, .. }
                        | rsip::Event::PolicyStrengthReset { day, .. }
                        | rsip::Event::PolicySettled { day, .. }
                        | rsip::Event::SettlementDeferred { day, .. } => &day.date,
                        _ => &metadata.common.context.logical_day.date,
                    },
                }
            }
        }
    }
    fn kind(&self) -> ProtocolEventKind {
        use ProtocolEventKind as K;
        match self {
            Self::HistoryRedacted { .. } => K::HistoryRedacted,
            Self::Ctdp(event) => match event {
                ctdp::Event::ChainCreated { .. } => K::ChainCreated,
                ctdp::Event::ChainUpdated { .. } => K::ChainUpdated,
                ctdp::Event::ChainArchived { .. } => K::ChainArchived,
                ctdp::Event::ReservationCreated { .. } => K::ReservationCreated,
                ctdp::Event::ReservationUpdated { .. } => K::ReservationUpdated,
                ctdp::Event::ReservationArchived { .. } => K::ReservationArchived,
                ctdp::Event::SessionStarted { .. } => K::SessionStarted,
                ctdp::Event::SessionCompleted { .. } => K::SessionCompleted,
                ctdp::Event::SessionAbandoned { .. } => K::SessionAbandoned,
                ctdp::Event::ReservationMade { .. } => K::ReservationMade,
                ctdp::Event::ReservationAdvanced { .. } => K::ReservationAdvanced,
                ctdp::Event::ReservationFulfilled { .. } => K::ReservationFulfilled,
                ctdp::Event::ReservationExpired { .. } => K::ReservationExpired,
                ctdp::Event::ViolationSuspected { .. } => K::ViolationSuspected,
                ctdp::Event::JudgedFail { .. } => K::JudgedFail,
                ctdp::Event::JudgedAllow { .. } => K::JudgedAllow,
                ctdp::Event::ChainReset { .. } => K::ChainReset,
            },
            Self::Rsip(event) => match event {
                rsip::Event::PolicyGroupCreated { .. } => K::PolicyGroupCreated,
                rsip::Event::PolicyGroupMemberFailed { .. } => K::PolicyGroupMemberFailed,
                rsip::Event::PolicyGroupMemberRelit { .. } => K::PolicyGroupMemberRelit,
                rsip::Event::PolicyCreated { .. } => K::PolicyCreated,
                rsip::Event::PolicyUpdated { .. } => K::PolicyUpdated,
                rsip::Event::PolicyStrengthened { .. } => K::PolicyStrengthened,
                rsip::Event::PolicyFrozen { .. } => K::PolicyFrozen,
                rsip::Event::PolicyUnfrozen { .. } => K::PolicyUnfrozen,
                rsip::Event::PolicyStrengthReset { .. } => K::PolicyStrengthReset,
                rsip::Event::PolicyLit { .. } => K::PolicyLit,
                rsip::Event::PoliciesExtinguished { .. } => K::PoliciesExtinguished,
                rsip::Event::EvidenceRecorded { .. } => K::EvidenceRecorded,
                rsip::Event::SettlementDeferred { .. } => K::SettlementDeferred,
                rsip::Event::PolicySettled { .. } => K::PolicySettled,
            },
        }
    }
    pub(crate) fn configuration_version(&self) -> u64 {
        match self {
            Self::Ctdp(e) => e.metadata().configuration_version,
            Self::Rsip(e) => e.metadata().common.configuration_version,
            Self::HistoryRedacted { metadata, .. } => metadata.configuration_version,
        }
    }
    fn reference_request(&self) -> Option<&str> {
        match self {
            Self::Ctdp(
                ctdp::Event::JudgedFail { target, .. }
                | ctdp::Event::JudgedAllow { target, .. }
                | ctdp::Event::ChainReset { target, .. },
            ) => Some(target.suspect.as_str()),
            _ => None,
        }
    }
}
fn source_code(source: &SignalSource) -> ProtocolEventSource {
    match source {
        SignalSource::User => ProtocolEventSource::User,
        SignalSource::Hotkey => ProtocolEventSource::Hotkey,
        SignalSource::Tray => ProtocolEventSource::Tray,
        SignalSource::Cli => ProtocolEventSource::Cli,
        SignalSource::Monitor => ProtocolEventSource::Monitor,
        SignalSource::External(_) => ProtocolEventSource::External,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredEvent {
    pub id: i64,
    pub object_id: i64,
    pub event: Event,
}

pub(crate) fn load_events(connection: &mut SqliteConnection) -> Result<Vec<StoredEvent>, Error> {
    let rows = protocol_events::table
        .order((protocol_events::object_id.asc(), protocol_events::id.asc()))
        .select(ProtocolEventsRow::as_select())
        .load(connection)?;
    rows.into_iter()
        .map(|row| {
            let event: Event = decode(&row.payload)?;
            let metadata = event.metadata();
            let uuid: String = protocol_objects::table
                .filter(protocol_objects::id.eq(row.object_id))
                .select(protocol_objects::uuid)
                .first(connection)?;
            if uuid != metadata.object.as_str()
                || row.kind != event.kind()
                || row.source != source_code(metadata.source)
                || row.at_utc_ms != metadata.at.get()
                || row.request_uuid != metadata.request_uuid.as_str()
                || row.logical_date.as_deref() != Some(metadata.logical_date.to_string().as_str())
            {
                return Err(Error::InvalidRecord);
            }
            Ok(StoredEvent {
                id: row.id.ok_or(Error::InvalidRecord)?,
                object_id: row.object_id,
                event,
            })
        })
        .collect()
}

pub(crate) fn last_event_id(connection: &mut SqliteConnection) -> Result<i64, Error> {
    Ok(protocol_events::table
        .select(diesel::dsl::max(protocol_events::id))
        .first::<Option<i64>>(connection)?
        .unwrap_or(0))
}

pub(crate) fn object_id(connection: &mut SqliteConnection, uuid: &ObjectId) -> Result<i64, Error> {
    Ok(protocol_objects::table
        .filter(protocol_objects::uuid.eq(uuid.as_str()))
        .select(protocol_objects::id.assume_not_null())
        .first(connection)?)
}

pub(crate) fn external_source_id(
    connection: &mut SqliteConnection,
    source: &SignalSource,
) -> Result<Option<i64>, Error> {
    let SignalSource::External(source) = source else {
        return Ok(None);
    };
    external_sources::table
        .filter(external_sources::uuid.eq(source.as_str()))
        .filter(external_sources::enabled.eq(1))
        .filter(external_sources::deleted_utc_ms.is_null())
        .select(external_sources::id.assume_not_null())
        .first(connection)
        .optional()?
        .map(Some)
        .ok_or(Error::ExternalSource)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRequest {
    pub deleted: bool,
    pub hash: String,
    pub receipt: String,
}

pub(crate) fn request(
    connection: &mut SqliteConnection,
    uuid: &RequestId,
) -> Result<Option<StoredRequest>, Error> {
    Ok(protocol_requests::table
        .find(uuid.as_str())
        .select(ProtocolRequestsRow::as_select())
        .first(connection)
        .optional()?
        .map(|row| StoredRequest {
            deleted: serde_json::from_str::<serde_json::Value>(&row.receipt)
                .ok()
                .and_then(|v| v.pointer("/data/deleted").and_then(|v| v.as_bool()))
                .unwrap_or(false),
            hash: row.request_hash,
            receipt: row.receipt,
        }))
}

pub(crate) fn insert_request(
    connection: &mut SqliteConnection,
    uuid: &RequestId,
    hash: &str,
    at: UtcMillis,
    source: Option<i64>,
) -> Result<(), Error> {
    let row = ProtocolRequestsRow {
        uuid: uuid.to_string(),
        request_hash: hash.to_owned(),
        receipt: encode(&())?,
        created_utc_ms: at.get(),
        external_source_id: source,
    };
    diesel::insert_into(protocol_requests::table)
        .values(row)
        .execute(connection)?;
    Ok(())
}

pub(crate) fn save_receipt<T: Serialize>(
    connection: &mut SqliteConnection,
    uuid: &RequestId,
    receipt: &T,
) -> Result<(), Error> {
    diesel::update(protocol_requests::table.find(uuid.as_str()))
        .set(protocol_requests::receipt.eq(encode(receipt)?))
        .execute(connection)?;
    Ok(())
}

pub(crate) fn insert_event(
    connection: &mut SqliteConnection,
    event: &Event,
    index: usize,
    source: Option<i64>,
) -> Result<i64, Error> {
    let metadata = event.metadata();
    let object = object_id(connection, metadata.object)?;
    let reference = event
        .reference_request()
        .map(|uuid| {
            protocol_events::table
                .filter(protocol_events::request_uuid.eq(uuid))
                .filter(protocol_events::object_id.eq(object))
                .filter(protocol_events::kind.eq_any([
                    ProtocolEventKind::ViolationSuspected,
                    ProtocolEventKind::ReservationExpired,
                    ProtocolEventKind::SessionAbandoned,
                ]))
                .order(protocol_events::id.asc())
                .select(protocol_events::id.assume_not_null())
                .first(connection)
                .optional()
        })
        .transpose()?
        .flatten();
    let digest = quartz_domain::text::encode_hex(&Sha256::digest(format!(
        "quartz-protocol-event/1:{}:{index}",
        metadata.request_uuid
    )));
    let uuid = format!(
        "{}-{}-{}-{}-{}",
        &digest[..8],
        &digest[8..12],
        &digest[12..16],
        &digest[16..20],
        &digest[20..32]
    );
    let row = ProtocolEventsRow {
        id: None,
        uuid: uuid.clone(),
        request_uuid: metadata.request_uuid.to_string(),
        object_id: object,
        kind: event.kind(),
        at_utc_ms: metadata.at.get(),
        created_utc_ms: metadata.at.get(),
        source: source_code(metadata.source),
        external_source_id: source,
        ref_event_id: reference,
        logical_date: Some(metadata.logical_date.to_string()),
        payload: encode(event)?,
    };
    diesel::insert_into(protocol_events::table)
        .values(row)
        .execute(connection)?;
    Ok(protocol_events::table
        .filter(protocol_events::uuid.eq(uuid))
        .select(protocol_events::id.assume_not_null())
        .first(connection)?)
}

pub(crate) fn save_objects(
    connection: &mut SqliteConnection,
    ctdp: &ctdp::State,
    rsip: &rsip::State,
    at: UtcMillis,
    excluded: &std::collections::BTreeSet<ObjectId>,
) -> Result<(), Error> {
    for chain in ctdp.chains().values() {
        if excluded.contains(&chain.definition.id) {
            continue;
        }
        save_object(
            connection,
            &chain.definition.id,
            ProtocolObjectKind::Chain,
            &chain.definition.name,
            &serde_json::to_string(&chain.definition)?,
            None,
            (chain.status, at),
        )?;
    }
    for reservation in ctdp.reservations().values() {
        if excluded.contains(&reservation.definition.id) {
            continue;
        }
        let parent = object_id(connection, &reservation.definition.target_chain)?;
        let name = format!(
            "{} reservation",
            ctdp.chains()[&reservation.definition.target_chain]
                .definition
                .name
        );
        save_object(
            connection,
            &reservation.definition.id,
            ProtocolObjectKind::Reservation,
            &name,
            &serde_json::to_string(&reservation.definition)?,
            Some(parent),
            (reservation.status, at),
        )?;
    }
    for policy in rsip
        .tree()
        .into_iter()
        .map(|entry| entry.policy)
        .chain(rsip.library())
        .chain(rsip.policies().values().filter(|p| p.member_of.is_some()))
    {
        if excluded.contains(&policy.definition.id) {
            continue;
        }
        let parent = match &policy.placement {
            rsip::Placement::Lit {
                parent: Some(parent),
            } => Some(object_id(connection, parent)?),
            _ => None,
        };
        save_object(
            connection,
            &policy.definition.id,
            ProtocolObjectKind::Policy,
            &policy.definition.name,
            &serde_json::to_string(&policy.definition)?,
            parent,
            (
                match policy.status {
                    rsip::PolicyStatus::Active => ctdp::DefinitionStatus::Active,
                    rsip::PolicyStatus::Archived => ctdp::DefinitionStatus::Archived,
                },
                at,
            ),
        )?;
    }
    Ok(())
}

fn save_object(
    connection: &mut SqliteConnection,
    uuid: &ObjectId,
    kind: ProtocolObjectKind,
    name: &str,
    config: &str,
    parent_id: Option<i64>,
    status: (ctdp::DefinitionStatus, UtcMillis),
) -> Result<(), Error> {
    let existing = protocol_objects::table
        .filter(protocol_objects::uuid.eq(uuid.as_str()))
        .select(protocol_objects::kind)
        .first::<ProtocolObjectKind>(connection)
        .optional()?;
    if existing.is_some_and(|existing| existing != kind) {
        return Err(Error::InvalidRecord);
    }
    let row = ProtocolObjectsRow {
        id: None,
        uuid: uuid.to_string(),
        kind,
        name: name.to_owned(),
        config: config.to_owned(),
        parent_id,
        created_utc_ms: status.1.get(),
        archived: i32::from(status.0 == ctdp::DefinitionStatus::Archived),
    };
    diesel::insert_into(protocol_objects::table)
        .values(&row)
        .on_conflict(protocol_objects::uuid)
        .do_update()
        .set((
            protocol_objects::name.eq(&row.name),
            protocol_objects::config.eq(&row.config),
            protocol_objects::parent_id.eq(row.parent_id),
            protocol_objects::archived.eq(row.archived),
        ))
        .execute(connection)?;
    Ok(())
}

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub struct ExternalSourceRecord {
    pub id: i64,
    pub uuid: String,
    pub name: String,
    pub protected: Option<Vec<u8>>,
    pub generation: i64,
    pub scopes: String,
    pub rate: String,
    pub enabled: bool,
    pub created: i64,
    pub rotated: Option<i64>,
    pub last_seen: Option<i64>,
    pub deleted: Option<i64>,
}
impl std::fmt::Debug for ExternalSourceRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExternalSourceRecord")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}
fn external_record(row: super::rows::ExternalSourcesRow) -> Result<ExternalSourceRecord, Error> {
    Ok(ExternalSourceRecord {
        id: row.id.ok_or(Error::InvalidRecord)?,
        uuid: row.uuid,
        name: row.name,
        protected: row.secret_protected,
        generation: row.key_generation,
        scopes: row.scopes,
        rate: row.rate_limit,
        enabled: row.enabled == 1,
        created: row.created_utc_ms,
        rotated: row.rotated_utc_ms,
        last_seen: row.last_seen_utc_ms,
        deleted: row.deleted_utc_ms,
    })
}
pub(crate) fn load_external_source(
    connection: &mut SqliteConnection,
    uuid: &str,
) -> Result<Option<ExternalSourceRecord>, Error> {
    external_sources::table
        .filter(external_sources::uuid.eq(uuid))
        .select(super::rows::ExternalSourcesRow::as_select())
        .first(connection)
        .optional()?
        .map(external_record)
        .transpose()
}
pub(crate) fn list_external_sources(
    connection: &mut SqliteConnection,
    after: Option<&str>,
    limit: u32,
) -> Result<Vec<ExternalSourceRecord>, Error> {
    external_sources::table
        .filter(external_sources::deleted_utc_ms.is_null())
        .filter(external_sources::uuid.gt(after.unwrap_or("")))
        .order(external_sources::uuid.asc())
        .limit(i64::from(limit))
        .select(super::rows::ExternalSourcesRow::as_select())
        .load(connection)?
        .into_iter()
        .map(external_record)
        .collect()
}
pub(crate) fn insert_external_source(
    connection: &mut SqliteConnection,
    record: &ExternalSourceRecord,
) -> Result<(), Error> {
    let row = super::rows::ExternalSourcesRow {
        id: None,
        uuid: record.uuid.clone(),
        name: record.name.clone(),
        secret_protected: record.protected.clone(),
        key_generation: record.generation,
        scopes: record.scopes.clone(),
        rate_limit: record.rate.clone(),
        enabled: i32::from(record.enabled),
        created_utc_ms: record.created,
        rotated_utc_ms: record.rotated,
        last_seen_utc_ms: record.last_seen,
        deleted_utc_ms: record.deleted,
    };
    diesel::insert_into(external_sources::table)
        .values(row)
        .execute(connection)?;
    Ok(())
}
pub(crate) fn update_external_source(
    connection: &mut SqliteConnection,
    record: &ExternalSourceRecord,
) -> Result<(), Error> {
    let changed =
        diesel::update(external_sources::table.filter(external_sources::id.eq(record.id)))
            .set((
                external_sources::name.eq(&record.name),
                external_sources::secret_protected.eq(record.protected.as_deref()),
                external_sources::key_generation.eq(record.generation),
                external_sources::scopes.eq(&record.scopes),
                external_sources::rate_limit.eq(&record.rate),
                external_sources::enabled.eq(i32::from(record.enabled)),
                external_sources::rotated_utc_ms.eq(record.rotated),
                external_sources::last_seen_utc_ms.eq(record.last_seen),
                external_sources::deleted_utc_ms.eq(record.deleted),
            ))
            .execute(connection)?;
    if changed != 1 {
        return Err(Error::InvalidRecord);
    }
    if record.deleted.is_some() {
        diesel::update(
            protocol_events::table.filter(protocol_events::external_source_id.eq(record.id)),
        )
        .set(protocol_events::external_source_id.eq(None::<i64>))
        .execute(connection)?;
        diesel::update(
            protocol_requests::table.filter(protocol_requests::external_source_id.eq(record.id)),
        )
        .set(protocol_requests::external_source_id.eq(None::<i64>))
        .execute(connection)?;
    }
    Ok(())
}
pub(crate) fn touch_external_source(
    connection: &mut SqliteConnection,
    id: i64,
    at: i64,
) -> Result<(), Error> {
    let updated = diesel::update(
        external_sources::table
            .filter(external_sources::id.eq(id))
            .filter(external_sources::deleted_utc_ms.is_null())
            .filter(external_sources::enabled.eq(1)),
    )
    .set(external_sources::last_seen_utc_ms.eq(at))
    .execute(connection)?;
    if updated != 1 {
        return Err(Error::ExternalSource);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub enum HistoryProtocol {
    Focus,
    Policy,
}
#[derive(Debug)]
pub struct HistoryEvent {
    pub id: i64,
    pub event: Event,
    pub kind: String,
    pub generation: u64,
    pub source_uuid: Option<String>,
}

pub(crate) fn suspect_event_id(
    connection: &mut SqliteConnection,
    object: &ObjectId,
    request: &str,
) -> Result<i64, Error> {
    Ok(protocol_events::table
        .filter(protocol_events::object_id.eq(object_id(connection, object)?))
        .filter(protocol_events::request_uuid.eq(request))
        .filter(protocol_events::kind.eq_any([
            ProtocolEventKind::ViolationSuspected,
            ProtocolEventKind::ReservationExpired,
            ProtocolEventKind::SessionAbandoned,
        ]))
        .order(protocol_events::id.asc())
        .select(protocol_events::id.assume_not_null())
        .first(connection)?)
}

#[derive(Debug, Clone)]
pub struct TaskWindow {
    pub start: i64,
    pub end: i64,
    pub task: String,
}
pub(crate) fn task_windows(
    connection: &mut SqliteConnection,
    object: &ObjectId,
    start: i64,
    end: i64,
) -> Result<Vec<TaskWindow>, Error> {
    let object = object_id(connection, object)?;
    let reset = protocol_events::table
        .filter(protocol_events::object_id.eq(object))
        .filter(protocol_events::kind.eq(ProtocolEventKind::ChainReset))
        .select(diesel::dsl::max(protocol_events::id))
        .first::<Option<i64>>(connection)?
        .unwrap_or(0);
    let rows = protocol_events::table
        .filter(protocol_events::object_id.eq(object))
        .filter(protocol_events::id.gt(reset))
        .order(protocol_events::id.asc())
        .select(ProtocolEventsRow::as_select())
        .load::<ProtocolEventsRow>(connection)?;
    let mut active: Option<ctdp::Session> = None;
    let mut windows = Vec::new();
    for row in rows {
        match decode::<Event>(&row.payload)? {
            Event::Ctdp(ctdp::Event::SessionStarted { session, .. }) => active = Some(session),
            Event::Ctdp(
                ctdp::Event::SessionCompleted { metadata, .. }
                | ctdp::Event::JudgedFail { metadata, .. },
            ) => {
                if let Some(session) = active.take() {
                    let from = session.started_at.get();
                    let until = metadata.context.at.get().min(end);
                    if from < until && until > start {
                        windows.push(TaskWindow {
                            start: from,
                            end: until,
                            task: session.request_uuid.to_string(),
                        });
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(session) = active {
        let from = session.started_at.get();
        if from < end {
            windows.push(TaskWindow {
                start: from,
                end,
                task: session.request_uuid.to_string(),
            });
        }
    }
    Ok(windows)
}
pub(crate) fn suspect_target(
    connection: &mut SqliteConnection,
    id: i64,
) -> Result<ctdp::JudgmentTarget, Error> {
    let row = protocol_events::table
        .filter(protocol_events::id.eq(id))
        .select(ProtocolEventsRow::as_select())
        .first::<ProtocolEventsRow>(connection)?;
    if !matches!(
        row.kind,
        ProtocolEventKind::ViolationSuspected
            | ProtocolEventKind::ReservationExpired
            | ProtocolEventKind::SessionAbandoned
    ) {
        return Err(Error::InvalidRecord);
    }
    let resets = protocol_events::table
        .filter(protocol_events::object_id.eq(row.object_id))
        .filter(protocol_events::id.lt(id))
        .filter(protocol_events::kind.eq(ProtocolEventKind::ChainReset))
        .count()
        .get_result::<i64>(connection)?;
    let event: Event = decode(&row.payload)?;
    Ok(ctdp::JudgmentTarget {
        object: event.metadata().object.clone(),
        generation: resets.try_into().map_err(|_| Error::InvalidRecord)?,
        suspect: ctdp::SuspectId::new(row.request_uuid.parse().map_err(|_| Error::InvalidRecord)?),
    })
}
/// Fingerprint of the stored state a focus allow preview depends on besides rules: category and
/// other metadata. Fact edits (annotations, range deletion, title purge) invalidate outstanding
/// previews in the database loop instead, because per-day fact versions also advance on every
/// capture append and would expire a preview within a minute.
pub(crate) fn preview_dependencies(connection: &mut SqliteConnection) -> Result<String, Error> {
    let metadata = Settings::new(connection)
        .metadata_version()
        .map_err(|source| Error::Setting { source })?;
    Ok(metadata.to_string())
}
