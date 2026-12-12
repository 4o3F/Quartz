//! Fact-range and staged pipeline timings for an independent simulation database.

use quartz_domain::capture::limits::UTC_DAY_MS;
#[cfg(windows)]
mod locale;
mod memory;

use crate::simulation::{SimulationPath, ValidateSimulationError};
use quartz_data::store::{self, RangeRowCounts, ReadOnlyStore};
use snafu::{ResultExt, Snafu};
use std::{
    hint,
    io::{self, Write},
    path::Path,
    time::Instant,
};

fn read_first_weekday() -> Result<quartz_schema::state::Weekday, ()> {
    #[cfg(windows)]
    {
        locale::read_first_weekday()
    }
    #[cfg(not(windows))]
    Err(())
}

/// Resources 08 §2.1: day/week/year reads each execute 100 times.
pub(crate) const DEFAULT_RUNS: u32 = 100;
/// Resources 08 §2.1 compares day, seven-day week, and 365-day year reads.
const WEEK_DAYS: i64 = 7;
const YEAR_DAYS: i64 = 365;
/// Nearest-rank percentiles required by resources 08 §2.1.
const PERCENTILE_BASE: usize = 100;
const MEDIAN_PERCENT: usize = 50;
const TAIL_PERCENT: usize = 95;
/// Resource measurements 08 §2.1 express query durations in milliseconds.
const MILLISECONDS_PER_SECOND: f64 = 1_000.0;
const WEBSITE_RULES: &str = "format='quartz-rules/1'\n[set]\nkey='user.benchmark-websites'\nkind='classification'\nname='Benchmark websites'\n[[rule]]\nid='github'\nlabel='GitHub'\ncategory='builtin:learning'\nwhen=[{field='web.domain',op='domain_suffix',value='github.com'}]\n[[rule]]\nid='wikipedia'\nlabel='Wikipedia'\ncategory='builtin:learning'\nwhen=[{field='web.domain',op='domain_suffix',value='wikipedia.org'}]\n[[rule]]\nid='youtube'\nlabel='YouTube'\ncategory='builtin:entertainment'\nwhen=[{field='web.domain',op='domain_suffix',value='youtube.com'}]\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClassificationWorkload {
    WithoutWebsiteRules,
    WithWebsiteRules,
}
impl ClassificationWorkload {
    const ALL: [Self; 2] = [Self::WithoutWebsiteRules, Self::WithWebsiteRules];
    fn label(self) -> &'static str {
        match self {
            Self::WithoutWebsiteRules => "without_website_rules",
            Self::WithWebsiteRules => "with_website_rules",
        }
    }
}

#[derive(Debug, Snafu)]
pub(crate) enum BenchQueryError {
    #[snafu(display("{source}"))]
    Path { source: ValidateSimulationError },
    #[snafu(display("could not seed builtin categories"))]
    SeedCategories { source: store::SeedCategoriesError },
    #[snafu(display("could not open simulation read-only: {source}"))]
    Open { source: store::OpenStoreError },
    #[snafu(display("{source}"))]
    Read { source: store::ReadFactsError },
    #[snafu(display("simulation database has no closed runs"))]
    Empty,
    #[snafu(display("could not run query pipeline: {source}"))]
    Query {
        source: quartz_data::query::RunQueryError,
    },
    #[snafu(display("could not load simulation rule snapshot: {source}"))]
    Rules {
        source: quartz_data::store::rules::LoadRulesError,
    },
    #[snafu(display("could not build simulation rule snapshot: {source}"))]
    Registry {
        source: quartz_domain::rules::registry::CreateRuleRegistryError,
    },
    #[snafu(display("could not prepare isolated benchmark database: {source}"))]
    Temporary { source: io::Error },
    #[snafu(display("could not install benchmark builtin data: {source}"))]
    Builtins {
        source: quartz_data::rules::registry::OpenRegistryShellError,
    },
    #[snafu(display("could not prepare classification workload: {source}"))]
    Workload {
        source: Box<quartz_data::store::PrepareClassificationWorkloadError>,
    },
    #[snafu(display("prepared database has no builtin classification set"))]
    MissingClassification,
    #[snafu(display("website classification workload has no web intervals"))]
    EmptyWebWorkload,
    #[snafu(display("could not install website benchmark rules: {source}"))]
    WebsiteRules {
        source: Box<quartz_data::rules::registry::RunRegistryCommandError>,
    },
    #[snafu(display("benchmark day has no visible document identity"))]
    MissingDocument,
    #[snafu(display("runs must be positive"))]
    Runs,
    #[cfg(windows)]
    #[snafu(display("could not sample private bytes: {source}"))]
    Memory { source: windows::core::Error },
    #[snafu(display("could not write benchmark output: {source}"))]
    Output { source: io::Error },
}
/// Selects the measured query pipelines, optionally followed by raw fact scans.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum BenchQueryScope {
    #[default]
    All,
    Pipeline,
    Unclassified,
    Range,
}
/// A single range workload selected by the isolated-process benchmark driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RangeScenario {
    SevenDayCategory,
    SevenDayAll,
    SevenWeekCategory,
    SevenWeekAll,
    AnnualWeekCategory,
    AnnualWeekAll,
    AnnualDayCategory,
    AnnualDayAll,
}
impl RangeScenario {
    const ALL: [Self; 8] = [
        Self::SevenDayCategory,
        Self::SevenDayAll,
        Self::SevenWeekCategory,
        Self::SevenWeekAll,
        Self::AnnualWeekCategory,
        Self::AnnualWeekAll,
        Self::AnnualDayCategory,
        Self::AnnualDayAll,
    ];
    fn days(self) -> i64 {
        match self {
            Self::SevenDayCategory
            | Self::SevenDayAll
            | Self::SevenWeekCategory
            | Self::SevenWeekAll => WEEK_DAYS,
            Self::AnnualWeekCategory
            | Self::AnnualWeekAll
            | Self::AnnualDayCategory
            | Self::AnnualDayAll => YEAR_DAYS,
        }
    }
    fn bucket(self) -> quartz_schema::query::RangeBucket {
        match self {
            Self::SevenDayCategory
            | Self::SevenDayAll
            | Self::AnnualDayCategory
            | Self::AnnualDayAll => quartz_schema::query::RangeBucket::Day,
            Self::SevenWeekCategory
            | Self::SevenWeekAll
            | Self::AnnualWeekCategory
            | Self::AnnualWeekAll => quartz_schema::query::RangeBucket::Week,
        }
    }
    fn dimensions(self) -> Vec<quartz_schema::query::RangeDimension> {
        use quartz_schema::query::RangeDimension;
        match self {
            Self::SevenDayCategory
            | Self::SevenWeekCategory
            | Self::AnnualWeekCategory
            | Self::AnnualDayCategory => vec![RangeDimension::Category],
            Self::SevenDayAll | Self::SevenWeekAll | Self::AnnualWeekAll | Self::AnnualDayAll => {
                vec![
                    RangeDimension::Category,
                    RangeDimension::App,
                    RangeDimension::Document,
                ]
            }
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::SevenDayCategory => "pipeline.range.7.day.category",
            Self::SevenDayAll => "pipeline.range.7.day.all",
            Self::SevenWeekCategory => "pipeline.range.7.week.category",
            Self::SevenWeekAll => "pipeline.range.7.week.all",
            Self::AnnualWeekCategory => "pipeline.range.365.week.category",
            Self::AnnualWeekAll => "pipeline.range.365.week.all",
            Self::AnnualDayCategory => "pipeline.range.365.day.category",
            Self::AnnualDayAll => "pipeline.range.365.day.all",
        }
    }
    #[cfg(all(windows, test))]
    fn runs(self) -> u32 {
        /// Annual scans default to ten latency samples, plus a separate peak scan.
        const ANNUAL_RUNS: u32 = 10;
        match self {
            Self::SevenDayCategory
            | Self::SevenDayAll
            | Self::SevenWeekCategory
            | Self::SevenWeekAll => DEFAULT_RUNS,
            Self::AnnualWeekCategory
            | Self::AnnualWeekAll
            | Self::AnnualDayCategory
            | Self::AnnualDayAll => ANNUAL_RUNS,
        }
    }
}
/// Uses an isolated workload copy, or reads a previously prepared database unchanged.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum BenchQueryInput {
    #[default]
    Isolated,
    Prepared,
}
#[derive(Debug)]
pub(crate) struct BenchQuery<'path> {
    path: &'path Path,
    runs: u32,
    scope: BenchQueryScope,
    input: BenchQueryInput,
    range_scenario: Option<RangeScenario>,
}
impl<'path> BenchQuery<'path> {
    pub(crate) fn new(path: &'path Path, runs: u32) -> Self {
        Self {
            path,
            runs,
            scope: BenchQueryScope::All,
            input: BenchQueryInput::Isolated,
            range_scenario: None,
        }
    }
    pub(crate) fn with_scope(mut self, scope: BenchQueryScope) -> Self {
        self.scope = scope;
        self
    }
    pub(crate) fn with_input(mut self, input: BenchQueryInput) -> Self {
        self.input = input;
        self
    }
    pub(crate) fn run(&self) -> Result<(), BenchQueryError> {
        let path = SimulationPath::offline(self.path).context(PathSnafu)?;
        self.run_validated(&path)
    }
    fn run_validated(&self, path: &SimulationPath) -> Result<(), BenchQueryError> {
        if self.input == BenchQueryInput::Prepared {
            let mut reader = ReadOnlyStore::open_facts(path.as_path()).context(OpenSnafu)?;
            let state = reader.rule_sets().load().context(RulesSnafu)?;
            snafu::ensure!(
                state
                    .sets()
                    .keys()
                    .any(|key| key.as_str() == "builtin.classification"),
                MissingClassificationSnafu
            );
            let mut output = io::stdout().lock();
            writeln!(output, "workload=prepared prepared_before_timing=true")
                .context(OutputSnafu)?;
            return self.measure(reader, &mut output);
        }
        let temporary = tempfile::Builder::new()
            .prefix("quartz-bench-query-")
            .tempdir()
            .context(TemporarySnafu)?;
        let mut copies = Vec::new();
        for workload in ClassificationWorkload::ALL {
            let directory =
                quartz_data::DataDirectory::new(temporary.path().join(workload.label()));
            Self::prepare_workload(path.as_path(), &directory, workload)?;
            copies.push((workload, directory));
        }
        let mut output = io::stdout().lock();
        for (workload, directory) in copies {
            let reader = ReadOnlyStore::open_facts(&directory.database()).context(OpenSnafu)?;
            self.measure_classification_workload(reader, workload, &mut output)?;
        }
        Ok(())
    }
    fn prepare_workload(
        source: &Path,
        directory: &quartz_data::DataDirectory,
        workload: ClassificationWorkload,
    ) -> Result<(), BenchQueryError> {
        std::fs::create_dir_all(directory.as_path()).context(TemporarySnafu)?;
        let mut original = ReadOnlyStore::open_facts(source).context(OpenSnafu)?;
        let counts = original.row_counts().context(ReadSnafu)?;
        if workload == ClassificationWorkload::WithWebsiteRules {
            snafu::ensure!(counts.web_intervals > 0, EmptyWebWorkloadSnafu);
        }
        original
            .copy_simulation(&directory.database())
            .context(OpenSnafu)?;
        let mut store = quartz_data::store::Store::open(directory).context(OpenSnafu)?;
        store.seed_categories().context(SeedCategoriesSnafu)?;
        let now = quartz_domain::capture::UtcInstant::try_from(0).expect("benchmark UTC origin");
        let mut registry = quartz_data::rules::registry::RegistryShell::open(&mut store, now)
            .context(BuiltinsSnafu)?;
        store
            .use_classification_workload()
            .map_err(|source| BenchQueryError::Workload {
                source: Box::new(source),
            })?;
        if workload == ClassificationWorkload::WithWebsiteRules {
            registry
                .run(
                    &mut store,
                    now,
                    quartz_domain::rules::registry::RegistryCommand::Apply {
                        key: "user.benchmark-websites".parse().expect("benchmark key"),
                        file: "benchmark-websites.toml".into(),
                        text: WEBSITE_RULES.into(),
                        base_version: 0,
                    },
                )
                .map_err(|source| BenchQueryError::WebsiteRules {
                    source: Box::new(source),
                })?;
        }
        store.finish_simulation();
        Ok(())
    }
    fn measure_classification_workload(
        &self,
        reader: ReadOnlyStore,
        workload: ClassificationWorkload,
        output: &mut impl Write,
    ) -> Result<(), BenchQueryError> {
        writeln!(
            output,
            "workload={} prepared_before_timing=true",
            workload.label()
        )
        .context(OutputSnafu)?;
        self.measure(reader, output)
    }
    fn measure(
        &self,
        mut reader: ReadOnlyStore,
        output: &mut impl Write,
    ) -> Result<(), BenchQueryError> {
        use snafu::OptionExt;
        snafu::ensure!(self.runs > 0, RunsSnafu);
        let counts = reader.row_counts().context(ReadSnafu)?;
        writeln!(output, "web_rows={} foreground_rows={} availability_rows={} gap_rows={} runs={} web_workload={}",
            counts.web_intervals, counts.intervals, counts.availability_intervals, counts.capture_gaps,
            self.runs, if counts.web_intervals > 0 { "linked" } else { "empty" }).context(OutputSnafu)?;
        let extent = reader.extent().context(ReadSnafu)?.context(EmptySnafu)?;
        let from = extent.from_utc_ms;
        reader = self.measure_pipeline(reader, from, memory::PrivateBytes::sample()?, output)?;
        match self.scope {
            BenchQueryScope::All => self.measure_fact_reads(&mut reader, from, output),
            BenchQueryScope::Pipeline | BenchQueryScope::Unclassified | BenchQueryScope::Range => {
                Ok(())
            }
        }
    }
    fn measure_fact_reads(
        &self,
        reader: &mut ReadOnlyStore,
        from: i64,
        output: &mut impl Write,
    ) -> Result<(), BenchQueryError> {
        writeln!(
            output,
            concat!(
                "fact range reads; foreground + availability + gaps; runs={}; ",
                "nearest-rank percentiles; includes first read"
            ),
            self.runs,
        )
        .context(OutputSnafu)?;
        for (name, days) in [("day", 1), ("week", WEEK_DAYS), ("year", YEAR_DAYS)] {
            let to = from.saturating_add(days * UTC_DAY_MS);
            let mut samples = Vec::with_capacity(
                usize::try_from(self.runs).expect("run count fits usize on supported targets"),
            );
            let mut counts = RangeRowCounts::default();
            for _ in 0..self.runs {
                let start = Instant::now();
                let rows = reader.fact_range(from, to).context(ReadSnafu)?;
                counts = rows.counts();
                hint::black_box(&rows);
                samples.push(start.elapsed());
            }
            samples.sort_unstable();
            let percentile = |percent: usize| {
                samples[(samples.len() * percent).div_ceil(PERCENTILE_BASE) - 1].as_secs_f64()
                    * MILLISECONDS_PER_SECOND
            };
            let maximum = samples[samples.len() - 1].as_secs_f64() * MILLISECONDS_PER_SECOND;
            writeln!(
                output,
                concat!(
                    "{} from_utc_ms={} to_utc_ms={} rows={} foreground={} availability={} gaps={} ",
                    "p50_ms={:.3} p95_ms={:.3} max_ms={:.3}",
                ),
                name,
                from,
                to,
                counts.total(),
                counts.foreground,
                counts.availability,
                counts.gaps,
                percentile(MEDIAN_PERCENT),
                percentile(TAIL_PERCENT),
                maximum,
            )
            .context(OutputSnafu)?;
        }
        Ok(())
    }
    fn measure_pipeline(
        &self,
        mut reader: ReadOnlyStore,
        from: i64,
        idle: memory::PrivateBytes,
        output: &mut impl Write,
    ) -> Result<ReadOnlyStore, BenchQueryError> {
        use quartz_data::query::QueryRequest;
        use quartz_schema::query::{
            MillisecondsPerPixel, QueryDayRequest, QueryPendingAwayRequest, QueryTimelineRequest,
            TimelineDetail,
        };
        let registry = quartz_domain::rules::registry::RuleRegistry::from_state(
            reader.rule_sets().load().context(RulesSnafu)?,
        )
        .context(RegistrySnafu)?;
        let rules = registry.snapshots().load();
        let zone =
            quartz_data::query::RunQueryError::system_time_zone(jiff::tz::TimeZone::try_system)
                .context(QuerySnafu)?;
        let local_date = jiff::Timestamp::from_millisecond(from)
            .map_err(quartz_data::query::RunQueryError::from)
            .context(QuerySnafu)?
            .to_zoned_datetime(zone.clone())
            .date();
        let offset = reader
            .query_settings()
            .map_err(quartz_data::query::RunQueryError::from)
            .context(QuerySnafu)?
            .day_start_offset;
        let calendar =
            quartz_data::query::calendar::DayCalendar::in_zone(local_date, offset, zone.clone())
                .context(QuerySnafu)?;
        if self.scope == BenchQueryScope::Range {
            writeln!(
                output,
                "range calendar: start_date={local_date} system_zone={:?} day_start_offset_min={}",
                zone.clone(),
                offset.minutes()
            )
            .context(OutputSnafu)?;
            return self.measure_range(reader, local_date, rules, idle, output);
        }
        if self.scope == BenchQueryScope::Unclassified {
            return self.measure_unclassified(reader, local_date, rules, idle, output);
        }
        // 60 seconds per pixel gives a 1,440-pixel daily timeline.
        const BENCH_PIXEL_MS: u64 = 60_000;
        writeln!(output, "pipeline local_date={local_date} system_zone={:?} day_start_offset_min={} from_utc_ms={} day_to_utc_ms={} ms_per_pixel={BENCH_PIXEL_MS}", zone.clone(), offset.minutes(), calendar.range.start, calendar.range.end).context(OutputSnafu)?;
        let timeline = |days| {
            QueryRequest::Timeline(QueryTimelineRequest {
                start_utc_ms: calendar.range.start,
                end_utc_ms: calendar.range.start + days * UTC_DAY_MS,
                detail: TimelineDetail::App,
                ms_per_pixel: MillisecondsPerPixel(
                    std::num::NonZeroU64::new(BENCH_PIXEL_MS).expect("positive pixel duration"),
                ),
            })
        };
        let queries = [
            QueryRequest::Day(QueryDayRequest { local_date }),
            timeline(1),
            timeline(WEEK_DAYS),
            QueryRequest::PendingAway(QueryPendingAwayRequest { local_date }),
        ];
        snafu::ensure!(self.runs > 0, RunsSnafu);
        let mut workloads = Vec::new();
        for query in queries {
            let name = match &query {
                QueryRequest::Annotations(_)
                | QueryRequest::Range(_)
                | QueryRequest::Unclassified(_)
                | QueryRequest::Facts(_)
                | QueryRequest::SegmentDetail(_)
                | QueryRequest::EntityDetail(_) => {
                    unreachable!("benchmark workloads use derived queries")
                }
                QueryRequest::Day(_) => "pipeline.day",
                QueryRequest::PendingAway(_) => "pipeline.pending_away",
                QueryRequest::Timeline(query)
                    if query.end_utc_ms - query.start_utc_ms == UTC_DAY_MS =>
                {
                    "pipeline.timeline.day"
                }
                QueryRequest::Timeline(_) => "pipeline.timeline.week",
            };
            workloads.push(PipelineWorkload {
                name,
                requests: vec![query],
            });
        }
        let mut days = Vec::new();
        let mut date = local_date;
        for _ in 0..WEEK_DAYS {
            days.push(QueryRequest::Day(QueryDayRequest { local_date: date }));
            date = date
                .tomorrow()
                .map_err(quartz_data::query::RunQueryError::from)
                .context(QuerySnafu)?;
        }
        workloads.push(PipelineWorkload {
            name: "pipeline.week.fold",
            requests: days,
        });
        for workload in workloads {
            reader = self.measure_workload(reader, workload, rules.clone(), idle, output)?;
        }
        let extent = reader
            .extent()
            .context(ReadSnafu)?
            .ok_or(BenchQueryError::Empty)?;
        let last_capture_date = jiff::Timestamp::from_millisecond(extent.to_utc_ms - 1)
            .map_err(quartz_data::query::RunQueryError::from)
            .context(QuerySnafu)?
            .to_zoned_datetime(zone.clone())
            .date();
        let document_date = date
            .yesterday()
            .map_err(quartz_data::query::RunQueryError::from)
            .context(QuerySnafu)?
            .min(last_capture_date);
        let prepared = self.document_workload(reader, document_date, rules.clone(), output)?;
        reader = prepared.reader;
        self.measure_workload(
            reader,
            PipelineWorkload {
                name: "pipeline.entity.document",
                requests: vec![quartz_data::query::QueryRequest::EntityDetail(
                    prepared.request,
                )],
            },
            rules,
            idle,
            output,
        )
    }
    fn measure_range(
        &self,
        mut reader: ReadOnlyStore,
        start_date: quartz_schema::topic::LocalDate,
        rules: std::sync::Arc<quartz_domain::rules::registry::RuleSnapshot>,
        idle: memory::PrivateBytes,
        output: &mut impl Write,
    ) -> Result<ReadOnlyStore, BenchQueryError> {
        for scenario in RangeScenario::ALL {
            if self
                .range_scenario
                .is_some_and(|selected| selected != scenario)
            {
                continue;
            }
            let end_date = start_date
                .checked_add(jiff::Span::new().days(scenario.days()))
                .map_err(quartz_data::query::RunQueryError::from)
                .context(QuerySnafu)?;
            reader = self.measure_workload(
                reader,
                PipelineWorkload {
                    name: scenario.name(),
                    requests: vec![quartz_data::query::QueryRequest::Range(
                        quartz_schema::query::QueryRangeRequest {
                            start_date,
                            end_date,
                            bucket: scenario.bucket(),
                            dimensions: scenario.dimensions(),
                        },
                    )],
                },
                rules.clone(),
                idle,
                output,
            )?;
        }
        Ok(reader)
    }
    fn measure_unclassified(
        &self,
        mut reader: ReadOnlyStore,
        start_date: quartz_schema::topic::LocalDate,
        rules: std::sync::Arc<quartz_domain::rules::registry::RuleSnapshot>,
        idle: memory::PrivateBytes,
        output: &mut impl Write,
    ) -> Result<ReadOnlyStore, BenchQueryError> {
        use quartz_schema::query::{QueryUnclassifiedRequest, UnclassifiedGroupBy};
        struct Grouping {
            value: UnclassifiedGroupBy,
            day: &'static str,
            day_search: &'static str,
            week: &'static str,
            week_search: &'static str,
        }
        for grouping in [
            Grouping {
                value: UnclassifiedGroupBy::App,
                day: "pipeline.unclassified.app.day",
                day_search: "pipeline.unclassified.app.day.search",
                week: "pipeline.unclassified.app.week",
                week_search: "pipeline.unclassified.app.week.search",
            },
            Grouping {
                value: UnclassifiedGroupBy::Document,
                day: "pipeline.unclassified.document.day",
                day_search: "pipeline.unclassified.document.day.search",
                week: "pipeline.unclassified.document.week",
                week_search: "pipeline.unclassified.document.week.search",
            },
        ] {
            for days in [1, WEEK_DAYS] {
                let mut end_date = start_date;
                for _ in 0..days {
                    end_date = end_date
                        .tomorrow()
                        .map_err(quartz_data::query::RunQueryError::from)
                        .context(QuerySnafu)?;
                }
                // The mapped browser remains unclassified and has visible documents.
                for search in [None, Some(String::from("edge"))] {
                    let name = if days == WEEK_DAYS {
                        if search.is_some() {
                            grouping.week_search
                        } else {
                            grouping.week
                        }
                    } else if search.is_some() {
                        grouping.day_search
                    } else {
                        grouping.day
                    };
                    reader = self.measure_workload(
                        reader,
                        PipelineWorkload {
                            name,
                            requests: vec![quartz_data::query::QueryRequest::Unclassified(
                                QueryUnclassifiedRequest {
                                    start_date,
                                    end_date,
                                    group_by: grouping.value,
                                    search,
                                },
                            )],
                        },
                        rules.clone(),
                        idle,
                        output,
                    )?;
                }
            }
        }
        Ok(reader)
    }
    fn measure_workload(
        &self,
        mut reader: ReadOnlyStore,
        workload: PipelineWorkload,
        rules: std::sync::Arc<quartz_domain::rules::registry::RuleSnapshot>,
        idle: memory::PrivateBytes,
        output: &mut impl Write,
    ) -> Result<ReadOnlyStore, BenchQueryError> {
        use quartz_data::query::QueryJob;
        let name = workload.name;
        let mut samples = Vec::new();
        let mut encoded_bytes = 0;
        let mut stages = StageSamples::default();
        let mut memory = memory::MemoryPeaks::new(idle);
        if self.scope == BenchQueryScope::Range {
            // Observe retained pipeline state after every bounded turn in a separate untimed scan.
            memory = memory::MemoryPeaks::new(memory::PrivateBytes::sample()?);
            memory.write_baseline(name, output).context(OutputSnafu)?;
            for request in &workload.requests {
                let mut slot = Some(reader);
                let mut job = QueryJob::start(
                    quartz_core::contracts::QUERY_LIMITS,
                    &mut slot,
                    request.clone(),
                    rules.clone(),
                    read_first_weekday,
                )
                .context(QuerySnafu)?;
                memory.observe(memory::PrivateBytes::sample()?);
                loop {
                    let response = job.advance().context(QuerySnafu)?;
                    memory.observe(memory::PrivateBytes::sample()?);
                    if let Some(response) = response {
                        let encoded = serde_json::to_vec(&response)
                            .map_err(quartz_data::query::RunQueryError::from)
                            .context(QuerySnafu)?;
                        memory.observe(memory::PrivateBytes::sample()?);
                        hint::black_box(encoded);
                        break;
                    }
                }
                reader = job.finish().context(QuerySnafu)?;
                memory.observe(memory::PrivateBytes::sample()?);
            }
        }
        let hash_enabled = std::env::var_os("QUARTZ_RANGE_BENCH_HASH").is_some();
        let mut last_pages: Vec<Vec<u8>> = Vec::new();
        for _ in 0..self.runs {
            last_pages.clear();
            memory.observe(memory::PrivateBytes::sample()?);
            let started = Instant::now();
            let mut combined = quartz_data::query::timing::QueryTimings::default();
            encoded_bytes = 0;
            for query in &workload.requests {
                let mut snapshot_reader = Some(reader);
                let prepare_started = Instant::now();
                let job = QueryJob::start(
                    quartz_core::contracts::QUERY_LIMITS,
                    &mut snapshot_reader,
                    query.clone(),
                    rules.clone(),
                    read_first_weekday,
                )
                .context(QuerySnafu)?;
                let prepare = prepare_started.elapsed();
                let mut completed = job.run_measured().context(QuerySnafu)?;
                completed.timings.read += prepare;
                let encode = Instant::now();
                let bytes = serde_json::to_vec(&completed.response)
                    .map_err(quartz_data::query::RunQueryError::from)
                    .context(QuerySnafu)?;
                encoded_bytes += bytes.len();
                if hash_enabled {
                    last_pages.push(bytes);
                }
                completed.timings.page_encode += encode.elapsed();
                hint::black_box(&completed.response);
                combined.accumulate(completed.timings);
                reader = completed.reader;
            }
            samples.push(started.elapsed());
            stages.push(combined);
            memory.observe(memory::PrivateBytes::sample()?);
        }
        samples.sort_unstable();
        let percentile = |percent: usize| {
            samples[(samples.len() * percent).div_ceil(PERCENTILE_BASE) - 1].as_secs_f64()
                * MILLISECONDS_PER_SECOND
        };
        writeln!(
            output,
            "{name} first_page_bytes={encoded_bytes} p50_ms={:.3} p95_ms={:.3} max_ms={:.3}",
            percentile(MEDIAN_PERCENT),
            percentile(TAIL_PERCENT),
            samples[samples.len() - 1].as_secs_f64() * MILLISECONDS_PER_SECOND
        )
        .context(OutputSnafu)?;
        if hash_enabled {
            use sha2::Digest as _;
            let mut digest = sha2::Sha256::new();
            for page in &last_pages {
                digest.update(page);
            }
            let hex: String = digest
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            writeln!(output, "{name} response_sha256={hex}").context(OutputSnafu)?;
        }
        stages.write(name, output).context(OutputSnafu)?;
        memory.write(name, output).context(OutputSnafu)?;
        Ok(reader)
    }
    fn document_workload(
        &self,
        reader: ReadOnlyStore,
        local_date: quartz_schema::topic::LocalDate,
        rules: std::sync::Arc<quartz_domain::rules::registry::RuleSnapshot>,
        output: &mut impl Write,
    ) -> Result<DocumentWorkload, BenchQueryError> {
        use quartz_data::query::{QueryJob, QueryRequest, QueryResponse};
        use quartz_schema::query::{DetailEntity, QueryDayRequest, QueryEntityDetailRequest};
        let mut slot = Some(reader);
        let completed = QueryJob::start(
            quartz_core::contracts::QUERY_LIMITS,
            &mut slot,
            QueryRequest::Day(QueryDayRequest { local_date }),
            rules.clone(),
            read_first_weekday,
        )
        .context(QuerySnafu)?
        .run_measured()
        .context(QuerySnafu)?;
        let reader = completed.reader;
        let QueryResponse::Day(day) = completed.response else {
            unreachable!("day workload")
        };
        let document = day
            .documents
            .into_iter()
            .next()
            .ok_or(BenchQueryError::MissingDocument)?;
        let request = QueryEntityDetailRequest {
            entity: DetailEntity::Document {
                document_ref: document.document_ref,
            },
            reference_range: day.reference_range,
            local_date,
        };
        let mut slot = Some(reader);
        let completed = QueryJob::start(
            quartz_core::contracts::QUERY_LIMITS,
            &mut slot,
            QueryRequest::EntityDetail(request.clone()),
            rules,
            read_first_weekday,
        )
        .context(QuerySnafu)?
        .run_measured()
        .context(QuerySnafu)?;
        let QueryResponse::EntityDetail(detail) = completed.response else {
            unreachable!("document workload")
        };
        let active_ms: i64 = detail.daily.iter().map(|day| day.active_ms).sum();
        writeln!(output, "document workload: busiest document on local_date={local_date} day_active_ms={} seven_day_active_ms={active_ms}", document.active_ms).context(OutputSnafu)?;
        Ok(DocumentWorkload {
            reader: completed.reader,
            request,
        })
    }
}
#[derive(Debug)]
struct DocumentWorkload {
    reader: ReadOnlyStore,
    request: quartz_schema::query::QueryEntityDetailRequest,
}
/// One measured request, or the historical seven-query day comparison.
#[derive(Debug)]
struct PipelineWorkload {
    name: &'static str,
    requests: Vec<quartz_data::query::QueryRequest>,
}
#[derive(Debug, Default)]
struct StageSamples {
    read: Vec<std::time::Duration>,
    slice: Vec<std::time::Duration>,
    classify: Vec<std::time::Duration>,
    aggregate: Vec<std::time::Duration>,
    page_encode: Vec<std::time::Duration>,
}
impl StageSamples {
    fn push(&mut self, timings: quartz_data::query::timing::QueryTimings) {
        self.read.push(timings.read);
        self.slice.push(timings.slice);
        self.classify.push(timings.classify);
        self.aggregate.push(timings.aggregate);
        self.page_encode.push(timings.page_encode);
    }
    fn write(&self, name: &str, output: &mut impl Write) -> io::Result<()> {
        self.write_stage(name, "read", &self.read, output)?;
        self.write_stage(name, "slice", &self.slice, output)?;
        self.write_stage(name, "classification", &self.classify, output)?;
        self.write_stage(name, "aggregate_merge", &self.aggregate, output)?;
        self.write_stage(name, "paging_encode", &self.page_encode, output)
    }
    fn write_stage(
        &self,
        name: &str,
        stage: &str,
        samples: &[std::time::Duration],
        output: &mut impl Write,
    ) -> io::Result<()> {
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        let percentile = |percent: usize| {
            sorted[(sorted.len() * percent).div_ceil(PERCENTILE_BASE) - 1].as_secs_f64()
                * MILLISECONDS_PER_SECOND
        };
        writeln!(
            output,
            "{name}.{stage} p50_ms={:.3} p95_ms={:.3} max_ms={:.3}",
            percentile(MEDIAN_PERCENT),
            percentile(TAIL_PERCENT),
            sorted[sorted.len() - 1].as_secs_f64() * MILLISECONDS_PER_SECOND
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate_data::{GenerateData, Profile};
    use quartz_data::DataDirectory;
    /// Runs the release range benchmark without starting the core or any UI process.
    #[cfg(windows)]
    #[test]
    #[ignore = "requires QUARTZ_RANGE_BENCH_DB pointing to a simulation database"]
    fn range_benchmark_from_simulation() {
        let path = std::env::var_os("QUARTZ_RANGE_BENCH_DB").expect("simulation database path");
        let path = SimulationPath::offline(Path::new(&path)).expect("independent simulation");
        let temporary = tempfile::Builder::new()
            .prefix("quartz-range-bench-")
            .tempdir()
            .expect("isolated benchmark directory");
        let directory = DataDirectory::new(temporary.path());
        let workload = match std::env::var("QUARTZ_RANGE_BENCH_WORKLOAD")
            .as_deref()
            .unwrap_or("with_website_rules")
        {
            "without_website_rules" => ClassificationWorkload::WithoutWebsiteRules,
            "with_website_rules" => ClassificationWorkload::WithWebsiteRules,
            _ => panic!(
                "QUARTZ_RANGE_BENCH_WORKLOAD must be without_website_rules or with_website_rules"
            ),
        };
        BenchQuery::prepare_workload(path.as_path(), &directory, workload)
            .expect("prepared benchmark workload");
        let selected =
            std::env::var("QUARTZ_RANGE_BENCH_SCENARIO").expect("one scenario per process");
        let scenario = RangeScenario::ALL
            .into_iter()
            .find(|scenario| scenario.name() == selected)
            .expect("known range scenario");
        let runs = std::env::var("QUARTZ_RANGE_BENCH_RUNS")
            .map(|value| {
                value
                    .parse::<u32>()
                    .expect("QUARTZ_RANGE_BENCH_RUNS must be a positive integer")
            })
            .unwrap_or_else(|_| scenario.runs());
        assert!(runs > 0, "QUARTZ_RANGE_BENCH_RUNS must be positive");
        println!(
            "scenario={} runs={runs}; in-query peak scan before latency samples",
            scenario.name()
        );
        let mut benchmark =
            BenchQuery::new(path.as_path(), runs).with_scope(BenchQueryScope::Range);
        benchmark.range_scenario = Some(scenario);
        benchmark
            .measure_classification_workload(
                ReadOnlyStore::open_facts(&directory.database()).expect("prepared reader"),
                workload,
                &mut io::stdout().lock(),
            )
            .expect("range benchmark");
    }
    #[test]
    fn benchmarks_tiny_capture_database() {
        let temporary = tempfile::tempdir().expect("temporary directory");
        let empty = temporary.path().join("empty.db");
        std::fs::File::create(&empty).expect("reserve empty simulation");
        quartz_data::store::Store::create_simulation(&empty)
            .expect("empty simulation")
            .finish_simulation();
        assert!(matches!(
            BenchQuery::prepare_workload(
                &empty,
                &DataDirectory::new(temporary.path().join("empty-workload")),
                ClassificationWorkload::WithWebsiteRules
            ),
            Err(BenchQueryError::EmptyWebWorkload)
        ));
        let path = temporary.path().join("tiny.db");
        GenerateData::new(&path, Profile::Light, 1, 1)
            .generate(
                &DataDirectory::new(temporary.path().join("production")),
                &mut Vec::new(),
            )
            .expect("generate");
        let original = std::fs::read(&path).expect("original bytes");
        assert!(
            matches!(
                BenchQuery::new(&path, 2)
                    .with_input(BenchQueryInput::Prepared)
                    .with_scope(BenchQueryScope::Pipeline)
                    .run_validated(
                        &SimulationPath::validate(
                            &path,
                            &DataDirectory::new(temporary.path().join("production"))
                        )
                        .expect("simulation path")
                    ),
                Err(BenchQueryError::MissingClassification)
            ),
            "prepared inputs must include builtin classification rules"
        );
        let mut copies = Vec::new();
        for workload in ClassificationWorkload::ALL {
            let directory = DataDirectory::new(temporary.path().join(workload.label()));
            BenchQuery::prepare_workload(&path, &directory, workload).expect("comparison workload");
            copies.push((workload, directory));
        }
        let mut comparison_output = Vec::new();
        let mut fingerprints = Vec::new();
        let mut classifications = Vec::new();
        for (workload, directory) in copies {
            let mut reader =
                ReadOnlyStore::open_facts(&directory.database()).expect("comparison reader");
            let extent = reader.extent().expect("extent").expect("facts");
            let web = reader.simulation_web_rows().expect("linked web workload");
            assert!(!web.is_empty());
            fingerprints.push((
                reader.row_counts().expect("counts"),
                serde_json::to_vec(
                    &reader
                        .dump_range(extent.from_utc_ms, extent.to_utc_ms)
                        .expect("facts"),
                )
                .expect("fact bytes"),
                web,
            ));
            let registry = quartz_domain::rules::registry::RuleRegistry::from_state(
                reader.rule_sets().load().expect("rules"),
            )
            .expect("registry");
            let mut slot = Some(reader);
            let completed = quartz_data::query::QueryJob::start(
                quartz_core::contracts::QUERY_LIMITS,
                &mut slot,
                quartz_data::query::QueryRequest::Timeline(
                    quartz_schema::query::QueryTimelineRequest {
                        start_utc_ms: extent.from_utc_ms,
                        end_utc_ms: extent.to_utc_ms,
                        detail: quartz_schema::query::TimelineDetail::Raw,
                        ms_per_pixel: quartz_schema::query::MillisecondsPerPixel(
                            std::num::NonZeroU64::MIN,
                        ),
                    },
                ),
                registry.snapshots().load(),
                read_first_weekday,
            )
            .expect("comparison query")
            .run_measured()
            .expect("comparison result");
            let quartz_data::query::QueryResponse::Timeline(response) = completed.response else {
                panic!("timeline")
            };
            let active = |segment: &&quartz_schema::query::TimelineSegment| {
                matches!(
                    segment.activity,
                    quartz_schema::query::Activity::Active
                        | quartz_schema::query::Activity::ActiveOverride { .. }
                )
            };
            let total = response
                .segments
                .iter()
                .filter(active)
                .map(|segment| segment.duration_ms)
                .sum::<i64>();
            let unclassified = response
                .segments
                .iter()
                .filter(active)
                .filter(|segment| {
                    segment.category == quartz_schema::query::CategoryRef::Unclassified
                })
                .map(|segment| segment.duration_ms)
                .sum::<i64>();
            classifications.push((total, unclassified));
            BenchQuery::new(&path, 1)
                .with_scope(BenchQueryScope::Pipeline)
                .measure_classification_workload(completed.reader, workload, &mut comparison_output)
                .expect("comparison timings");
        }
        assert_eq!(
            fingerprints[0], fingerprints[1],
            "both workloads read identical capture and web facts"
        );
        assert_eq!(classifications[0].0, classifications[1].0);
        assert!(
            classifications[1].1 < classifications[0].1,
            "website rules classify browser time"
        );
        let comparison_output = String::from_utf8(comparison_output).expect("comparison output");
        for name in [
            "workload=without_website_rules",
            "workload=with_website_rules",
            "web_rows=250",
            "web_workload=linked",
            ".read p50_ms=",
            ".slice p50_ms=",
            ".classification p50_ms=",
            ".aggregate_merge p50_ms=",
            ".paging_encode p50_ms=",
            ".memory ",
        ] {
            assert!(comparison_output.contains(name), "missing {name}");
        }
        let isolated = DataDirectory::new(temporary.path().join("benchmark"));
        std::fs::create_dir(isolated.as_path()).expect("benchmark directory");
        ReadOnlyStore::open(&path)
            .expect("source database")
            .copy_simulation(&isolated.database())
            .expect("copy source");
        let mut store = quartz_data::store::Store::open(&isolated).expect("copied store");
        store.seed_categories().expect("builtin categories");
        let shell = quartz_data::rules::registry::RegistryShell::open(
            &mut store,
            quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("builtin data");
        store
            .update_ui_settings(quartz_data::store::SettingsPatch {
                first_day_of_week: Some(quartz_schema::settings::FirstDayOfWeekSetting::Monday),
                ..Default::default()
            })
            .expect("deterministic benchmark fixture week boundary");
        store
            .use_classification_workload()
            .expect("representative application names");
        let mut reader = ReadOnlyStore::open(&isolated.database()).expect("read-only database");
        let extent = reader.extent().expect("extent").expect("capture extent");
        let mut output = Vec::new();
        BenchQuery::new(&path, 2)
            .measure(reader, &mut output)
            .expect("benchmark");
        BenchQuery::new(&path, 2)
            .with_scope(BenchQueryScope::Unclassified)
            .measure(
                ReadOnlyStore::open(&isolated.database()).expect("unclassified reader"),
                &mut output,
            )
            .expect("unclassified benchmark");
        BenchQuery::new(&path, 2)
            .with_scope(BenchQueryScope::Range)
            .measure(
                ReadOnlyStore::open(&isolated.database()).expect("range reader"),
                &mut output,
            )
            .expect("range benchmark");
        let mut reader = store.take_query_reader();
        let request = quartz_data::query::QueryRequest::Timeline(
            quartz_schema::query::QueryTimelineRequest {
                start_utc_ms: extent.from_utc_ms,
                end_utc_ms: extent.to_utc_ms,
                detail: quartz_schema::query::TimelineDetail::App,
                ms_per_pixel: quartz_schema::query::MillisecondsPerPixel(std::num::NonZeroU64::MIN),
            },
        );
        let completed = quartz_data::query::QueryJob::start(
            quartz_core::contracts::QUERY_LIMITS,
            &mut reader,
            request,
            shell.snapshots().load(),
            read_first_weekday,
        )
        .expect("mapped query")
        .run_measured()
        .expect("mapped result");
        let quartz_data::query::QueryResponse::Timeline(response) = completed.response else {
            panic!("timeline");
        };
        assert!(
            response.segments.iter().any(|segment| matches!(
                segment.category_source,
                quartz_schema::query::CategorySource::Rule { .. }
            )),
            "mapped workload must execute matching rules"
        );
        assert_eq!(
            std::fs::read(&path).expect("source bytes"),
            original,
            "benchmark preparation preserves its source"
        );
        assert!(
            matches!(
                store.use_classification_workload(),
                Err(
                    quartz_data::store::PrepareClassificationWorkloadError::MissingApplication { .. }
                )
            ),
            "missing simulation identities are explicit errors"
        );
        let output = String::from_utf8(output).expect("UTF-8 output");
        for name in [
            "day from_utc_ms=",
            "week from_utc_ms=",
            "year from_utc_ms=",
            "p50_ms=",
            "p95_ms=",
            "max_ms=",
            ".read p50_ms=",
            ".slice p50_ms=",
            ".classification p50_ms=",
            ".aggregate_merge p50_ms=",
            ".paging_encode p50_ms=",
            ".memory ",
            "pipeline.range.365.day.all first_page_bytes=",
            "pipeline.range.7.week.category first_page_bytes=",
            "pipeline.unclassified.app.day first_page_bytes=",
            "pipeline.unclassified.app.week.search first_page_bytes=",
            "pipeline.unclassified.document.day.search first_page_bytes=",
            "pipeline.unclassified.document.week first_page_bytes=",
        ] {
            assert!(output.contains(name), "missing {name}: {output}");
        }
    }
}
