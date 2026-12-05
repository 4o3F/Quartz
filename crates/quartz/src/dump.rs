//! Local-calendar-day capture inspection for acceptance tooling.

use clap::ValueEnum;
use jiff::{civil::Date, tz::TimeZone};
use quartz_data::{
    DataDirectory,
    store::{ReadFactsError, ReadOnlyStore},
};
#[cfg(any(windows, test))]
use quartz_pipe::{CallCoreError, CoreClient};
use quartz_schema::facts::FactRecord;
use snafu::{OptionExt, ResultExt, Snafu};
use std::io::{self, Write};

/// Common columns have a fixed position in the text record documented on `DumpDay::write`.
const COMMON_FIELDS: [&str; 12] = [
    "kind",
    "id",
    "run_id",
    "segment_id",
    "start_utc_ms",
    "end_utc_ms",
    "confirmed_utc_ms",
    "start_mono_ms",
    "end_mono_ms",
    "confirmed_mono_ms",
    "duration_ms",
    "end_reason",
];
/// Fixed ASCII positions in the YYYY-MM-DD input format (i18n 10 §6.1).
const DATE_BYTES: usize = 10;
const YEAR_SEPARATOR: usize = 4;
const MONTH_SEPARATOR: usize = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub(crate) enum DumpFormat {
    #[default]
    Text,
    Json,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum DumpSource {
    Pipe,
    Offline,
}

#[derive(Debug, Snafu)]
pub(crate) enum DumpDayError {
    #[cfg(any(windows, test))]
    #[snafu(display(
        "could not query Quartz core: {source}; if the core is stopped, use --offline"
    ))]
    Core { source: CallCoreError },
    #[snafu(display("core pipe queries require Windows; use --offline to read the database"))]
    UnsupportedPipe,

    #[snafu(display("could not resolve production data directory: {source}"))]
    Directory {
        source: quartz_data::ResolveDataDirectoryError,
    },
    #[snafu(display("could not interpret date or local time zone: {source}"))]
    Date { source: jiff::Error },
    #[snafu(display("serialized fact must be an object"))]
    InvalidShape,
    #[snafu(display("date must use YYYY-MM-DD"))]
    DateFormat,
    #[snafu(display("could not open capture database: {source}"))]
    Open {
        source: quartz_data::store::OpenStoreError,
    },
    #[snafu(display("{source}"))]
    Read { source: ReadFactsError },
    #[snafu(display("could not write dump output: {source}"))]
    Output { source: io::Error },
    #[snafu(display("could not serialize capture fact: {source}"))]
    Json { source: serde_json::Error },
}

#[derive(Debug)]
pub(crate) struct DumpDay<'date> {
    date: &'date str,
    format: DumpFormat,
}
impl<'date> DumpDay<'date> {
    pub(crate) fn new(date: &'date str, format: DumpFormat) -> Self {
        Self { date, format }
    }
    pub(crate) fn run(&self, source: DumpSource) -> Result<(), DumpDayError> {
        self.local_date()?;
        match source {
            DumpSource::Offline => self.run_offline(),
            DumpSource::Pipe => {
                #[cfg(windows)]
                {
                    self.write_pipe(
                        quartz_pipe::CoreClient::connect(),
                        &TimeZone::try_system().context(DateSnafu)?,
                        &mut io::stdout().lock(),
                    )
                }
                #[cfg(not(windows))]
                {
                    Err(DumpDayError::UnsupportedPipe)
                }
            }
        }
    }
    fn run_offline(&self) -> Result<(), DumpDayError> {
        let directory = DataDirectory::resolve().context(DirectorySnafu)?;
        let zone = TimeZone::try_system().context(DateSnafu)?;
        let mut store = ReadOnlyStore::open_facts(&directory.database()).context(OpenSnafu)?;
        self.write(&mut store, &zone, &mut io::stdout().lock())
    }
    /// Text uses one chronological record per line: `kind id=N start=LOCAL (UTC_MS) end=LOCAL (UTC_MS)|open (confirmed LOCAL (UTC_MS)) duration_ms=N end_reason=LABEL`, followed by sorted `key=JSON` fields. Strings are JSON escaped, absent scalar values are `null`, and stored titles alone produce a `title` field. Ties sort by kind then database ID. JSON emits the same records as one object per line with numeric UTC milliseconds and explicit local endpoints; there is no header or summary in either format. Rows retain their full stored endpoints rather than being clipped to the day.
    pub(crate) fn write(
        &self,
        store: &mut ReadOnlyStore,
        zone: &TimeZone,
        output: &mut impl Write,
    ) -> Result<(), DumpDayError> {
        let date = self.local_date()?;
        let from = date
            .to_zoned_datetime(zone.clone())
            .context(DateSnafu)?
            .timestamp()
            .as_millisecond();
        let to = date
            .tomorrow()
            .context(DateSnafu)?
            .to_zoned_datetime(zone.clone())
            .context(DateSnafu)?
            .timestamp()
            .as_millisecond();
        for fact in store.dump_range(from, to).context(ReadSnafu)? {
            self.write_fact(&fact.record().context(ReadSnafu)?, zone, output)?;
        }
        Ok(())
    }
    fn local_date(&self) -> Result<Date, DumpDayError> {
        snafu::ensure!(
            self.date.len() == DATE_BYTES
                && self.date.as_bytes().get(YEAR_SEPARATOR) == Some(&b'-')
                && self.date.as_bytes().get(MONTH_SEPARATOR) == Some(&b'-')
                && self
                    .date
                    .bytes()
                    .enumerate()
                    .all(|(index, byte)| index == YEAR_SEPARATOR
                        || index == MONTH_SEPARATOR
                        || byte.is_ascii_digit()),
            DateFormatSnafu
        );
        self.date.parse().context(DateSnafu)
    }
    #[cfg(any(windows, test))]
    pub(crate) fn write_pipe<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
        &self,
        connection: Result<CoreClient<T>, CallCoreError>,
        zone: &TimeZone,
        output: &mut impl Write,
    ) -> Result<(), DumpDayError> {
        let mut client = connection.context(CoreSnafu)?;
        self.write_pages(|request| client.facts(request), zone, output)
    }
    #[cfg(any(windows, test))]
    fn write_pages(
        &self,
        page: impl FnMut(
            &quartz_schema::query::QueryFactsRequest,
        ) -> Result<quartz_schema::query::QueryFactsResponse, CallCoreError>,
        zone: &TimeZone,
        output: &mut impl Write,
    ) -> Result<(), DumpDayError> {
        self.write_pages_to(
            page,
            zone,
            output,
            tempfile::tempfile().context(OutputSnafu)?,
        )
    }
    #[cfg(any(windows, test))]
    fn write_pages_to(
        &self,
        mut page: impl FnMut(
            &quartz_schema::query::QueryFactsRequest,
        ) -> Result<quartz_schema::query::QueryFactsResponse, CallCoreError>,
        zone: &TimeZone,
        output: &mut impl Write,
        spool: impl io::Read + io::Write + io::Seek,
    ) -> Result<(), DumpDayError> {
        let mut request = quartz_schema::query::QueryFactsRequest {
            local_date: self.local_date()?,
            after: None,
            limit: None,
        };
        let mut buffered = io::BufWriter::new(spool);
        loop {
            let response = page(&request).context(CoreSnafu)?;
            for fact in response.facts {
                self.write_fact(&fact, zone, &mut buffered)?;
            }
            match response.next_after {
                Some(cursor) => request.after = Some(cursor),
                None => break,
            }
        }
        let mut buffered = buffered
            .into_inner()
            .map_err(|error| error.into_error())
            .context(OutputSnafu)?;
        buffered.rewind().context(OutputSnafu)?;
        io::copy(&mut buffered, output).context(OutputSnafu)?;
        Ok(())
    }
    fn local(value: i64, zone: &TimeZone) -> Result<String, DumpDayError> {
        Ok(jiff::Timestamp::from_millisecond(value)
            .context(DateSnafu)?
            .to_zoned_datetime(zone.clone())
            .to_string())
    }
    fn write_fact(
        &self,
        fact: &FactRecord,
        zone: &TimeZone,
        output: &mut impl Write,
    ) -> Result<(), DumpDayError> {
        let start = Self::local(fact.start_utc_ms, zone)?;
        let end = Self::local(fact.endpoint().context(InvalidShapeSnafu)?, zone)?;
        let mut value = serde_json::to_value(fact).context(JsonSnafu)?;
        match self.format {
            DumpFormat::Json => {
                let fields = value.as_object_mut().context(InvalidShapeSnafu)?;
                fields.insert("start_local".into(), start.into());
                fields.insert(
                    "end_local".into(),
                    if fact.end_utc_ms.is_some() {
                        end.clone().into()
                    } else {
                        serde_json::Value::Null
                    },
                );
                fields.insert(
                    "confirmed_local".into(),
                    if fact.confirmed_utc_ms.is_some() {
                        end.into()
                    } else {
                        serde_json::Value::Null
                    },
                );
                serde_json::to_writer(&mut *output, &value).context(JsonSnafu)?;
                writeln!(output).context(OutputSnafu)?;
            }
            DumpFormat::Text => {
                write!(
                    output,
                    "{} id={} start={} ({}) end=",
                    fact.fields.label(),
                    fact.id.0,
                    start,
                    fact.start_utc_ms
                )
                .context(OutputSnafu)?;
                if fact.end_utc_ms.is_some() {
                    write!(
                        output,
                        "{end} ({})",
                        fact.endpoint().context(InvalidShapeSnafu)?
                    )
                    .context(OutputSnafu)?;
                } else {
                    write!(
                        output,
                        "open (confirmed {end} ({}))",
                        fact.endpoint().context(InvalidShapeSnafu)?
                    )
                    .context(OutputSnafu)?;
                }
                write!(
                    output,
                    " duration_ms={} end_reason={}",
                    fact.duration_ms
                        .map_or_else(|| "null".into(), |value| value.to_string()),
                    match fact.end_reason {
                        Some(reason) => reason.label(),
                        None => "null",
                    }
                )
                .context(OutputSnafu)?;
                write!(
                    output,
                    " run_id={} segment_id={}",
                    serde_json::json!(fact.run_id),
                    serde_json::json!(fact.segment_id)
                )
                .context(OutputSnafu)?;
                let fields = value.as_object_mut().context(InvalidShapeSnafu)?;
                for key in COMMON_FIELDS {
                    fields.remove(key);
                }
                for (key, value) in fields {
                    write!(output, " {key}={value}").context(OutputSnafu)?;
                }
                writeln!(output).context(OutputSnafu)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quartz_data::store::{
        Store,
        capture::{CaptureKeys, RunMetadata},
    };
    use quartz_domain::capture::{
        self as capture, AvailabilityEndReason, AvailabilityReason, CaptureGap, CaptureWrite,
        Checkpoint, ClockEndReason, GapReason, IntervalEndReason, IntervalFact, MonoInstant,
        NoForegroundReason, OpenAvailability, OpenInterval, RowId, RunEndReason, RunId, SegmentId,
        SessionKey, StopReason, TimeRange, TimedPolicy, TimedState, Timestamp, UtcInstant,
    };
    use quartz_types::WindowsSessionId;

    struct CountingSpool {
        file: io::Cursor<Vec<u8>>,
        writes: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        failure: Option<io::ErrorKind>,
    }
    impl Write for CountingSpool {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.writes
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if let Some(kind) = self.failure {
                return Err(kind.into());
            }
            self.file.write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl io::Read for CountingSpool {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            io::Read::read(&mut self.file, bytes)
        }
    }
    impl io::Seek for CountingSpool {
        fn seek(&mut self, position: io::SeekFrom) -> io::Result<u64> {
            io::Seek::seek(&mut self.file, position)
        }
    }
    #[test]
    fn small_export_coalesces_fact_fields_into_one_spool_write() {
        let writes = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let spool = CountingSpool {
            file: io::Cursor::new(Vec::new()),
            writes: writes.clone(),
            failure: None,
        };
        let mut output = Vec::new();
        DumpDay::new("2025-01-02", DumpFormat::Json).write_pages_to(|_| Ok(quartz_schema::query::QueryFactsResponse {
            facts: vec![serde_json::from_value(serde_json::json!({"kind":"clock_segment", "id":1, "start_utc_ms":0, "end_utc_ms":1})).expect("fact")],
            next_after: None,
        }), &TimeZone::UTC, &mut output, spool).expect("export");
        assert!(!output.is_empty());
        assert_eq!(writes.load(std::sync::atomic::Ordering::Relaxed), 1);
    }
    #[test]
    fn spool_flush_failure_returns_output_error_before_publishing_records() {
        let spool = CountingSpool {
            file: io::Cursor::new(Vec::new()),
            writes: Default::default(),
            failure: Some(io::ErrorKind::PermissionDenied),
        };
        let mut output = Vec::new();
        let error = DumpDay::new("2025-01-02", DumpFormat::Json).write_pages_to(|_| Ok(quartz_schema::query::QueryFactsResponse {
            facts: vec![serde_json::from_value(serde_json::json!({"kind":"clock_segment", "id":1, "start_utc_ms":0, "end_utc_ms":1})).expect("fact")],
            next_after: None,
        }), &TimeZone::UTC, &mut output, spool).expect_err("failed spool write");
        assert!(
            matches!(error, DumpDayError::Output { source } if source.kind() == io::ErrorKind::PermissionDenied)
        );
        assert!(output.is_empty());
    }

    #[test]
    fn failed_continuation_publishes_no_partial_export() {
        let dump = DumpDay::new("2025-01-02", DumpFormat::Json);
        let mut output = Vec::new();
        let mut calls = 0;
        let fact: FactRecord = serde_json::from_value(serde_json::json!({
            "kind":"clock_segment", "id":1, "start_utc_ms":0, "end_utc_ms":1
        }))
        .expect("fact");
        let error = dump
            .write_pages(
                |request| {
                    calls += 1;
                    if request.after.is_some() {
                        return Err(CallCoreError::Protocol {
                            kind: quartz_protocol::ErrorKind::Busy,
                        });
                    }
                    Ok(quartz_schema::query::QueryFactsResponse {
                        next_after: Some(fact.cursor()),
                        facts: vec![fact.clone()],
                    })
                },
                &TimeZone::UTC,
                &mut output,
            )
            .expect_err("failed continuation");
        assert_eq!(calls, 2);
        assert!(matches!(
            error,
            DumpDayError::Core {
                source: CallCoreError::Protocol {
                    kind: quartz_protocol::ErrorKind::Busy
                }
            }
        ));
        assert!(output.is_empty(), "a failed export must publish no records");
    }

    fn at(text: &str) -> Timestamp {
        let utc: jiff::Timestamp = text.parse().expect("fixture timestamp");
        Timestamp {
            utc: UtcInstant::new(utc),
            mono: MonoInstant::try_from(utc.as_millisecond())
                .expect("fixture uses nonnegative monotonic readings"),
        }
    }
    #[test]
    fn dumps_midnight_pieces_open_confirmations_and_local_calendar_day() {
        let temporary = tempfile::tempdir().expect("temporary directory");
        let directory = DataDirectory::new(temporary.path());
        let mut store = Store::open(&directory).expect("create migrated database");
        let start = at("2025-01-01T23:59:00Z");
        let midnight = at("2025-01-02T00:00:00Z");
        let one = at("2025-01-02T00:01:00Z");
        let two = at("2025-01-02T00:02:00Z");
        let three = at("2025-01-02T00:03:00Z");
        let end = at("2025-01-02T00:04:00Z");
        let run = RunId::new(1);
        let segment = SegmentId::from_persisted(1);
        let id = RowId::from_persisted(1);
        let mut writes = vec![
            CaptureWrite::OpenRun { run, at: start },
            CaptureWrite::OpenClockSegment { segment, at: start },
            CaptureWrite::OpenInterval(OpenInterval {
                id,
                segment,
                session: SessionKey::from_persisted(1),
                start,
                fact: IntervalFact::Window {
                    instance: Some(capture::WindowId::from_persisted(1)),
                    fields: capture::CapturedFields {
                        level: capture::CaptureLevel::TitleHidden,
                        title: None,
                        title_status: capture::TitleStatus::Redacted,
                        privacy: Some(capture::PrivacyExplanation {
                            rule_id: "test@1".into(),
                            label: Some(capture::PrivacyLabel::Key(
                                "privacy.label.title_hidden".into(),
                            )),
                        }),
                        web: quartz_domain::rules::WebAction::None,
                    },
                },
            }),
            CaptureWrite::CloseInterval {
                id,
                at: one,
                reason: IntervalEndReason::NoForeground,
            },
            CaptureWrite::OpenInterval(OpenInterval {
                id: RowId::from_persisted(2),
                segment,
                session: SessionKey::from_persisted(2),
                start: one,
                fact: IntervalFact::Window {
                    instance: Some(capture::WindowId::from_persisted(1)),
                    fields: capture::CapturedFields {
                        level: capture::CaptureLevel::Full,
                        title: Some("文档\n\"quoted\"".into()),
                        title_status: capture::TitleStatus::Ok,
                        privacy: None,
                        web: quartz_domain::rules::WebAction::Full,
                    },
                },
            }),
            CaptureWrite::CloseInterval {
                id: RowId::from_persisted(2),
                at: two,
                reason: IntervalEndReason::Locked,
            },
            CaptureWrite::OpenAvailability(OpenAvailability {
                id: RowId::from_persisted(3),
                segment,
                reason: AvailabilityReason::Stopped(StopReason::Locked),
                start: two,
                idle: None,
            }),
            CaptureWrite::CloseAvailability {
                id: RowId::from_persisted(3),
                at: three,
                reason: AvailabilityEndReason::Resumed,
            },
            CaptureWrite::RecordGap(CaptureGap {
                segment,
                range: TimeRange { start: three, end },
                reason: GapReason::EventOverload,
            }),
            CaptureWrite::SetTimedState(TimedState {
                policy: TimedPolicy::KeepTiming,
                started: one.utc,
                until: two.utc,
            }),
            CaptureWrite::CloseClockSegment {
                segment,
                at: end,
                reason: ClockEndReason::RunEnd,
            },
            CaptureWrite::CloseRun {
                run,
                at: end,
                reason: RunEndReason::Shutdown,
            },
        ];
        // Production's capture core emits explicit foreground pieces at UTC midnight.
        let CaptureWrite::OpenInterval(mut second_piece) =
            writes.get(2).expect("indexed item").clone()
        else {
            panic!("fixture foreground");
        };
        second_piece.id = RowId::from_persisted(4);
        second_piece.start = midnight;
        *writes.get_mut(3).expect("fixture close interval") = CaptureWrite::CloseInterval {
            id,
            at: midnight,
            reason: IntervalEndReason::MidnightSplit,
        };
        writes.splice(
            4..4,
            [
                CaptureWrite::OpenInterval(second_piece),
                CaptureWrite::CloseInterval {
                    id: RowId::from_persisted(4),
                    at: one,
                    reason: IntervalEndReason::NoForeground,
                },
            ],
        );
        writes.insert(
            2,
            CaptureWrite::ObserveWindow {
                instance: capture::WindowInstance {
                    id: capture::WindowId::from_persisted(1),
                    handle: capture::WindowHandle::new(42),
                    process: capture::ProcessId::new(7),
                    process_created_utc: Some(start.utc),
                    generation: capture::InstanceGeneration::initial(),
                    class: "TestWindow".into(),
                    app: capture::AppIdentity::Exe(r"c:\test\editor.exe".into()),
                    metadata_source: capture::MetadataSource::Process,
                    exe_name: Some("editor.exe".into()),
                    display_name: "Editor".into(),
                    first_seen: start,
                },
                at: start,
            },
        );
        let metadata = RunMetadata {
            device_id: "test-device".into(),
            win_session_id: WindowsSessionId::new(1),
            app_version: "test".into(),
        };
        let mut keys = CaptureKeys::default();
        store
            .capture_transaction(&mut keys, &metadata, |capture| {
                capture.execute_writes(run, &writes)
            })
            .expect("capture write path");
        let open_run = RunId::new(2);
        let open_start = at("2025-01-02T00:05:00Z");
        let confirmed = at("2025-01-02T00:06:00Z");
        let open_writes = vec![
            CaptureWrite::OpenRun {
                run: open_run,
                at: open_start,
            },
            CaptureWrite::OpenClockSegment {
                segment,
                at: open_start,
            },
            CaptureWrite::OpenInterval(OpenInterval {
                id,
                segment,
                session: SessionKey::from_persisted(1),
                start: open_start,
                fact: IntervalFact::NoForeground(NoForegroundReason::Empty),
            }),
            CaptureWrite::Checkpoint(Checkpoint {
                run: open_run,
                segment,
                interval: Some(id),
                web: None,
                availability: Vec::new(),
                at: confirmed,
                commit_by_mono: confirmed.mono,
            }),
        ];
        store
            .capture_transaction(&mut keys, &metadata, |capture| {
                capture.execute_writes(open_run, &open_writes)
            })
            .expect("open capture rows");
        // Keep the writer alive: reads must work concurrently with the WAL writer.
        let mut reader =
            ReadOnlyStore::open(&directory.database()).expect("read-only WAL snapshot");
        let zone = TimeZone::fixed(jiff::tz::Offset::from_hours(2).expect("fixed test zone"));
        let mut output = Vec::new();
        DumpDay::new("2025-01-02", DumpFormat::Text)
            .write(&mut reader, &zone, &mut output)
            .expect("text dump");
        let text = String::from_utf8(output).expect("UTF-8 output");
        assert!(
            text.contains("start=2025-01-02T01:59:00+02:00"),
            "local endpoint: {text}"
        );
        assert!(
            text.contains(&format!("({})", midnight.utc.get().as_millisecond())),
            "UTC midnight piece"
        );
        for expected in [
            "foreground id=",
            "no_foreground id=",
            "availability id=",
            "capture_gap id=",
            "timed_policy id=",
            "end_reason=midnight_split",
            "capture_level=\"title_hidden\"",
            "reason=\"locked\"",
            "open (confirmed 2025-01-02T02:06:00+02:00",
        ] {
            assert!(text.contains(expected), "missing {expected}: {text}");
        }
        assert!(
            text.contains("app_display_name=\"Editor\""),
            "application display name"
        );
        assert!(
            text.contains("window_instance_id=1"),
            "stored window identity"
        );
        let mut json = Vec::new();
        DumpDay::new("2025-01-02", DumpFormat::Json)
            .write(&mut reader, &zone, &mut json)
            .expect("JSON dump");
        let rows: Vec<serde_json::Value> = String::from_utf8(json)
            .expect("UTF-8 JSON")
            .lines()
            .map(|line| serde_json::from_str(line).expect("one JSON object per line"))
            .collect();
        let locked = rows
            .iter()
            .find(|row| row.get("reason").and_then(serde_json::Value::as_str) == Some("locked"))
            .expect("locked availability");
        assert_eq!(locked.get("exception"), Some(&serde_json::Value::Null));
        let policy = rows
            .iter()
            .find(|row| row.get("kind").expect("kind field") == "timed_policy")
            .expect("timed policy");
        assert_eq!(policy.get("privacy_mode"), Some(&serde_json::Value::Null));
        assert_eq!(
            text.lines().count(),
            rows.len(),
            "escaped titles preserve one record per line"
        );
        assert!(
            rows.iter()
                .any(|row| row.get("title").and_then(serde_json::Value::as_str)
                    == Some("文档\n\"quoted\"")
                    && row.get("hwnd").and_then(serde_json::Value::as_i64) == Some(42)),
            "stored Unicode title and window details"
        );
        assert!(
            rows.iter()
                .filter(
                    |row| row.get("capture_level").and_then(serde_json::Value::as_str)
                        == Some("title_hidden")
                )
                .all(|row| row.get("title").is_none()),
            "redacted titles are absent"
        );
        assert!(
            rows.windows(2).all(|rows| rows
                .first()
                .expect("first item")
                .get("start_utc_ms")
                .expect("start_utc_ms field")
                .as_i64()
                <= rows
                    .get(1)
                    .expect("indexed item")
                    .get("start_utc_ms")
                    .expect("start_utc_ms field")
                    .as_i64()),
            "chronological order"
        );
        assert!(
            rows.iter().any(
                |row| row.get("confirmed_utc_ms").expect("confirmed_utc_ms field")
                    == confirmed.utc.get().as_millisecond()
                    && row.get("end_utc_ms").expect("end_utc_ms field").is_null()
            ),
            "open confirmation"
        );
        for date in ["2025-01-01", "2025-01-03"] {
            let mut empty = Vec::new();
            DumpDay::new(date, DumpFormat::Json)
                .write(&mut reader, &zone, &mut empty)
                .expect("adjacent day dump");
            assert!(
                empty.is_empty(),
                "local date {date} must have no intersecting records"
            );
        }
        #[cfg(windows)]
        SelfContainedPipe::assert_identity(store, temporary, &mut reader);
    }
    #[cfg(windows)]
    #[test]
    fn paged_pipe_dump_matches_offline_bytes() {
        let fixture = quartz_data::store::test_support::query::QueryFixture::new(800);
        let mut reader =
            ReadOnlyStore::open_facts(&DataDirectory::new(fixture.directory.path()).database())
                .expect("temporary offline reader");
        SelfContainedPipe::assert_identity(fixture.store, fixture.directory, &mut reader);
    }

    #[cfg(windows)]
    #[test]
    fn missing_core_fails_with_explicit_offline_hint_and_no_output() {
        use crate::platform::windows::ipc::{CoreClient, OpenCorePipeError, PipeName};
        let name = PipeName::for_test(windows::core::GUID::new().expect("absent test pipe"));
        let mut output = Vec::new();
        let error = DumpDay::new("2025-01-02", DumpFormat::Text)
            .write_pipe(
                CoreClient::connect_named(&name, quartz_protocol::HelloRole::Cli),
                &TimeZone::UTC,
                &mut output,
            )
            .expect_err("missing core must fail");
        assert!(error.to_string().contains("--offline"));
        assert!(
            matches!(error, DumpDayError::Core { source: CallCoreError::Open { source } } if matches!(source, OpenCorePipeError::CoreNotRunning { .. }))
        );
        assert!(output.is_empty(), "failed pipe connection writes no facts");
    }

    #[cfg(windows)]
    struct SelfContainedPipe;
    #[cfg(windows)]
    impl SelfContainedPipe {
        fn assert_identity(
            mut store: Store,
            directory: tempfile::TempDir,
            reader: &mut ReadOnlyStore,
        ) {
            use crate::platform::windows::ipc::{
                CoreClient, PipeName, PipeServer, PipeServerConfig, ProcessIdentity,
            };
            store
                .seed_categories()
                .expect("builtin categories for query server");
            let database =
                quartz_core::persistence::query_dispatch::test_support::TestDatabase::with_fixture(
                    quartz_data::store::test_support::query::QueryFixture {
                        store,
                        directory,
                        start: 0,
                        count: 0,
                    },
                );
            let status = quartz_core::ipc::StatusPublisher::new(quartz_schema::InstanceId(
                "dump-test".into(),
            ));
            let name =
                PipeName::for_test(windows::core::GUID::new().expect("unique dump test pipe"));
            let server = PipeServer::start(PipeServerConfig {
                shutdown_timeout: quartz_core::core::app::SHUTDOWN_TIMEOUT,
                owner: ProcessIdentity::current().expect("test identity"),
                name: name.clone(),
                timeouts: Default::default(),
                services: quartz_core::ipc::Services {
                    selfreg: quartz_core::core::app::SelfregPort::unavailable(),
                    icons: quartz_core::IconPort::unavailable(),
                    summary: quartz_core::core::app::ports::summary::SummaryTask::channel(
                        std::sync::Arc::new(|| {}),
                    )
                    .task,
                    queries: database.port.clone(),
                    versions: database.versions.clone(),
                    writes: quartz_core::ipc::WriteChannel::new().port,
                    status: status.subscribe(),
                    browser_streams: status.browser_streams(),
                    browser: quartz_core::ipc::browser::BrowserCapturePort::noop(),
                    browser_hosts:
                        quartz_core::core::browser_hosts::test_support::in_memory_browser_hosts(),
                    ui: std::sync::Arc::new(|_| Ok(())),
                    timed: quartz_core::ipc::TimedPolicyPort::unavailable(),
                },
            })
            .expect("in-process pipe server");
            let zone = TimeZone::try_system().expect("system test zone");
            let mut row_count = 0;
            for format in [DumpFormat::Text, DumpFormat::Json] {
                for date in ["2025-01-01", "2025-01-02", "2025-01-03"] {
                    let dump = DumpDay::new(date, format);
                    let mut offline = Vec::new();
                    dump.write(reader, &zone, &mut offline)
                        .expect("offline dump");
                    let mut pipe = Vec::new();
                    dump.write_pipe(
                        CoreClient::connect_named(&name, quartz_protocol::HelloRole::Cli),
                        &zone,
                        &mut pipe,
                    )
                    .expect("pipe dump");
                    assert_eq!(pipe, offline, "byte identity for {date} {format:?}");
                    if format == DumpFormat::Json {
                        row_count += offline.iter().filter(|byte| **byte == b'\n').count();
                    }
                }
            }
            assert!(row_count > 0, "rich fixture must be dumped");
            server.shutdown().expect("stop test pipe");
        }
    }
}
