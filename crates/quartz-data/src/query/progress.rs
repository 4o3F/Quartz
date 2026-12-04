//! Throttled, lossy progress reporting for multi-day query jobs.

/// Query completion counts and an optional bounded partial result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub id: u64,
    pub done: u32,
    pub total: u32,
    pub unclassified: Option<Box<quartz_schema::query::QueryUnclassifiedResponse>>,
}
#[cfg(any(test, feature = "test-support"))]
use std::sync::Arc;
use std::{
    fmt,
    time::{Duration, Instant},
};

/// Minimum job runtime before the first progress frame is emitted.
pub const PROGRESS_FIRST_DELAY: Duration = Duration::from_millis(250);
/// Minimum spacing between consecutive progress frames for one query job.
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

pub trait ProgressReporter: Send + Sync {
    fn report(&self, progress: Progress);
}

enum ProgressClock {
    System {
        started_at: Instant,
    },
    #[cfg(any(test, feature = "test-support"))]
    Injected(Arc<dyn Fn() -> Duration + Send + Sync>),
}

impl ProgressClock {
    fn elapsed(&self) -> Duration {
        match self {
            Self::System { started_at } => started_at.elapsed(),
            #[cfg(any(test, feature = "test-support"))]
            Self::Injected(now) => now(),
        }
    }

    fn reset(&mut self) {
        match self {
            Self::System { started_at } => *started_at = Instant::now(),
            #[cfg(any(test, feature = "test-support"))]
            Self::Injected(_) => {}
        }
    }
}

struct ActiveProgress {
    id: u64,
    reporter: Box<dyn ProgressReporter>,
    clock: ProgressClock,
    first_delay: Duration,
    interval: Duration,
    last_emitted: Option<Duration>,
    last_done: Option<u32>,
}

/// Optional per-request sink threaded from IPC admission into a query job.
/// Jobs without a sink (CLI connections, background summaries, tests) do nothing.
#[derive(Default)]
pub struct ProgressSink {
    active: Option<ActiveProgress>,
}

impl ProgressSink {
    /// Creates a no-op sink that never emits progress frames.
    pub fn disabled() -> Self {
        Self { active: None }
    }

    /// Creates a throttled sink targeting the supplied reporter.
    pub fn new(id: u64, reporter: impl ProgressReporter + 'static) -> Self {
        Self {
            active: Some(ActiveProgress {
                id,
                reporter: Box::new(reporter),
                clock: ProgressClock::System {
                    started_at: Instant::now(),
                },
                first_delay: PROGRESS_FIRST_DELAY,
                interval: PROGRESS_INTERVAL,
                last_emitted: None,
                last_done: None,
            }),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_clock(
        id: u64,
        reporter: impl ProgressReporter + 'static,
        clock: Arc<dyn Fn() -> Duration + Send + Sync>,
        first_delay: Duration,
        interval: Duration,
    ) -> Self {
        Self {
            active: Some(ActiveProgress {
                id,
                reporter: Box::new(reporter),
                clock: ProgressClock::Injected(clock),
                first_delay,
                interval,
                last_emitted: None,
                last_done: None,
            }),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_callback(
        id: u64,
        callback: Arc<dyn Fn(Progress) + Send + Sync>,
        clock: Arc<dyn Fn() -> Duration + Send + Sync>,
        first_delay: Duration,
        interval: Duration,
    ) -> Self {
        Self::with_clock(id, callback, clock, first_delay, interval)
    }

    /// Starts the runtime clock when the database thread begins executing the job.
    /// Starts execution timing after the request leaves the queue.
    pub fn mark_started(&mut self) {
        if let Some(active) = &mut self.active {
            active.clock.reset();
        }
    }

    /// Reports `(done, total)` logical days, emitting at most once per interval after first delay.
    pub(crate) fn report(&mut self, done: u32, total: u32) {
        self.report_with(done, total, || None);
    }

    /// Builds a partial page only when the throttled progress frame is due.
    pub(crate) fn report_with(
        &mut self,
        done: u32,
        total: u32,
        partial: impl FnOnce() -> Option<Box<quartz_schema::query::QueryUnclassifiedResponse>>,
    ) {
        let Some(active) = &mut self.active else {
            return;
        };
        if total == 0 {
            return;
        }
        let elapsed = active.clock.elapsed();
        match active.last_emitted {
            None => {
                if elapsed < active.first_delay {
                    return;
                }
            }
            Some(last) => {
                if elapsed.saturating_sub(last) < active.interval {
                    return;
                }
            }
        }
        let done = done.min(total);
        let done = match active.last_done {
            Some(previous) => done.max(previous),
            None => done,
        };
        active.last_emitted = Some(elapsed);
        active.last_done = Some(done);
        active.reporter.report(Progress {
            unclassified: partial(),
            id: active.id,
            done,
            total,
        });
    }
}

impl fmt::Debug for ProgressSink {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.active {
            Some(active) => formatter
                .debug_struct("ProgressSink")
                .field("id", &active.id)
                .field("last_done", &active.last_done)
                .finish_non_exhaustive(),
            None => formatter.write_str("ProgressSink::Disabled"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    };

    impl ProgressReporter for Arc<dyn Fn(Progress) + Send + Sync> {
        fn report(&self, progress: Progress) {
            self(progress);
        }
    }

    #[test]
    fn fast_single_day_query_emits_no_progress() {
        let mut fixture = crate::store::query::test_support::QueryFixture::new(4);
        let emitted = Arc::new(Mutex::new(Vec::new()));
        let sink = ProgressSink::with_callback(
            7,
            {
                let emitted = Arc::clone(&emitted);
                Arc::new(move |progress| {
                    emitted.lock().expect("emitted lock").push(progress);
                })
            },
            Arc::new(|| Duration::from_millis(10)),
            PROGRESS_FIRST_DELAY,
            PROGRESS_INTERVAL,
        );
        let mut reader = fixture.store.take_query_reader();
        let rules = fixture.rules();
        let mut job = crate::query::QueryJob::start(
            crate::store::test_support::QUERY_LIMITS,
            &mut reader,
            crate::query::QueryRequest::Range(quartz_schema::query::QueryRangeRequest {
                start_date: crate::store::query::test_support::FIXTURE_DATE
                    .parse()
                    .expect("start date"),
                end_date: "2025-01-03".parse().expect("end date"),
                bucket: quartz_schema::query::RangeBucket::Day,
                dimensions: vec![quartz_schema::query::RangeDimension::Category],
            }),
            rules,
            || Ok(quartz_schema::state::Weekday::Monday),
        )
        .expect("start single-day range")
        .with_progress(sink);
        let mut response = None;
        while response.is_none() {
            response = job.advance().expect("advance single-day query");
        }
        fixture
            .store
            .return_query_reader(job.finish().expect("finish query"));
        assert!(response.is_some());
        assert!(emitted.lock().expect("emitted lock").is_empty());
    }

    #[test]
    fn slow_multi_day_query_emits_monotonic_progress_throttled_by_clock() {
        let mut fixture = crate::store::query::test_support::QueryFixture::new(4);
        let emitted = Arc::new(Mutex::new(Vec::new()));
        let elapsed_ms = Arc::new(AtomicU64::new(0));
        let sink = ProgressSink::with_callback(
            11,
            {
                let emitted = Arc::clone(&emitted);
                Arc::new(move |progress| {
                    emitted.lock().expect("emitted lock").push(progress);
                })
            },
            {
                let elapsed_ms = Arc::clone(&elapsed_ms);
                Arc::new(move || {
                    let current = elapsed_ms.fetch_add(150, Ordering::Relaxed) + 150;
                    Duration::from_millis(current)
                })
            },
            PROGRESS_FIRST_DELAY,
            PROGRESS_INTERVAL,
        );
        let mut reader = fixture.store.take_query_reader();
        let rules = fixture.rules();
        let mut job = crate::query::QueryJob::start(
            crate::store::test_support::QUERY_LIMITS,
            &mut reader,
            crate::query::QueryRequest::Range(quartz_schema::query::QueryRangeRequest {
                start_date: "2025-01-02".parse().expect("start date"),
                end_date: "2025-01-08".parse().expect("end date"),
                bucket: quartz_schema::query::RangeBucket::Day,
                dimensions: vec![quartz_schema::query::RangeDimension::Category],
            }),
            rules,
            || Ok(quartz_schema::state::Weekday::Monday),
        )
        .expect("start multi-day range")
        .with_progress(sink);
        let mut response = None;
        while response.is_none() {
            response = job.advance().expect("advance multi-day query");
        }
        fixture
            .store
            .return_query_reader(job.finish().expect("finish query"));
        assert!(response.is_some());
        let updates = emitted.lock().expect("emitted lock");
        // Day boundaries occur at 150, 300 (emit 2/6), 450, 600 (emit 4/6), 750 ms.
        assert_eq!(
            updates.as_slice(),
            [
                Progress {
                    unclassified: None,
                    id: 11,
                    done: 2,
                    total: 6,
                },
                Progress {
                    unclassified: None,
                    id: 11,
                    done: 4,
                    total: 6,
                },
            ]
        );
    }
    #[test]
    fn unclassified_progress_streams_folded_rows_matching_final_response() {
        use crate::query::{QueryJob, QueryRequest, QueryResponse};
        let mut fixture = crate::store::query::test_support::QueryFixture::new(4);
        let emitted = Arc::new(Mutex::new(Vec::new()));
        let sink = ProgressSink::with_callback(
            12,
            {
                let emitted = Arc::clone(&emitted);
                Arc::new(move |progress| emitted.lock().expect("updates").push(progress))
            },
            Arc::new(|| Duration::from_secs(1)),
            Duration::ZERO,
            Duration::ZERO,
        );
        let mut reader = fixture.store.take_query_reader();
        let mut job = QueryJob::start(
            crate::store::test_support::QUERY_LIMITS,
            &mut reader,
            QueryRequest::Unclassified(quartz_schema::query::QueryUnclassifiedRequest {
                start_date: "2025-01-02".parse().expect("start"),
                end_date: "2025-01-08".parse().expect("end"),
                group_by: quartz_schema::query::UnclassifiedGroupBy::App,
                search: None,
            }),
            fixture.rules(),
            || Ok(quartz_schema::state::Weekday::Monday),
        )
        .expect("query")
        .with_progress(sink);
        let final_page = loop {
            if let Some(response) = job.advance().expect("advance") {
                let QueryResponse::Unclassified(page) = response else {
                    panic!("unclassified response");
                };
                break page;
            }
        };
        fixture
            .store
            .return_query_reader(job.finish().expect("finish"));
        let updates = emitted.lock().expect("updates");
        assert_eq!(updates.len(), 5);
        assert!(!final_page.items.is_empty());
        for (index, progress) in updates.iter().enumerate() {
            assert_eq!(progress.done, u32::try_from(index + 1).expect("day count"));
            assert_eq!(progress.total, 6);
            assert_eq!(progress.unclassified.as_deref(), Some(&final_page));
            let encoded = serde_json::to_vec(progress.unclassified.as_ref().expect("partial page"))
                .expect("bounded partial page");
            assert!(encoded.len() <= crate::store::test_support::QUERY_LIMITS.max_response_bytes);
        }
    }
}
