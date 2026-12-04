//! Adjudication projection over the shared segment-detail query semantics.
use super::{QueryJob, QueryRequest, QueryResponse, RunQueryError};
use crate::store::Store;
use quartz_domain::{facts::FactId, rules::registry::RuleSnapshot};
use quartz_schema::{self as wire, selfreg::FocusEvidence};
use std::sync::Arc;

/// Adds classified fields using the same bounded projection as segment detail.
/// The database loop must keep servicing this read without committing intervening writes.
pub fn complete(
    limits: super::QueryLimits,
    store: &mut Store,
    rules: Arc<RuleSnapshot>,
    evidence: &mut FocusEvidence,
    bounds: Option<(i64, i64)>,
    first: FactId,
    last: FactId,
) -> Result<(), RunQueryError> {
    let Some((start, end)) = bounds else {
        return Ok(());
    };
    if end.saturating_sub(start) > wire::query::SEGMENT_DETAIL_MAX_SPAN_MS {
        evidence.incomplete = true;
        return Ok(());
    }
    let mut reader = store.take_query_reader();
    let start = QueryJob::start(
        limits,
        &mut reader,
        QueryRequest::SegmentDetail(wire::query::QuerySegmentDetailRequest {
            start_utc_ms: start,
            end_utc_ms: end,
            app: None,
            window_instance: None,
        }),
        rules,
        || Ok(wire::state::Weekday::Monday),
    );
    let mut job = match start {
        Ok(job) => job,
        Err(error) => {
            if let Some(reader) = reader {
                store.return_query_reader(reader);
                return Err(error);
            }
            return Err(error.recover_reader(store));
        }
    };
    let result = loop {
        match job.advance() {
            Ok(Some(response)) => break Ok(response),
            Ok(None) => {}
            Err(error) => break Err(error),
        }
    };
    match job.finish() {
        Ok(reader) => store.return_query_reader(reader),
        Err(error) => return Err(error.recover_reader(store)),
    }
    let QueryResponse::SegmentDetail(details) = result? else {
        return Err(RunQueryError::AdvanceQueryError);
    };
    project(evidence, &details, first, last);
    Ok(())
}

fn project(
    evidence: &mut FocusEvidence,
    details: &wire::query::QuerySegmentDetailResponse,
    first: FactId,
    last: FactId,
) {
    evidence.incomplete |= details.truncated;
    if !evidence.incomplete
        && let Some(seed) = details
            .evidence
            .iter()
            .filter(|e| e.fact_id >= first && e.fact_id <= last)
            .max_by_key(|e| e.end_utc_ms)
        && let Some(interval) = details
            .intervals
            .iter()
            .find(|row| row.start_utc_ms < seed.end_utc_ms && row.end_utc_ms > seed.start_utc_ms)
    {
        evidence.application_identity =
            interval.app.as_ref().and(seed.application_identity.clone());
        evidence.title = evidence
            .application_identity
            .as_ref()
            .and(interval.title.clone());
        evidence.document = evidence.application_identity.as_ref().and(
            interval
                .extraction
                .as_ref()
                .and_then(|e| e.document.clone()),
        );
        evidence.category = match &interval.category {
            wire::query::CategoryRef::Classified { category } => category.uuid.0.parse().ok(),
            wire::query::CategoryRef::Unclassified => None,
        };
        evidence.application = interval.app.as_ref().map(|app| app.display_name.clone());
        evidence.domain = seed.domain.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        query::calendar::{DayCalendar, DayStartOffset},
        store::{
            query::test_support::{FIXTURE_DATE, QueryFixture, WebIntervalEnd},
            selfreg::read::SelfregRead,
        },
    };
    use quartz_domain::selfreg::signal::SignalSource;

    #[test]
    fn selfreg_adjudication_matches_raw_facts_and_segment_detail() {
        for hidden in [false, true] {
            let mut fixture = QueryFixture::new(4);
            fixture.insert_web_interval(
                1,
                3,
                2000,
                WebIntervalEnd::Closed(3000),
                Some("example.org"),
            );
            if hidden {
                fixture.hide_titles();
            }
            let pending = wire::selfreg::FocusPendingSuspect {
                summary: None,
                target: wire::selfreg::FocusSuspectRefView {
                    object: "00000000-0000-4000-8000-000000000001"
                        .parse()
                        .expect("object"),
                    generation: wire::selfreg::ChainGeneration(0),
                    event_id: wire::selfreg::SelfregEventId(7),
                },
                evidence: wire::selfreg::SelfregEvidenceView::Facts {
                    fact_kind: wire::selfreg::SelfregFactKind::Foreground,
                    first: FactId(2),
                    last: FactId(3),
                },
                at: fixture.start,
            };
            let day = DayCalendar::range_in_zone(
                FIXTURE_DATE.parse().expect("date"),
                DayStartOffset::MIDNIGHT,
                jiff::tz::TimeZone::try_system().expect("zone"),
            )
            .expect("day");
            let (mut evidence, bounds) = fixture
                .store
                .read_selfreg(|read: &mut SelfregRead<'_>| {
                    read.adjudication_evidence(&pending, &SignalSource::Monitor, day)
                        .map_err(|_| {
                            quartz_protocol::ProtocolError::new(
                                quartz_protocol::ErrorKind::Internal,
                            )
                        })
                })
                .expect("totals");
            assert_eq!(evidence.duration_ms, 2000);
            assert!(!evidence.deleted);
            assert!(!evidence.incomplete);
            let rules = fixture.rules();
            complete(
                crate::store::test_support::QUERY_LIMITS,
                &mut fixture.store,
                rules,
                &mut evidence,
                bounds,
                FactId(2),
                FactId(3),
            )
            .expect("projection");
            assert!(!evidence.incomplete);
            assert_eq!(evidence.application.as_deref(), Some("Application 3"));
            assert_eq!(
                evidence.application_identity.as_deref(),
                Some("exe:c:/fixture/app-3.exe")
            );
            assert_eq!(evidence.title.is_some(), !hidden);
            assert_eq!(evidence.domain.as_deref(), Some("example.org"));

            let QueryResponse::Facts(facts) = fixture
                .run(QueryRequest::Facts(wire::query::QueryFactsRequest {
                    local_date: FIXTURE_DATE.parse().expect("date"),
                    after: None,
                    limit: Some(2000),
                }))
                .expect("facts")
            else {
                panic!("facts response");
            };
            let spans: Vec<_> = facts
                .facts
                .iter()
                .filter(|fact| (2..=3).contains(&fact.id.0))
                .filter_map(|fact| {
                    fact.endpoint()
                        .filter(|end| *end > fact.start_utc_ms)
                        .map(|end| (fact.start_utc_ms, end))
                })
                .collect();
            assert_eq!(
                evidence.duration_ms,
                spans
                    .iter()
                    .map(|(start, end)| u64::try_from(end - start).expect("duration"))
                    .sum::<u64>()
            );
            assert_eq!(
                bounds,
                Some((
                    spans.iter().map(|s| s.0).min().expect("start"),
                    spans.iter().map(|s| s.1).max().expect("end")
                ))
            );
        }
    }
    #[test]
    fn selfreg_adjudication_keeps_truncated_and_oversized_evidence_without_rule_fields() {
        let mut fixture = QueryFixture::new(130);
        let mut evidence = FocusEvidence {
            title: None,
            document: None,
            application_identity: None,
            category: None,
            application: None,
            domain: None,
            duration_ms: 130_000,
            source: wire::selfreg::FocusEvidenceSource::Monitor,
            deleted: false,
            incomplete: false,
        };
        let rules = fixture.rules();
        let bounds = Some((fixture.start, fixture.start + 130_000));
        complete(
            crate::store::test_support::QUERY_LIMITS,
            &mut fixture.store,
            rules.clone(),
            &mut evidence,
            bounds,
            FactId(1),
            FactId(130),
        )
        .expect("truncated details");
        assert!(evidence.incomplete);
        assert_eq!(evidence.duration_ms, 130_000);
        assert!(evidence.application_identity.is_none() && evidence.application.is_none());
        evidence.incomplete = false;
        complete(
            crate::store::test_support::QUERY_LIMITS,
            &mut fixture.store,
            rules,
            &mut evidence,
            Some((0, wire::query::SEGMENT_DETAIL_MAX_SPAN_MS + 1)),
            FactId(1),
            FactId(130),
        )
        .expect("oversized evidence");
        assert!(evidence.incomplete);
        assert!(evidence.application_identity.is_none());
    }
}
