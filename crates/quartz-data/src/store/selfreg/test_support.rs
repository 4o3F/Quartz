//! SQL setup and inspection for self-regulation acceptance tests.
use super::{Error, SelfregDb, SelfregTx};
use diesel::{Connection, QueryableByName, RunQueryDsl, connection::SimpleConnection};

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    count: i64,
}

/// Executes fixture setup SQL without exposing the writer connection.
pub trait SelfregTestSupport {
    /// Runs fixture setup or fault-injection statements.
    fn test_execute(&mut self, sql: &str) -> Result<(), Error>;
    /// Reads the integer column named `count`.
    fn test_scalar(&mut self, sql: &str) -> Result<i64, Error>;
    /// Reads text columns named `value` for privacy checks.
    fn test_texts(&mut self, sql: &str) -> Result<Vec<String>, Error>;
    /// Reads the external-source reference retained on a request.
    fn test_request_source(&mut self, uuid: &str) -> Result<Option<i64>, Error>;
}
impl SelfregTestSupport for SelfregTx<'_> {
    fn test_execute(&mut self, sql: &str) -> Result<(), Error> {
        self.connection.batch_execute(sql).map_err(Into::into)
    }
    fn test_scalar(&mut self, sql: &str) -> Result<i64, Error> {
        Ok(diesel::sql_query(sql)
            .get_result::<Count>(self.connection)?
            .count)
    }
    fn test_texts(&mut self, sql: &str) -> Result<Vec<String>, Error> {
        #[derive(QueryableByName)]
        struct TextRow {
            #[diesel(sql_type = diesel::sql_types::Text)]
            value: String,
        }
        Ok(diesel::sql_query(sql)
            .load::<TextRow>(self.connection)?
            .into_iter()
            .map(|row| row.value)
            .collect())
    }
    fn test_request_source(&mut self, uuid: &str) -> Result<Option<i64>, Error> {
        use super::super::schema::protocol_requests;
        use diesel::{ExpressionMethods, QueryDsl};
        Ok(protocol_requests::table
            .filter(protocol_requests::uuid.eq(uuid))
            .select(protocol_requests::external_source_id)
            .first(self.connection)?)
    }
}

/// Counts rows in a fixture table.
pub fn count(tx: &mut impl SelfregTestSupport, table: &str) -> Result<i64, Error> {
    tx.test_scalar(&format!("SELECT count(*) AS count FROM {table}"))
}

impl SelfregDb<'_> {
    /// Provides a nested database facade to exercise transaction-begin failures.
    pub fn test_transaction(
        &mut self,
        execute: impl FnOnce(&mut SelfregDb<'_>),
    ) -> Result<(), Error> {
        self.access.connection.transaction(|connection| {
            execute(&mut SelfregDb {
                access: SelfregTx { connection },
                pending_effects: self.pending_effects,
            });
            Ok(())
        })
    }
}

impl crate::store::ReadOnlyStore {
    /// Counts read statements on this reader until it is dropped or instrumented again.
    pub fn selfreg_query_counter(&mut self) -> std::sync::Arc<std::sync::atomic::AtomicUsize> {
        use diesel::connection::InstrumentationEvent;
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let counter = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&counter);
        self.connection
            .set_instrumentation(move |event: InstrumentationEvent<'_>| {
                if let InstrumentationEvent::StartQuery { query, .. } = event
                    && ["SELECT", "WITH"]
                        .iter()
                        .any(|prefix| query.to_string().trim_start().starts_with(prefix))
                {
                    observed.fetch_add(1, Ordering::Relaxed);
                }
            });
        counter
    }
}

impl SelfregTestSupport for SelfregDb<'_> {
    fn test_execute(&mut self, sql: &str) -> Result<(), Error> {
        self.access.test_execute(sql)
    }
    fn test_scalar(&mut self, sql: &str) -> Result<i64, Error> {
        self.access.test_scalar(sql)
    }
    fn test_texts(&mut self, sql: &str) -> Result<Vec<String>, Error> {
        self.access.test_texts(sql)
    }
    fn test_request_source(&mut self, uuid: &str) -> Result<Option<i64>, Error> {
        self.access.test_request_source(uuid)
    }
}
