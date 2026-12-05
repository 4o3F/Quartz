use super::READ_BATCH_ROWS;
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

/// Reuses ordinary daily dictionaries without retaining an oversized day allocation.
pub(super) const RETAINED_TEXT_ENTRIES: usize = 2048;
/// Reuses application metadata across days until this count is exceeded.
pub(super) const MAX_RETAINED_APPLICATIONS: usize = 128;
/// Text dictionaries share values within a logical day, including missing rows.
#[derive(Default)]
pub(super) struct TextDictionary(pub(super) HashMap<i64, Option<Arc<str>>>);
impl TextDictionary {
    pub(super) fn load(
        &mut self,
        ids: impl Iterator<Item = i64>,
        connection: &mut diesel::SqliteConnection,
        mut read: impl FnMut(
            &mut diesel::SqliteConnection,
            &[i64],
        ) -> diesel::QueryResult<Vec<(Option<i64>, Option<String>)>>,
    ) -> diesel::QueryResult<()> {
        let missing: BTreeSet<_> = ids.filter(|id| !self.0.contains_key(id)).collect();
        let missing: Vec<_> = missing.into_iter().collect();
        for chunk in missing.chunks(READ_BATCH_ROWS) {
            let rows = read(connection, chunk)?;
            for &id in chunk {
                self.0.insert(id, None);
            }
            for (id, text) in rows {
                if let Some(id) = id {
                    self.0.insert(id, text.map(Arc::from));
                }
            }
        }
        Ok(())
    }
    pub(super) fn get(&self, id: Option<i64>) -> Option<Arc<str>> {
        self.0.get(&id?).cloned().flatten()
    }
}
