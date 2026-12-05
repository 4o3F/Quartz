use super::dictionary::{MAX_RETAINED_APPLICATIONS, RETAINED_TEXT_ENTRIES};
use super::{InputRow, READ_BATCH_ROWS, ReadQueryError, ReadSnapshot, ScanCursor, WebScanCursor};
use quartz_domain::facts::QueryRange;

impl ReadSnapshot {
    /// Restarts the bounded scans within the same snapshot for the next logical day.
    pub(crate) fn restart_scan(&mut self) {
        self.cursor = ScanCursor::initial();
        self.web_cursor = WebScanCursor::initial();
        self.clocks.clear();
        if self.applications.len() > MAX_RETAINED_APPLICATIONS {
            self.applications.clear();
        }
        self.titles.0.clear();
        self.window_classes.0.clear();
        self.domains.0.clear();
        self.titles.0.shrink_to(RETAINED_TEXT_ENTRIES);
        self.window_classes.0.shrink_to(RETAINED_TEXT_ENTRIES);
        self.domains.0.shrink_to(RETAINED_TEXT_ENTRIES);
    }
    /// Every SQL fact scan returns at most READ_BATCH_ROWS rows before yielding to writes.
    pub fn read_batch(
        &mut self,
        range: QueryRange,
    ) -> Result<Option<Vec<InputRow>>, ReadQueryError> {
        let connection = &mut self
            .reader
            .as_mut()
            .expect("live snapshot reader")
            .connection;
        let result = match self.cursor {
            ScanCursor::Runs(_) | ScanCursor::TimedPolicies => Vec::new(),
            ScanCursor::Clock(cursor) => {
                Self::decode_clock(self.cursor.load_clock(connection, range, cursor)?)?
            }
            ScanCursor::ForegroundClosed(cursor) => {
                let rows = self
                    .cursor
                    .load_foreground_closed(connection, range, cursor)?;
                self.decode_foreground(rows)?
            }
            ScanCursor::ForegroundOpen(cursor) => {
                let rows = self
                    .cursor
                    .load_foreground_open(connection, range, cursor)?;
                self.decode_foreground(rows)?
            }
            ScanCursor::AvailabilityClosed(cursor) => {
                let rows = self
                    .cursor
                    .load_availability_closed(connection, range, cursor)?;
                self.decode_availability(rows)?
            }
            ScanCursor::AvailabilityOpen(cursor) => {
                let rows = self
                    .cursor
                    .load_availability_open(connection, range, cursor)?;
                self.decode_availability(rows)?
            }
            ScanCursor::Gaps(cursor) => {
                Self::decode_gaps(self.cursor.load_gaps(connection, range, cursor)?)?
            }
            ScanCursor::Annotations(cursor) => self.read_annotations(range, cursor)?,
            ScanCursor::Done => return Ok(None),
        };
        if result.len() < READ_BATCH_ROWS {
            self.cursor = self.cursor.next();
        }
        self.load_owning_clocks(result).map(Some)
    }
    pub(crate) fn read_fact_batch(
        &mut self,
        range: QueryRange,
    ) -> Result<Option<Vec<crate::store::facts::Fact>>, ReadQueryError> {
        Ok(self.cursor.read_facts(
            &mut self
                .reader
                .as_mut()
                .expect("live snapshot reader")
                .connection,
            range,
        )?)
    }
}
