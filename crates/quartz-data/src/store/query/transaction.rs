use super::{ReadQueryError, ReadSnapshot, ScanCursor, TextDictionary, WebScanCursor};
use crate::store::versions::QuerySettings;
use crate::store::{ReadOnlyStore, Store, schema::capture_runs};
use diesel::{
    QueryDsl, RunQueryDsl,
    connection::{AnsiTransactionManager, TransactionManager},
};
use std::collections::{BTreeMap, BTreeSet};

impl ReadOnlyStore {
    pub(in crate::store) fn connect_query(
        path: &std::path::Path,
    ) -> Result<Self, crate::store::OpenStoreError> {
        use diesel::connection::SimpleConnection as _;
        let mut reader = Self::connect(path)?;
        reader
            .connection
            .batch_execute("PRAGMA cache_size = -8192;")
            .map_err(|source| crate::store::OpenStoreError::Configure { source })?;
        Ok(reader)
    }
    pub fn snapshot(self) -> ReadSnapshot {
        ReadSnapshot {
            reader: Some(self),
            transaction: SnapshotTransaction::Pending,
            cursor: ScanCursor::initial(),
            web_cursor: WebScanCursor::initial(),
            applications: BTreeMap::new(),
            titles: TextDictionary::default(),
            window_classes: TextDictionary::default(),
            domains: TextDictionary::default(),
            clocks: BTreeSet::new(),
        }
    }
}
impl Store {
    pub fn take_query_reader(&mut self) -> Option<ReadOnlyStore> {
        self.reader.take()
    }
    pub fn return_query_reader(&mut self, reader: ReadOnlyStore) {
        self.reader = Some(reader);
    }
    pub(crate) fn reopen_query_reader(&mut self) -> Result<(), ReadQueryError> {
        self.reader = Some(
            ReadOnlyStore::connect_query(&self.path)
                .map_err(|source| ReadQueryError::Reopen { source })?,
        );
        Ok(())
    }
}
impl Drop for ReadSnapshot {
    fn drop(&mut self) {
        if self.transaction == SnapshotTransaction::Started
            && let Some(reader) = &mut self.reader
            && let Err(error) = AnsiTransactionManager::rollback_transaction(&mut reader.connection)
        {
            tracing::error!(%error, "could not roll back query snapshot");
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SnapshotTransaction {
    Pending,
    Started,
}
impl ReadSnapshot {
    pub(crate) fn connection(&mut self) -> &mut diesel::SqliteConnection {
        &mut self
            .reader
            .as_mut()
            .expect("live snapshot reader")
            .connection
    }
    pub(crate) fn first_day_of_week(
        &mut self,
    ) -> Result<quartz_schema::settings::FirstDayOfWeekSetting, ReadQueryError> {
        Ok(crate::store::settings::Settings::new(self.connection()).first_day_of_week()?)
    }
    pub(crate) fn settings(&mut self) -> Result<QuerySettings, ReadQueryError> {
        self.reader
            .as_mut()
            .expect("live snapshot reader")
            .query_settings()
    }
    pub fn begin(&mut self) -> Result<(), ReadQueryError> {
        AnsiTransactionManager::begin_transaction(self.connection())?;
        self.transaction = SnapshotTransaction::Started;
        // This SELECT pins the WAL snapshot before settings, versions, or facts are read.
        let _ = capture_runs::table
            .select(capture_runs::id)
            .limit(1)
            .load::<Option<i64>>(self.connection())?;
        Ok(())
    }
    pub fn finish(mut self) -> Result<ReadOnlyStore, ReadQueryError> {
        if self.transaction == SnapshotTransaction::Started {
            self.transaction = SnapshotTransaction::Pending;
            AnsiTransactionManager::rollback_transaction(self.connection())?;
        }
        Ok(self
            .reader
            .take()
            .expect("finished snapshot returns reader"))
    }
}
