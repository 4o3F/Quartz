use super::{InputRow, ReadQueryError, ReadSnapshot};
use crate::store::{
    rows::{ClockSegmentsRow, QueryApplicationRow, QueryForegroundRow},
    schema::{applications, clock_segments},
};
use diesel::{BoolExpressionMethods, ExpressionMethods, QueryDsl, RunQueryDsl, SelectableHelper};
use quartz_domain::facts::{ApplicationId, ApplicationRef, ClockSegmentId};
use std::{collections::BTreeSet, sync::Arc};

/// Eight predicates share one prepared statement; padding repeats an existing ID.
const APPLICATION_LOOKUP_ARITY: usize = 8;

struct ApplicationLookup {
    ids: [ApplicationId; APPLICATION_LOOKUP_ARITY],
}
impl ApplicationLookup {
    fn new(ids: &[ApplicationId]) -> Self {
        let first = *ids.first().expect("application lookup chunks are nonempty");
        let mut bound = [first; APPLICATION_LOOKUP_ARITY];
        bound[..ids.len()].copy_from_slice(ids);
        Self { ids: bound }
    }
    fn load(
        &self,
        connection: &mut diesel::SqliteConnection,
    ) -> diesel::QueryResult<Vec<QueryApplicationRow>> {
        applications::table
            .filter(
                applications::id
                    .eq(self.ids[0].0)
                    .or(applications::id.eq(self.ids[1].0))
                    .or(applications::id.eq(self.ids[2].0))
                    .or(applications::id.eq(self.ids[3].0))
                    .or(applications::id.eq(self.ids[4].0))
                    .or(applications::id.eq(self.ids[5].0))
                    .or(applications::id.eq(self.ids[6].0))
                    .or(applications::id.eq(self.ids[7].0)),
            )
            .select(QueryApplicationRow::as_select())
            .load(connection)
    }
}

/// Clock lookups use the same padded width across all snapshot batches.
const CLOCK_LOOKUP_ARITY: usize = 8;

struct ClockLookup {
    ids: [ClockSegmentId; CLOCK_LOOKUP_ARITY],
}
impl ClockLookup {
    fn new(ids: &[ClockSegmentId]) -> Self {
        let first = *ids.first().expect("clock lookup chunks are nonempty");
        let mut bound = [first; CLOCK_LOOKUP_ARITY];
        bound[..ids.len()].copy_from_slice(ids);
        Self { ids: bound }
    }
    fn load(
        &self,
        connection: &mut diesel::SqliteConnection,
    ) -> diesel::QueryResult<Vec<ClockSegmentsRow>> {
        clock_segments::table
            .filter(
                clock_segments::id
                    .eq(self.ids[0].0)
                    .or(clock_segments::id.eq(self.ids[1].0))
                    .or(clock_segments::id.eq(self.ids[2].0))
                    .or(clock_segments::id.eq(self.ids[3].0))
                    .or(clock_segments::id.eq(self.ids[4].0))
                    .or(clock_segments::id.eq(self.ids[5].0))
                    .or(clock_segments::id.eq(self.ids[6].0))
                    .or(clock_segments::id.eq(self.ids[7].0)),
            )
            .select(ClockSegmentsRow::as_select())
            .load(connection)
    }
}
impl ReadSnapshot {
    pub(super) fn read_applications(
        &mut self,
        rows: &[QueryForegroundRow],
    ) -> Result<(), ReadQueryError> {
        let missing: BTreeSet<ApplicationId> = rows
            .iter()
            .filter_map(|row| row.app_id.map(ApplicationId))
            .filter(|id| !self.applications.contains_key(id))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let missing: Vec<_> = missing.into_iter().collect();
        for chunk in missing.chunks(APPLICATION_LOOKUP_ARITY) {
            let rows = ApplicationLookup::new(chunk).load(self.connection())?;
            for row in rows {
                let id = ApplicationId(row.id.ok_or(ReadQueryError::InvalidFacts)?);
                self.applications.insert(
                    id,
                    Arc::new(ApplicationRef {
                        id,
                        identity_key: row.identity_key,
                        exe_name: row.exe_name,
                        display_name: row.display_name,
                        aumid: row.aumid,
                    }),
                );
            }
        }
        Ok(())
    }
    /// Facts can extend beyond their clock's monotonic coverage during suspension.
    pub(super) fn load_owning_clocks(
        &mut self,
        rows: Vec<InputRow>,
    ) -> Result<Vec<InputRow>, ReadQueryError> {
        for row in &rows {
            if let InputRow::Clock(clock) = row {
                self.clocks.insert(clock.id);
            }
        }
        let missing: BTreeSet<_> = rows
            .iter()
            .filter_map(InputRow::span)
            .map(|span| span.segment)
            .filter(|id| !self.clocks.contains(id))
            .collect();
        if missing.is_empty() {
            return Ok(rows);
        }
        let missing: Vec<_> = missing.into_iter().collect();
        let mut stored = Vec::with_capacity(missing.len());
        for chunk in missing.chunks(CLOCK_LOOKUP_ARITY) {
            stored.extend(ClockLookup::new(chunk).load(self.connection())?);
        }
        if stored.len() != missing.len() {
            return Err(ReadQueryError::InvalidFacts);
        }
        let mut result = Self::decode_clock(stored)?;
        self.clocks.extend(missing);
        result.extend(rows);
        Ok(result)
    }
}
