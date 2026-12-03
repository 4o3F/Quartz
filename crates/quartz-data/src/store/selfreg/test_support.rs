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
pub fn count(tx: &mut SelfregTx<'_>, table: &str) -> Result<i64, Error> {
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
            });
            Ok(())
        })
    }
}
