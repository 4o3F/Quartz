//! Writer connection access and transaction boundaries.
use super::redaction::StoredDefinition;
use super::{
    Error, Event, ExternalSourceRecord, StoredEvent, StoredRequest, TaskWindow,
    availability_evidence, capture_evidence, enabled, external_source_id, insert_event,
    insert_external_source, insert_request, last_event_id, load_events, load_external_source,
    object_id, preview_dependencies, read, redaction, request, save_objects, save_receipt,
    suspect_event_id, suspect_target, task_windows, touch_external_source, update_external_source,
};
use crate::store::enums::{ProtocolEventKind, SqlCode};
use crate::store::schema::protocol_events;
use diesel::{
    ExpressionMethods, NullableExpressionMethods, OptionalExtension, QueryDsl, RunQueryDsl,
    SqliteConnection,
};
use quartz_domain::capture::UtcInstant;
use quartz_domain::facts::QueryRange;
use quartz_domain::selfreg::signal::{ObjectId, RequestId, SignalSource, UtcMillis};
use quartz_domain::selfreg::{ctdp, notice::Observation, rsip};
use quartz_schema::selfreg::ChainId;
use serde::Serialize;

/// Read access and transaction entry points on the writer connection.
pub struct SelfregDb<'connection> {
    pub(super) access: SelfregTx<'connection>,
    pub(super) pending_effects: &'connection mut crate::store::versions::TxEffects,
}

impl std::fmt::Debug for SelfregDb<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelfregDb").finish_non_exhaustive()
    }
}

/// Self-regulation operations inside an immediate or deferred transaction.
pub struct SelfregTx<'connection> {
    pub(super) connection: &'connection mut SqliteConnection,
}

impl std::fmt::Debug for SelfregTx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelfregTx").finish_non_exhaustive()
    }
}

// Convert transaction-manager failures without requiring callers to depend on SQL errors.
pub(super) enum TransactionError<E> {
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
    ) -> Result<Option<Observation>, Error> {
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
        crate::store::WriteTx::commit(self.access.connection, self.pending_effects, |tx| {
            execute(&mut SelfregTx {
                connection: tx.connection,
            })
            .map_err(TransactionError::Operation)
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
    pub fn rules(&mut self) -> crate::store::rules::RuleSetTransaction<'_> {
        crate::store::rules::RuleSetTransaction::new(self.connection)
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
            .filter(protocol_events::kind.eq(SqlCode(ProtocolEventKind::SessionStarted)))
            .select(protocol_events::id.assume_not_null())
            .first::<i64>(connection)
            .optional()?;
        let Some(start) = start else {
            return Ok(None);
        };
        let report = protocol_events::table
            .filter(protocol_events::object_id.eq(object.0))
            .filter(protocol_events::id.gt(start))
            .filter(protocol_events::kind.eq(SqlCode(ProtocolEventKind::ViolationSuspected)))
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
        super::list_external_sources(self.connection, after, limit)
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
