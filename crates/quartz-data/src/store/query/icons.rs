use crate::store::{ReadOnlyStore, schema::applications};
use diesel::{ExpressionMethods, QueryDsl};

/// Executable and optional package identity used by the icon worker.
#[derive(Debug, diesel::Queryable)]
pub struct IconSource {
    pub exe_path: Option<String>,
    pub aumid: Option<String>,
}
impl ReadOnlyStore {
    /// Keeps the icon worker's resident SQLite page cache below the query-reader budget.
    pub fn open_icons(path: &std::path::Path) -> Result<Self, crate::store::OpenStoreError> {
        use diesel::connection::SimpleConnection as _;
        let mut store = Self::open_facts(path)?;
        store
            .connection
            .batch_execute("PRAGMA cache_size = -128; PRAGMA shrink_memory;")
            .map_err(|source| crate::store::OpenStoreError::Configure { source })?;
        Ok(store)
    }
    pub fn icon_source(&mut self, id: i64) -> Result<Option<IconSource>, diesel::result::Error> {
        use diesel::{OptionalExtension as _, RunQueryDsl as _};
        applications::table
            .filter(applications::id.eq(id))
            .select((applications::exe_path, applications::aumid))
            .first(&mut self.connection)
            .optional()
    }
}
