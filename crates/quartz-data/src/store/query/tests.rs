use super::*;
use crate::error::DataErrorKind;
use crate::query::{QueryJob, QueryRequest, QueryResponse, RunQueryError};
use quartz_domain::calendar::DayStartOffset;
use quartz_schema::query::Activity;
use test_support::{FIXTURE_DATE, QueryFixture};

fn collect_timeline(
    fixture: &mut QueryFixture,
    request: QueryRequest,
) -> Vec<quartz_schema::query::TimelineSegment> {
    let response = fixture.run(request).expect("timeline response");
    assert!(
        serde_json::to_vec(&response)
            .expect("encoded response")
            .len()
            <= crate::store::test_support::QUERY_LIMITS.max_document_reference_bytes
    );
    let QueryResponse::Timeline(page) = response else {
        panic!("timeline response")
    };
    assert!(page.reference_range.is_some());
    page.segments
}
fn unpaged_timeline(
    fixture: &mut QueryFixture,
    request: &QueryRequest,
) -> Vec<quartz_schema::query::TimelineSegment> {
    let QueryRequest::Timeline(request) = request else {
        panic!("timeline request")
    };
    let range = QueryRange {
        start: request.start_utc_ms,
        end: request.end_utc_ms,
    };
    let mut snapshot = fixture
        .store
        .take_query_reader()
        .expect("reader")
        .snapshot();
    snapshot.begin().expect("begin unpaged snapshot");
    let mut pipeline = crate::query::pipeline::Pipeline::new(
        range,
        crate::query::classification::Classifier::new(fixture.rules(), Vec::new()),
    );
    while let Some(rows) = snapshot.read_batch(range).expect("typed batch") {
        for row in rows {
            pipeline.ingest(row).expect("valid facts");
        }
    }
    pipeline.finish_input();
    while !pipeline.advance() {}
    let mut projection = crate::query::pipeline::TimelineProjection::default();
    let derived = pipeline.into_segments();
    for segment in &derived.segments {
        projection.push(
            segment,
            &derived.facts,
            request.detail,
            request.ms_per_pixel.0.get(),
        );
    }
    fixture
        .store
        .return_query_reader(snapshot.finish().expect("finish snapshot"));
    let QueryResponse::Timeline(page) = fixture
        .run(QueryRequest::Timeline(request.clone()))
        .expect("reference versions")
    else {
        panic!("timeline");
    };
    let mut segments = projection.into_segments();
    let mut references = crate::query::documents::PageDocumentReferences::new(
        quartz_schema::query::ReferenceRange {
            start_utc_ms: range.start,
            end_utc_ms: range.end,
        },
        &page.versions,
    );
    for segment in &mut segments {
        references.attach(segment).expect("attach reference");
    }
    segments
}
#[test]
fn known_day_applies_idle_and_clips_open_rows_at_their_confirmation() {
    let mut fixture = QueryFixture::new(4);
    fixture.mask_idle(500, 1500);
    fixture.open_last_fact(3500);
    let request = fixture.request_day();
    let QueryResponse::Day(day) = fixture.run(request).expect("day") else {
        panic!("day response")
    };
    let metrics = day.metrics;
    assert_eq!(metrics.active_ms, 2500);
    assert_eq!(metrics.unclassified_ms, 2500);
    assert_eq!(metrics.focus_ratio, 0.0);
    assert_eq!(metrics.distract_ratio, 0.0);
    assert_eq!(metrics.longest_focus_ms, 0);
    // Pieces shorter than the 2 s switch dwell are transits, so no switch is counted.
    assert_eq!(metrics.switches_per_hour, 0.0);
    assert!(!day.truncated);
    assert_eq!(day.applications.len(), 4);
    assert_eq!(
        day.applications
            .iter()
            .map(|rank| rank.active_ms)
            .sum::<i64>(),
        2500
    );
    assert_eq!(
        day.hours
            .iter()
            .flat_map(|hour| &hour.categories)
            .map(|bucket| bucket.duration_ms)
            .sum::<i64>(),
        2500
    );
    let request = fixture.request_timeline();
    let segments = collect_timeline(&mut fixture, request);
    assert_eq!(
        segments
            .iter()
            .filter(|segment| segment.activity == Activity::Active)
            .map(|segment| segment.duration_ms)
            .sum::<i64>(),
        2500
    );
}
#[test]
fn day_and_timeline_match_pipeline_and_enforce_caps_with_truncated_flag() {
    let mut fixture = QueryFixture::new(600);
    let request = fixture.request_timeline();
    let expected = unpaged_timeline(&mut fixture, &request);
    let segments = collect_timeline(&mut fixture, request);
    assert_eq!(segments, expected);
    assert_eq!(segments.len(), 601);
    let response = fixture.run(fixture.request_day()).expect("day response");
    assert!(
        serde_json::to_vec(&response).expect("day bytes").len()
            <= crate::store::test_support::QUERY_LIMITS.max_document_reference_bytes
    );
    let QueryResponse::Day(day) = response else {
        panic!("day response")
    };
    assert_eq!(day.metrics.active_ms, 600_000);
    assert_eq!(
        day.applications.len(),
        quartz_schema::query::DAY_MAX_APPLICATIONS
    );
    assert_eq!(day.documents.len(), quartz_schema::query::DAY_MAX_DOCUMENTS);
    assert!(day.truncated);
    assert!(
        day.applications
            .windows(2)
            .all(|pair| pair[0].app.id < pair[1].app.id)
    );
}
#[test]
fn raw_timeline_keeps_document_references_when_the_segment_cap_is_exceeded() {
    let mut fixture = QueryFixture::new(quartz_schema::query::TIMELINE_MAX_SEGMENTS as i64);
    let QueryResponse::Timeline(page) = fixture.run(fixture.request_timeline()).expect("timeline")
    else {
        panic!("timeline response")
    };
    assert!(page.truncated);
    assert!(page.segments.iter().any(|s| s.document_ref.is_some()));
    for segment in &page.segments {
        assert_eq!(
            segment.document_ref.is_some(),
            segment
                .extraction
                .as_ref()
                .and_then(|value| value.document.as_ref())
                .is_some()
        );
    }
}

#[test]
fn query_holds_one_snapshot_while_writer_commits_and_next_query_sees_change() {
    let count = i64::try_from(READ_BATCH_ROWS + 10).expect("fixture count");
    let mut fixture = QueryFixture::new(count);
    let request = fixture.request_day();
    let mut job = fixture.start(request.clone());
    assert!(job.advance().expect("first bounded read").is_none());
    fixture.append_fact();
    let response = loop {
        if let Some(response) = job.advance().expect("snapshot turn") {
            break response;
        }
    };
    fixture
        .store
        .return_query_reader(job.finish().expect("close snapshot"));
    let QueryResponse::Day(old) = response else {
        panic!("day")
    };
    assert_eq!(old.metrics.active_ms, count * test_support::FACT_MS);
    let QueryResponse::Day(new) = fixture.run(request).expect("new snapshot") else {
        panic!("day")
    };
    assert_eq!(new.metrics.active_ms, (count + 1) * test_support::FACT_MS);
    assert_ne!(old.versions, new.versions);
}
#[test]
fn shared_application_metadata_stays_in_one_snapshot_and_refreshes_on_the_next_query() {
    let count = i64::try_from(READ_BATCH_ROWS + 1).expect("fixture count");
    let mut fixture = QueryFixture::new(count);
    diesel::update(intervals::table)
        .set(intervals::app_id.eq(1_i64))
        .execute(&mut fixture.store.writer)
        .expect("one application across fact batches");
    let request = fixture.request_day();
    let mut job = fixture.start(request.clone());
    assert!(job.advance().expect("read clocks").is_none());
    assert!(job.advance().expect("read first fact batch").is_none());
    diesel::update(applications::table.filter(applications::id.eq(1_i64)))
        .set(applications::display_name.eq("Renamed application"))
        .execute(&mut fixture.store.writer)
        .expect("rename application");
    let mut effects = crate::store::versions::TxEffects::default();
    effects
        .bump_metadata(&mut fixture.store.writer)
        .expect("metadata version");
    fixture.store.pending_effects.merge(effects);
    let old = loop {
        if let Some(response) = job.advance().expect("remaining snapshot batches") {
            break response;
        }
    };
    fixture
        .store
        .return_query_reader(job.finish().expect("finish old snapshot"));
    let QueryResponse::Day(old) = old else {
        panic!("day response")
    };
    assert_eq!(old.applications.len(), 1);
    assert_eq!(old.applications[0].app.display_name, "Application 1");
    let QueryResponse::Day(new) = fixture.run(request).expect("next query") else {
        panic!("day response")
    };
    assert_eq!(new.applications[0].app.display_name, "Renamed application");
    assert_ne!(old.versions, new.versions);
}

#[test]
fn raw_projection_enforces_capture_privacy_even_if_title_is_present_in_storage() {
    let mut fixture = QueryFixture::new(2);
    for level in [
        enums::CaptureLevel::TitleHidden,
        enums::CaptureLevel::Excluded,
    ] {
        fixture.redact_titles(level);
        let request = fixture.request_timeline();
        let rows = collect_timeline(&mut fixture, request);
        assert!(rows.iter().all(|row| row.title.is_none()));
        if level == enums::CaptureLevel::Excluded {
            assert!(rows.iter().all(|row| row.app.is_none()));
        }
    }
}

#[test]
fn batched_reads_keep_row_id_ties_at_the_same_timestamp() {
    let mut fixture = QueryFixture::new(600);
    fixture.collapse_foreground_times();
    let request = fixture.request_day();
    let QueryResponse::Day(day) = fixture.run(request).expect("same timestamp batches") else {
        panic!("day response")
    };
    assert_eq!(day.applications.len(), 1);
    assert_eq!(
        day.applications[0].app.id,
        quartz_schema::query::ApplicationId(600)
    );
    assert_eq!(day.metrics.active_ms, 1000);
}

#[test]
fn builtin_classification_upgrade_preserves_user_sets_and_retains_inflight_snapshot() {
    use crate::rules::registry::RegistryShell;
    use quartz_domain::{
        capture::UtcInstant,
        rules::{self, ParseContext, RuleOrigin, RuleSet, registry::RegistryCommand},
    };
    use quartz_schema::{
        BuiltinCategory,
        query::{CategoryRef, CategorySource},
    };
    let mut fixture = QueryFixture::new(300);
    diesel::update(applications::table.filter(applications::id.eq(1_i64)))
        .set(applications::exe_name.eq("code.exe"))
        .execute(&mut fixture.store.writer)
        .expect("matching app");
    let now = UtcInstant::try_from(0).expect("UTC");
    let mut shell = RegistryShell::open(&mut fixture.store, now).expect("shell");
    shell.run(&mut fixture.store, now, RegistryCommand::Apply {
        key: "user.unmatched".parse().expect("user key"), file: "user.toml".into(), text: "format='quartz-rules/1'\n[set]\nkey='user.unmatched'\nkind='classification'\nname='User rules'\nparent='builtin.classification'\n[[rule]]\nid='other'\nlabel='Other'\ncategory='builtin:learning'\nwhen=[{field='app.exe_name',op='equals',value='other.exe'}]".into(), base_version: 0,
    }).expect("user overlay");
    let request = fixture.request_timeline();
    let QueryResponse::Timeline(first) = fixture.run(request.clone()).expect("first query") else {
        panic!("timeline");
    };
    assert!(
        matches!(&first.segments[0].category, CategoryRef::Classified { category } if category.builtin_key == Some(BuiltinCategory::Development))
    );
    let mut inflight = fixture.start(request);
    let next_revision = rules::BUILTIN_CLASSIFICATION_REVISION
        .checked_add(1)
        .expect("next revision");
    let changed =
        rules::BUILTIN_CLASSIFICATION.replace("builtin:development", "builtin:communication");
    let set = RuleSet::parse(
        "builtin.toml",
        &changed,
        ParseContext {
            origin: RuleOrigin::Builtin,
            references: shell.core().state().references(),
        },
    )
    .expect("upgraded builtin");
    shell
        .run(
            &mut fixture.store,
            now,
            RegistryCommand::InstallBuiltin {
                set: set.clone(),
                revision: next_revision,
            },
        )
        .expect("upgrade");
    assert_eq!(
        shell
            .core()
            .state()
            .sets()
            .get(&"user.unmatched".parse().expect("key"))
            .expect("retained rule set")
            .versions
            .len(),
        1
    );
    let hash = shell.snapshots().load().hashes().classification.clone();
    shell
        .run(
            &mut fixture.store,
            now,
            RegistryCommand::InstallBuiltin {
                set,
                revision: next_revision,
            },
        )
        .expect("idempotent upgrade");
    assert_eq!(&hash, &shell.snapshots().load().hashes().classification);
    assert_eq!(
        shell
            .core()
            .state()
            .sets()
            .get(&"builtin.classification".parse().expect("key"))
            .expect("retained rule set")
            .versions
            .len(),
        2
    );
    let old = loop {
        if let Some(response) = inflight.advance().expect("inflight query") {
            break response;
        }
    };
    let QueryResponse::Timeline(old) = old else {
        panic!("timeline");
    };
    assert!(
        matches!(&old.segments[0].category_source, CategorySource::Rule { rule } if *rule.as_str() == format!("builtin.classification/vscode@{}", quartz_domain::rules::BUILTIN_CLASSIFICATION_REVISION))
    );
    fixture
        .store
        .return_query_reader(inflight.finish().expect("finish old snapshot"));
    let QueryResponse::Timeline(new) = fixture.run(fixture.request_timeline()).expect("new query")
    else {
        panic!("timeline");
    };
    assert_ne!(first.versions, new.versions);
    assert!(
        matches!(&new.segments[0].category, CategoryRef::Classified { category } if category.builtin_key == Some(BuiltinCategory::Communication))
    );
    assert!(
        matches!(&new.segments[0].category_source, CategorySource::Rule { rule } if rule.as_str() == format!("builtin.classification/vscode@{next_revision}"))
    );
}
#[test]
fn missing_or_archived_category_returns_unclassified_without_trying_a_later_rule() {
    use crate::{rules::registry::RegistryShell, store::schema::categories};
    use quartz_domain::{capture::UtcInstant, rules::registry::RegistryCommand};
    let mut fixture = QueryFixture::new(2);
    diesel::update(applications::table)
        .set(applications::exe_name.eq("code.exe"))
        .execute(&mut fixture.store.writer)
        .expect("matching apps");
    let now = UtcInstant::try_from(0).expect("UTC");
    let mut shell = RegistryShell::open(&mut fixture.store, now).expect("rules");
    shell.run(&mut fixture.store, now, RegistryCommand::Apply { key: "user.first".parse().expect("key"), file: "first.toml".into(), text: "format='quartz-rules/1'\n[set]\nkey='user.first'\nkind='classification'\nname='First'\nparent='builtin.classification'\n[[rule]]\nid='first'\nlabel='First'\ncategory='builtin:learning'\npriority=60\nwhen=[{field='app.exe_name',op='equals',value='code.exe'}]".into(), base_version: 0 }).expect("higher priority rule");
    for retirement in [CategoryRetirement::Archive, CategoryRetirement::Delete] {
        match retirement {
            CategoryRetirement::Archive => {
                diesel::update(categories::table.filter(categories::builtin_key.eq("learning")))
                    .set(categories::archived.eq(1))
                    .execute(&mut fixture.store.writer)
                    .expect("archive category");
            }
            CategoryRetirement::Delete => {
                diesel::delete(categories::table.filter(categories::builtin_key.eq("learning")))
                    .execute(&mut fixture.store.writer)
                    .expect("delete category");
            }
        }
        // Retain the installed rule snapshot after deletion; startup would recreate the missing builtin.
        let mut reader = fixture.store.take_query_reader();
        let job = QueryJob::start(
            crate::store::test_support::QUERY_LIMITS,
            &mut reader,
            fixture.request_timeline(),
            shell.snapshots().load(),
            || Ok(quartz_schema::state::Weekday::Monday),
        )
        .expect("query");
        let completed = job.run_measured().expect("run");
        let QueryResponse::Timeline(response) = completed.response else {
            panic!("timeline");
        };
        assert_eq!(
            response.segments[0].category,
            quartz_schema::query::CategoryRef::Unclassified
        );
        assert_eq!(
            response.segments[0].category_source,
            quartz_schema::query::CategorySource::Unclassified
        );
        fixture.store.return_query_reader(completed.reader);
    }
}
enum CategoryRetirement {
    Archive,
    Delete,
}

#[test]
fn user_category_uuid_and_metadata_are_returned_by_the_query() {
    use crate::{
        rules::registry::RegistryShell,
        store::{enums::CategoryTendency, rows::CategoriesRow, schema::categories},
    };
    use quartz_domain::{capture::UtcInstant, rules::registry::RegistryCommand};
    const USER_UUID: &str = "c2c2c2c2-1234-4000-8000-000000000001";
    let mut fixture = QueryFixture::new(1);
    diesel::insert_into(categories::table)
        .values(CategoriesRow {
            id: None,
            uuid: USER_UUID.into(),
            parent_id: None,
            builtin_key: None,
            name: Some("Research".into()),
            color: "cat.2".into(),
            tendency: CategoryTendency::Focus,
            sort_order: 10,
            archived: 0,
        })
        .execute(&mut fixture.store.writer)
        .expect("user category");
    let now = UtcInstant::try_from(0).expect("UTC");
    let mut shell = RegistryShell::open(&mut fixture.store, now).expect("rules");
    shell.run(&mut fixture.store, now, RegistryCommand::Apply { key: "user.research".parse().expect("key"), file: "research.toml".into(), text: format!("format='quartz-rules/1'\n[set]\nkey='user.research'\nkind='classification'\nname='Research'\n[[rule]]\nid='research'\nlabel='Research app'\ncategory='{USER_UUID}'\nwhen=[{{field='app.exe_name',op='equals',value='app-1.exe'}}]"), base_version: 0 }).expect("UUID rule reference");
    let QueryResponse::Timeline(response) =
        fixture.run(fixture.request_timeline()).expect("timeline")
    else {
        panic!("timeline");
    };
    let quartz_schema::query::CategoryRef::Classified { category } = &response.segments[0].category
    else {
        panic!("user category");
    };
    assert_eq!(category.uuid.0, USER_UUID);
    assert_eq!(category.builtin_key, None);
    assert_eq!(category.name.as_deref(), Some("Research"));
    assert_eq!(category.color.token_key(), "cat.2");
    assert_eq!(category.tendency, quartz_schema::CategoryTendency::Focus);
}

#[test]
fn store_read_projects_private_fields_before_returning_foreground_facts() {
    let mut fixture = QueryFixture::new(2);
    for id in 1..=fixture.count {
        diesel::insert_into(crate::store::schema::window_instances::table)
            .values(crate::store::rows::WindowInstancesRow {
                id: Some(id),
                run_id: 1,
                app_id: id,
                pid: id,
                process_created_utc_ms: None,
                hwnd: id,
                generation: 1,
                retired_utc_ms: None,
                window_class: Some("StoredClass".into()),
                first_seen_utc_ms: fixture.start,
                last_seen_utc_ms: fixture.start,
            })
            .execute(&mut fixture.store.writer)
            .expect("stored window instance");
        diesel::update(intervals::table.filter(intervals::id.eq(Some(id))))
            .set(intervals::window_instance_id.eq(Some(id)))
            .execute(&mut fixture.store.writer)
            .expect("link stored window instance");
    }
    for level in [
        enums::CaptureLevel::Full,
        enums::CaptureLevel::TitleHidden,
        enums::CaptureLevel::Excluded,
    ] {
        fixture.redact_titles(level);
        let range = QueryRange {
            start: fixture.start,
            end: fixture.start + 2000,
        };
        let mut snapshot = fixture
            .store
            .take_query_reader()
            .expect("reader")
            .snapshot();
        snapshot.begin().expect("begin snapshot");
        let mut foreground_count = 0;
        while let Some(rows) = snapshot.read_batch(range).expect("read facts") {
            for row in rows {
                if let InputRow::Foreground(row) = row {
                    foreground_count += 1;
                    assert_eq!(
                        row.visible_app().is_some(),
                        level != enums::CaptureLevel::Excluded
                    );
                    assert_eq!(
                        row.visible_window_instance(),
                        (level != enums::CaptureLevel::Excluded)
                            .then_some(quartz_domain::facts::WindowInstanceId(row.span.id.get()))
                    );
                    assert_eq!(
                        row.visible_window_class(),
                        (level != enums::CaptureLevel::Excluded).then_some("StoredClass")
                    );
                    assert_eq!(
                        row.visible_title().is_some(),
                        level == enums::CaptureLevel::Full
                    );
                    assert_eq!(
                        row.visible_title_id().is_some(),
                        level == enums::CaptureLevel::Full
                    );
                }
            }
        }
        assert_eq!(foreground_count, 2);
        fixture
            .store
            .return_query_reader(snapshot.finish().expect("finish snapshot"));
    }
}

#[test]
fn annotations_drive_day_metrics_hour_stacks_and_timeline_from_one_snapshot() {
    use quartz_schema::{
        BuiltinCategory,
        annotations::AnnotationKind,
        query::{CategoryRef, CategorySource},
    };
    let mut fixture = QueryFixture::new(4);
    fixture.mask_idle(1000, 3000);
    fixture.annotate(
        1,
        AnnotationKind::CategoryOverride,
        0,
        1000,
        Some(BuiltinCategory::Development),
    );
    fixture.annotate(
        2,
        AnnotationKind::ActiveOverride,
        1000,
        2000,
        Some(BuiltinCategory::Learning),
    );
    fixture.annotate(
        3,
        AnnotationKind::OfflineActivity,
        1500,
        5000,
        Some(BuiltinCategory::Entertainment),
    );
    let request = fixture.request_day();
    let QueryResponse::Day(day) = fixture.run(request).expect("annotated day") else {
        panic!("day")
    };
    let metrics = day.metrics;
    assert_eq!(metrics.active_ms, 5000);
    assert_eq!(metrics.focus_ratio, 0.4);
    assert_eq!(metrics.distract_ratio, 0.4);
    assert_eq!(metrics.unclassified_ms, 1000);
    assert_eq!(metrics.longest_focus_ms, 2000);
    // Pieces shorter than the 2 s switch dwell are transits, so no switch is counted.
    assert_eq!(metrics.switches_per_hour, 0.0);
    assert_eq!(
        day.applications
            .iter()
            .map(|app| app.active_ms)
            .sum::<i64>(),
        3000
    );
    assert_eq!(
        day.hours
            .iter()
            .flat_map(|hour| &hour.categories)
            .map(|category| category.duration_ms)
            .sum::<i64>(),
        5000
    );
    let request = fixture.request_timeline();
    let timeline = collect_timeline(&mut fixture, request);
    assert_eq!(timeline.len(), 6);
    assert!(matches!(
        &timeline[0].category_source,
        CategorySource::Annotation { .. }
    ));
    assert!(matches!(
        &timeline[1].activity,
        Activity::ActiveOverride { .. }
    ));
    assert!(matches!(
        &timeline[2].activity,
        Activity::ActiveOverride { .. }
    ));
    assert!(matches!(
        &timeline[3].activity,
        Activity::OfflineActivity { .. }
    ));
    assert_eq!(timeline[4].activity, Activity::Active);
    assert!(matches!(&timeline[4].category, CategoryRef::Unclassified));
    assert!(matches!(
        &timeline[5].activity,
        Activity::OfflineActivity { .. }
    ));
    assert!(timeline[5].app.is_none());
}

#[test]
fn pending_away_subtracts_partial_coverage_and_includes_fifteen_minute_idle() {
    use quartz_schema::{annotations::AnnotationKind, query::QueryPendingAwayRequest};
    const MINUTE_MS: i64 = 60_000;
    let mut fixture = QueryFixture::new(1);
    fixture.mask_idle(0, 20 * MINUTE_MS);
    fixture.mask_idle(30 * MINUTE_MS, 50 * MINUTE_MS);
    fixture.mask_idle(60 * MINUTE_MS, 100 * MINUTE_MS);
    fixture.mask_locked(110 * MINUTE_MS, 140 * MINUTE_MS);
    fixture.mask_idle(150 * MINUTE_MS, 165 * MINUTE_MS);
    fixture.mask_idle(170 * MINUTE_MS, 200 * MINUTE_MS);
    fixture.mask_idle(210 * MINUTE_MS, 240 * MINUTE_MS);
    fixture.annotate(
        1,
        AnnotationKind::DismissedAway,
        35 * MINUTE_MS,
        45 * MINUTE_MS,
        None,
    );
    fixture.annotate(
        2,
        AnnotationKind::OfflineActivity,
        60 * MINUTE_MS,
        70 * MINUTE_MS,
        None,
    );
    fixture.annotate(
        3,
        AnnotationKind::CategoryOverride,
        0,
        20 * MINUTE_MS,
        Some(quartz_schema::BuiltinCategory::Learning),
    );
    fixture.annotate(
        4,
        AnnotationKind::Note,
        170 * MINUTE_MS,
        200 * MINUTE_MS,
        None,
    );
    fixture.annotate(
        5,
        AnnotationKind::ActiveOverride,
        210 * MINUTE_MS,
        240 * MINUTE_MS,
        None,
    );
    let request = QueryPendingAwayRequest {
        local_date: FIXTURE_DATE.parse().expect("date"),
    };
    let QueryResponse::PendingAway(away) = fixture
        .run(QueryRequest::PendingAway(request))
        .expect("pending away")
    else {
        panic!("pending")
    };
    assert!(!away.truncated);
    assert_eq!(
        away.ranges,
        vec![
            quartz_schema::query::PendingAway {
                start_utc_ms: fixture.start,
                end_utc_ms: fixture.start + 20 * MINUTE_MS,
                duration_ms: 20 * MINUTE_MS
            },
            quartz_schema::query::PendingAway {
                start_utc_ms: fixture.start + 70 * MINUTE_MS,
                end_utc_ms: fixture.start + 100 * MINUTE_MS,
                duration_ms: 30 * MINUTE_MS
            },
            quartz_schema::query::PendingAway {
                start_utc_ms: fixture.start + 150 * MINUTE_MS,
                end_utc_ms: fixture.start + 165 * MINUTE_MS,
                duration_ms: 15 * MINUTE_MS
            },
        ]
    );
}

#[test]
fn annotation_scan_pages_by_start_and_id_and_reads_full_intersections() {
    use quartz_schema::annotations::AnnotationKind;
    let mut fixture = QueryFixture::new(1);
    for id in 1..=u32::try_from(READ_BATCH_ROWS + 1).expect("batch count") {
        fixture.annotate(id, AnnotationKind::Note, -1000, 2000, None);
    }
    fixture.annotate(
        u32::try_from(READ_BATCH_ROWS + 2).expect("edge id"),
        AnnotationKind::Note,
        -2000,
        0,
        None,
    );
    fixture.annotate(
        u32::try_from(READ_BATCH_ROWS + 3).expect("edge id"),
        AnnotationKind::Note,
        1000,
        2000,
        None,
    );
    let mut snapshot = fixture
        .store
        .take_query_reader()
        .expect("reader")
        .snapshot();
    snapshot.begin().expect("snapshot");
    let mut count = 0;
    while let Some(rows) = snapshot
        .read_batch(QueryRange {
            start: fixture.start,
            end: fixture.start + 1000,
        })
        .expect("batch")
    {
        assert!(rows.len() <= READ_BATCH_ROWS);
        count += rows
            .iter()
            .filter(|row| matches!(row, InputRow::Annotation(_)))
            .count();
    }
    assert_eq!(count, READ_BATCH_ROWS + 1);
    fixture
        .store
        .return_query_reader(snapshot.finish().expect("finish snapshot"));
}

#[test]
fn annotations_written_after_query_start_do_not_enter_the_pinned_snapshot() {
    let mut fixture = QueryFixture::new(1);
    let request = fixture.request_day();
    let mut job = fixture.start(request.clone());
    fixture.annotate(
        1,
        quartz_schema::annotations::AnnotationKind::OfflineActivity,
        1000,
        2000,
        Some(quartz_schema::BuiltinCategory::Learning),
    );
    let response = loop {
        if let Some(response) = job.advance().expect("snapshot turn") {
            break response;
        }
    };
    fixture
        .store
        .return_query_reader(job.finish().expect("finish snapshot"));
    let QueryResponse::Day(before) = response else {
        panic!("day")
    };
    let QueryResponse::Day(after) = fixture.run(request).expect("updated day") else {
        panic!("day")
    };
    assert_eq!(before.metrics.active_ms, 1000);
    assert_eq!(after.metrics.active_ms, 2000);
    assert_ne!(before.versions, after.versions);
}

#[test]
fn facts_pages_reassemble_dump_range_with_after_cursor_and_limit() {
    use quartz_schema::query::{FACTS_DEFAULT_LIMIT, FACTS_MAX_LIMIT, QueryFactsRequest};
    let mut fixture = QueryFixture::new(1200);
    fixture.collapse_foreground_times();
    fixture.open_last_fact(5000);
    fixture.mask_idle(0, 1000);
    let mut reader = ReadOnlyStore::open_facts(
        &crate::data_directory::DataDirectory::new(fixture.directory.path()).database(),
    )
    .expect("offline reader");
    let calendar = crate::query::calendar::DayCalendar::new(
        FIXTURE_DATE.parse().expect("date"),
        DayStartOffset::MIDNIGHT,
    )
    .expect("calendar");
    let expected: Vec<_> = reader
        .dump_range(calendar.range.start, calendar.range.end)
        .expect("dump range")
        .iter()
        .map(|fact| fact.record().expect("wire fact"))
        .collect();
    for limit in [None, Some(300)] {
        let mut request = QueryFactsRequest {
            local_date: FIXTURE_DATE.parse().expect("date"),
            after: None,
            limit,
        };
        let cap = limit.map_or(FACTS_DEFAULT_LIMIT, |value| {
            usize::try_from(value).expect("limit")
        });
        let mut all = Vec::new();
        let mut pages = 0;
        loop {
            let response = fixture
                .run(QueryRequest::Facts(request.clone()))
                .expect("facts page");
            assert!(
                serde_json::to_vec(&response).expect("page JSON").len()
                    <= crate::store::test_support::QUERY_LIMITS.max_document_reference_bytes
            );
            let QueryResponse::Facts(page) = response else {
                panic!("facts response")
            };
            assert!(page.facts.len() <= cap);
            pages += 1;
            all.extend(page.facts);
            let Some(after) = page.next_after else {
                break;
            };
            request.after = Some(after);
        }
        assert!(pages > 1, "fixture must exceed a page");
        assert_eq!(all, expected);
    }
    for invalid_limit in [0, u32::try_from(FACTS_MAX_LIMIT + 1).expect("limit")] {
        let request = QueryFactsRequest {
            local_date: FIXTURE_DATE.parse().expect("date"),
            after: None,
            limit: Some(invalid_limit),
        };
        assert_eq!(
            fixture
                .run(QueryRequest::Facts(request))
                .expect_err("invalid facts limit")
                .kind(),
            DataErrorKind::BadRequest
        );
    }
}

fn segment_request(fixture: &QueryFixture) -> quartz_schema::query::QuerySegmentDetailRequest {
    quartz_schema::query::QuerySegmentDetailRequest {
        start_utc_ms: fixture.start,
        end_utc_ms: fixture.start + fixture.count * 1000,
        app: None,
        window_instance: None,
    }
}
fn segment_page(
    fixture: &mut QueryFixture,
    request: quartz_schema::query::QuerySegmentDetailRequest,
) -> quartz_schema::query::QuerySegmentDetailResponse {
    let QueryResponse::SegmentDetail(page) = fixture
        .run(QueryRequest::SegmentDetail(request))
        .expect("segment detail")
    else {
        panic!("segment detail response")
    };
    page
}
fn entity_request(id: i64) -> quartz_schema::query::QueryEntityDetailRequest {
    quartz_schema::query::QueryEntityDetailRequest {
        reference_range: None,
        entity: quartz_schema::query::DetailEntity::App {
            id: quartz_schema::query::ApplicationId(id),
        },
        local_date: FIXTURE_DATE.parse().expect("date"),
    }
}
fn entity_page(
    fixture: &mut QueryFixture,
    request: quartz_schema::query::QueryEntityDetailRequest,
) -> quartz_schema::query::QueryEntityDetailResponse {
    let QueryResponse::EntityDetail(page) = fixture
        .run(QueryRequest::EntityDetail(request))
        .expect("entity detail")
    else {
        panic!("entity detail response")
    };
    page
}
#[test]
fn segment_detail_unmerges_clips_filters_and_preserves_capture_privacy() {
    let mut fixture = QueryFixture::new(3);
    diesel::update(intervals::table)
        .set(intervals::app_id.eq(Some(1_i64)))
        .execute(&mut fixture.store.writer)
        .expect("one app");
    for id in 1..=2_i64 {
        diesel::insert_into(crate::store::schema::window_instances::table)
            .values(crate::store::rows::WindowInstancesRow {
                id: Some(id),
                run_id: 1,
                app_id: 1,
                pid: 1,
                process_created_utc_ms: None,
                hwnd: id,
                generation: 1,
                retired_utc_ms: None,
                window_class: None,
                first_seen_utc_ms: fixture.start,
                last_seen_utc_ms: fixture.start,
            })
            .execute(&mut fixture.store.writer)
            .expect("window instance");
    }
    diesel::update(intervals::table)
        .set(intervals::window_instance_id.eq(Some(1_i64)))
        .execute(&mut fixture.store.writer)
        .expect("window lane");
    let QueryRequest::Timeline(mut timeline) = fixture.request_timeline() else {
        panic!("timeline")
    };
    timeline.end_utc_ms = fixture.start + 3000;
    timeline.ms_per_pixel =
        quartz_schema::query::MillisecondsPerPixel(std::num::NonZeroU64::new(4000).expect("pixel"));
    let QueryResponse::Timeline(merged) = fixture
        .run(QueryRequest::Timeline(timeline))
        .expect("merged block")
    else {
        panic!("timeline")
    };
    assert_eq!(merged.segments.len(), 1);
    let mut request = segment_request(&fixture);
    request.start_utc_ms += 250;
    request.end_utc_ms -= 250;
    let page = segment_page(&mut fixture, request.clone());
    assert_eq!(page.intervals.len(), 3);
    assert_eq!(page.intervals[0].start_utc_ms, request.start_utc_ms);
    assert_eq!(page.intervals[2].end_utc_ms, request.end_utc_ms);
    assert_eq!(
        page.intervals
            .iter()
            .map(|interval| interval.duration_ms)
            .sum::<i64>(),
        2500
    );
    diesel::update(intervals::table.filter(intervals::id.eq(Some(3_i64))))
        .set(intervals::window_instance_id.eq(Some(2_i64)))
        .execute(&mut fixture.store.writer)
        .expect("second lane");
    request.app = Some(quartz_schema::query::ApplicationId(1));
    request.window_instance = Some(quartz_schema::query::WindowInstanceRef::from_stored_id(
        quartz_schema::facts::WindowInstanceId(1),
    ));
    assert_eq!(
        segment_page(&mut fixture, request.clone()).intervals.len(),
        2
    );
    request.app = Some(quartz_schema::query::ApplicationId(2));
    assert!(
        segment_page(&mut fixture, request.clone())
            .intervals
            .is_empty()
    );
    request.app = None;
    request.window_instance = None;
    fixture.redact_titles(enums::CaptureLevel::TitleHidden);
    assert!(
        segment_page(&mut fixture, request.clone())
            .intervals
            .iter()
            .all(|interval| interval.title.is_none())
    );
    fixture.redact_titles(enums::CaptureLevel::Excluded);
    let page = segment_page(&mut fixture, request);
    assert!(
        page.intervals
            .iter()
            .all(|interval| interval.activity == Activity::Excluded
                && interval.app.is_none()
                && interval.window_instance.is_none()
                && interval.title.is_none())
    );
}
#[test]
fn segment_detail_returns_single_response_and_bounds_ranges() {
    let mut fixture = QueryFixture::new(10);
    let mut request = segment_request(&fixture);
    let page = segment_page(&mut fixture, request.clone());
    assert!(
        serde_json::to_vec(&page).expect("encoding").len()
            <= crate::store::test_support::QUERY_LIMITS.max_document_reference_bytes
    );
    assert!(page.reference_range.is_some());
    assert!(!page.truncated);
    assert_eq!(page.intervals.len(), 10);
    assert!(
        page.intervals
            .iter()
            .all(|interval| interval.document_ref.is_some())
    );
    request.end_utc_ms =
        request.start_utc_ms + quartz_schema::query::SEGMENT_DETAIL_MAX_SPAN_MS + 1;
    assert_eq!(
        fixture
            .run(QueryRequest::SegmentDetail(request.clone()))
            .expect_err("span limit")
            .kind(),
        DataErrorKind::BadRequest
    );
    request.end_utc_ms = request.start_utc_ms;
    assert_eq!(
        fixture
            .run(QueryRequest::SegmentDetail(request))
            .expect_err("empty range")
            .kind(),
        DataErrorKind::BadRequest
    );
}
#[test]
fn entity_detail_aggregates_app_activity_rules_titles_and_unknown_apps() {
    let mut fixture = QueryFixture::new(3);
    diesel::update(applications::table.filter(applications::id.eq(Some(1_i64))))
        .set(applications::exe_name.eq("code.exe"))
        .execute(&mut fixture.store.writer)
        .expect("classified app");
    fixture.mask_idle(200, 600);
    let request = entity_request(1);
    let page = entity_page(&mut fixture, request.clone());
    let daily = &page.daily;
    let titles = &page.titles;
    assert_eq!(daily.len(), quartz_schema::query::ENTITY_DETAIL_DAYS);
    assert_eq!(daily.last().expect("last day").active_ms, 600);
    assert_eq!(
        daily.last().expect("last day").local_date,
        request.local_date
    );
    assert!(daily[..6].iter().all(|day| day.active_ms == 0));
    assert_eq!(titles[0].duration_ms, 600);
    assert_eq!(page.rules.len(), 1);
    assert_eq!(
        page.rules[0].rule.as_str(),
        format!(
            "builtin.classification/vscode@{}",
            quartz_domain::rules::BUILTIN_CLASSIFICATION_REVISION
        )
    );
    assert!(page.rules[0].label.is_some() || page.rules[0].label_key.is_some());
    let unknown = entity_page(&mut fixture, entity_request(i64::MAX));
    assert_eq!(
        unknown.daily.len(),
        quartz_schema::query::ENTITY_DETAIL_DAYS
    );
    assert!(unknown.daily.iter().all(|day| day.active_ms == 0));
    assert!(unknown.titles.is_empty() && unknown.rules.is_empty());
    for level in [
        enums::CaptureLevel::TitleHidden,
        enums::CaptureLevel::Excluded,
    ] {
        fixture.redact_titles(level);
        let page = entity_page(&mut fixture, request.clone());
        assert!(page.titles.is_empty());
        if level == enums::CaptureLevel::Excluded {
            assert!(page.rules.is_empty());
            assert!(page.daily.iter().all(|day| day.active_ms == 0));
        }
    }
}

#[test]
fn entity_detail_collects_rule_metadata_and_invalidates_stale_document_ref() {
    use quartz_domain::{capture::UtcInstant, rules::registry::RegistryCommand};
    let mut fixture = QueryFixture::new(24);
    diesel::update(intervals::table)
        .set(intervals::app_id.eq(Some(1_i64)))
        .execute(&mut fixture.store.writer)
        .expect("one app");
    let mut text = String::from(
        "format='quartz-rules/1'\n[set]\nkey='user.details'\nkind='classification'\nname='Details'\n",
    );
    for id in 1..=24_i64 {
        let title = format!("detail-title-{id}");
        diesel::insert_into(titles::table)
            .values(crate::store::rows::TitlesRow {
                id: Some(id + 1),
                text: title.clone(),
            })
            .execute(&mut fixture.store.writer)
            .expect("title");
        diesel::update(intervals::table.filter(intervals::id.eq(Some(id))))
            .set(intervals::title_id.eq(Some(id + 1)))
            .execute(&mut fixture.store.writer)
            .expect("title reference");
        text.push_str(&format!("[[rule]]\nid='r-{id}'\nlabel='Rule {id}'\ncategory='builtin:learning'\nwhen=[{{field='title.raw',op='equals',value='{title}'}}]\n"));
    }
    let now = UtcInstant::try_from(0).expect("UTC");
    let mut shell =
        crate::rules::registry::RegistryShell::open(&mut fixture.store, now).expect("rules");
    let key = "user.details".parse().expect("set key");
    shell
        .run(
            &mut fixture.store,
            now,
            RegistryCommand::Apply {
                key,
                file: "details.toml".into(),
                text,
                base_version: 0,
            },
        )
        .expect("classification rules");
    fixture.install_document_rules(
        r"format='quartz-rules/1'
[set]
key='user.document-tests'
kind='extraction'
name='Shared detail identity'
[[rule]]
id='document'
label='Shared identity'
app=[{field='app.exe_name',op='regex',value='.*'}]
pattern='\A(?P<document>detail)-title-[0-9]+\z'
"
        .into(),
    );
    let ranking = fixture.document_ranking();
    assert_eq!(ranking.documents.len(), 1);
    let document_request = ranking.detail_request(0);
    let detail = fixture.document_detail(document_request.clone());
    assert!(!detail.truncated);
    assert_eq!(detail.rules.len(), 24);
    assert_eq!(detail.extraction.len(), 1);
    assert_eq!(detail.daily.last().expect("selected day").active_ms, 24_000);
    let app_detail = entity_page(&mut fixture, entity_request(1));
    assert_eq!(
        app_detail.daily.len(),
        quartz_schema::query::ENTITY_DETAIL_DAYS
    );
    assert_eq!(
        app_detail.titles.len(),
        quartz_schema::query::ENTITY_DETAIL_TOP_TITLES
    );
    assert_eq!(app_detail.rules.len(), 24);
    assert!(
        app_detail
            .rules
            .windows(2)
            .all(|pair| pair[0].rule < pair[1].rule)
    );
    fixture.bump_metadata();
    assert_eq!(
        fixture
            .run(QueryRequest::EntityDetail(document_request))
            .expect_err("stale document reference")
            .kind(),
        DataErrorKind::StaleDocumentRef
    );
}

#[test]
fn stored_window_class_classifies_closed_and_open_facts_with_hidden_titles() {
    let mut fixture = QueryFixture::new(2);
    diesel::update(intervals::table)
        .set(intervals::app_id.eq(Some(1_i64)))
        .execute(&mut fixture.store.writer)
        .expect("same application");
    for id in 1..=2_i64 {
        diesel::insert_into(crate::store::schema::window_instances::table)
            .values(crate::store::rows::WindowInstancesRow {
                id: Some(id),
                run_id: 1,
                app_id: 1,
                pid: 1,
                process_created_utc_ms: None,
                hwnd: id,
                generation: 1,
                retired_utc_ms: None,
                window_class: Some(if id == 1 { "Editor" } else { "Viewer" }.into()),
                first_seen_utc_ms: fixture.start,
                last_seen_utc_ms: fixture.start,
            })
            .execute(&mut fixture.store.writer)
            .expect("window class");
        diesel::update(intervals::table.filter(intervals::id.eq(Some(id))))
            .set(intervals::window_instance_id.eq(Some(id)))
            .execute(&mut fixture.store.writer)
            .expect("window identity");
    }
    diesel::update(intervals::table.filter(intervals::id.eq(Some(2_i64))))
        .set((
            intervals::end_utc_ms.eq(None::<i64>),
            intervals::end_mono_ms.eq(None::<i64>),
            intervals::confirmed_utc_ms.eq(Some(fixture.start + 2000)),
            intervals::confirmed_mono_ms.eq(Some(2000_i64)),
        ))
        .execute(&mut fixture.store.writer)
        .expect("open foreground");
    let now = quartz_domain::capture::UtcInstant::try_from(0).expect("UTC");
    let mut shell =
        crate::rules::registry::RegistryShell::open(&mut fixture.store, now).expect("rules");
    shell.run(&mut fixture.store, now, quartz_domain::rules::registry::RegistryCommand::Apply {
        key: "user.windows".parse().expect("key"), file: "windows.toml".into(), base_version: 0,
        text: "format='quartz-rules/1'\n[set]\nkey='user.windows'\nkind='classification'\nname='Window class'\n[[rule]]\nid='editor'\nlabel='Editor windows'\ncategory='builtin:learning'\nwhen=[{field='window.class',op='equals',value='Editor'}]".into(),
    }).expect("class rule");
    for level in [enums::CaptureLevel::Full, enums::CaptureLevel::TitleHidden] {
        fixture.redact_titles(level);
        let request = fixture.request_timeline();
        let segments = collect_timeline(&mut fixture, request);
        let foreground: Vec<_> = segments
            .iter()
            .filter(|segment| segment.app.is_some())
            .collect();
        assert_eq!(foreground.len(), 2);
        assert!(matches!(
            foreground[0].category,
            quartz_schema::query::CategoryRef::Classified { .. }
        ));
        assert_eq!(
            foreground[1].category,
            quartz_schema::query::CategoryRef::Unclassified
        );
        assert_eq!(
            foreground
                .iter()
                .map(|segment| segment.duration_ms)
                .sum::<i64>(),
            2000
        );
    }
}

#[derive(Debug)]
struct DocumentRanking {
    applications: Vec<quartz_schema::query::ApplicationRank>,
    documents: Vec<quartz_schema::query::DocumentRank>,
    reference_range: quartz_schema::query::ReferenceRange,
    versions: quartz_schema::query::QueryVersions,
}
impl QueryFixture {
    fn document_ranking(&mut self) -> DocumentRanking {
        let request = self.request_day();
        let QueryResponse::Day(page) = self.run(request).expect("day ranking") else {
            panic!("day")
        };
        assert!(
            serde_json::to_vec(&page).expect("day JSON").len()
                <= crate::store::test_support::QUERY_LIMITS.max_document_reference_bytes
        );
        DocumentRanking {
            applications: page.applications,
            documents: page.documents,
            reference_range: page.reference_range.expect("day range"),
            versions: page.versions,
        }
    }
    fn document_detail(
        &mut self,
        request: quartz_schema::query::QueryEntityDetailRequest,
    ) -> quartz_schema::query::QueryEntityDetailResponse {
        let result = entity_page(self, request);
        assert!(
            serde_json::to_vec(&result).expect("detail JSON").len()
                <= crate::store::test_support::QUERY_LIMITS.max_document_reference_bytes
        );
        result
    }
    fn replace_document_title(&mut self, fact: i64, title: &str) {
        diesel::insert_into(titles::table)
            .values(titles::text.eq(title))
            .on_conflict_do_nothing()
            .execute(&mut self.store.writer)
            .expect("title");
        let title_id = titles::table
            .filter(titles::text.eq(title))
            .select(titles::id.assume_not_null())
            .first::<i64>(&mut self.store.writer)
            .expect("title id");
        diesel::update(intervals::table.filter(intervals::id.eq(Some(fact))))
            .set(intervals::title_id.eq(Some(title_id)))
            .execute(&mut self.store.writer)
            .expect("title reference");
    }
    fn install_document_rules(&mut self, text: String) {
        let now = quartz_domain::capture::UtcInstant::try_from(0).expect("UTC");
        let mut shell =
            crate::rules::registry::RegistryShell::open(&mut self.store, now).expect("registry");
        shell
            .run(
                &mut self.store,
                now,
                quartz_domain::rules::registry::RegistryCommand::Apply {
                    key: "user.document-tests".parse().expect("key"),
                    file: "document-tests.toml".into(),
                    text,
                    base_version: 0,
                },
            )
            .expect("document rules");
    }
    fn use_document_app(&mut self) {
        diesel::update(intervals::table)
            .set(intervals::app_id.eq(Some(1_i64)))
            .execute(&mut self.store.writer)
            .expect("one app");
        diesel::update(applications::table.filter(applications::id.eq(Some(1_i64))))
            .set(applications::exe_name.eq("code.exe"))
            .execute(&mut self.store.writer)
            .expect("editor");
    }
}
impl DocumentRanking {
    fn detail_request(&self, index: usize) -> quartz_schema::query::QueryEntityDetailRequest {
        quartz_schema::query::QueryEntityDetailRequest {
            entity: quartz_schema::query::DetailEntity::Document {
                document_ref: self.documents[index].document_ref.clone(),
            },
            local_date: FIXTURE_DATE.parse().expect("date"),
            reference_range: Some(self.reference_range),
        }
    }
}

#[test]
fn document_ranking_agrees_with_raw_timeline_and_daily_details_and_keeps_identity_components() {
    let mut fixture = QueryFixture::new(9);
    fixture.use_document_app();
    fixture.install_document_rules(
        r"format='quartz-rules/1'
[set]
key='user.document-tests'
kind='extraction'
name='Document identities'
[[rule]]
id='parts'
label='Document parts'
app=[{field='app.exe_name',op='regex',value='.*'}]
pattern='\A(?P<document>[^|]+)(?:\|(?P<project>[^|]*))?(?:\|(?P<profile>[^|]*))?\z'
"
        .into(),
    );
    let titles = [
        "main.rs",
        "main.rs|",
        "main.rs||",
        "main.rs||Work",
        "main.rs|Quartz",
        "main.rs|Other",
        "Main.rs",
        "café.rs",
        "cafe\u{301}.rs",
    ];
    for (index, title) in titles.iter().enumerate() {
        fixture.replace_document_title(i64::try_from(index).expect("index") + 1, title);
    }
    fixture.mask_idle(250, 500);
    // Same visible text in another application remains a separate identity.
    diesel::update(intervals::table.filter(intervals::id.eq(Some(7_i64))))
        .set(intervals::app_id.eq(Some(2_i64)))
        .execute(&mut fixture.store.writer)
        .expect("second app");
    let ranking = fixture.document_ranking();
    assert_eq!(
        ranking.documents.len(),
        8,
        "canonical-equivalent Unicode titles share an identity"
    );
    assert!(
        ranking
            .documents
            .iter()
            .map(|row| row.active_ms)
            .sum::<i64>()
            <= ranking
                .applications
                .iter()
                .map(|row| row.active_ms)
                .sum::<i64>()
    );
    let request = fixture.request_timeline();
    let timeline = collect_timeline(&mut fixture, request);
    for (index, row) in ranking.documents.iter().enumerate() {
        let duration: i64 = timeline
            .iter()
            .filter(|segment| {
                matches!(
                    segment.activity,
                    Activity::Active | Activity::ActiveOverride { .. }
                ) && segment.app.as_ref().is_some_and(|app| app.id == row.app)
                    && segment.extraction.as_ref().is_some_and(|fields| {
                        fields
                            .document
                            .as_deref()
                            .map(quartz_domain::text::NfcText::new)
                            .is_some_and(|name| name.as_str() == row.document)
                            && fields.project == row.project
                            && fields.profile == row.profile
                    })
            })
            .map(|segment| segment.duration_ms)
            .sum();
        assert_eq!(duration, row.active_ms, "timeline identity {index}");
        let detail = fixture.document_detail(ranking.detail_request(index));
        assert_eq!(
            detail.daily.last().expect("selected day").active_ms,
            row.active_ms
        );
        assert!(!detail.extraction.is_empty());
    }
    let same_name: Vec<_> = ranking
        .documents
        .iter()
        .filter(|row| row.document == "main.rs" && row.active_ms == 1000)
        .collect();
    assert_eq!(
        same_name
            .iter()
            .map(|row| row.project.as_deref())
            .collect::<Vec<_>>(),
        vec![Some(""), Some(""), Some(""), Some("Other"), Some("Quartz")]
    );
    assert_eq!(
        same_name[..3]
            .iter()
            .map(|row| row.profile.as_deref())
            .collect::<Vec<_>>(),
        vec![None, Some(""), Some("Work")]
    );
    let date: quartz_schema::topic::LocalDate = FIXTURE_DATE.parse().expect("date");
    let first = date
        .checked_sub(
            jiff::Span::new()
                .days(i64::try_from(quartz_schema::query::ENTITY_DETAIL_DAYS - 1).expect("days")),
        )
        .expect("first day");
    let start = crate::query::calendar::DayCalendar::new(first, DayStartOffset::MIDNIGHT)
        .expect("first calendar")
        .range
        .start;
    assert_eq!(ranking.reference_range.start_utc_ms, start);
    assert_eq!(
        ranking.reference_range.end_utc_ms,
        fixture.start + UTC_DAY_MS
    );
    assert!(!ranking.versions.0.is_empty());
}

#[test]
fn document_ranking_null_precedes_empty_and_text_keeps_scalar_order() {
    let mut fixture = QueryFixture::new(7);
    fixture.use_document_app();
    fixture.install_document_rules(
        r"format='quartz-rules/1'
[set]
key='user.document-tests'
kind='extraction'
name='Ordering'
[[rule]]
id='parts'
label='Document parts'
app=[{field='app.exe_name',op='regex',value='.*'}]
pattern='\A(?P<document>[^|]+)(?:\|(?P<project>[^|]*))?(?:\|(?P<profile>.*))?\z'
"
        .into(),
    );
    for (index, title) in [
        "main.rs|",
        "main.rs",
        "main.rs||",
        "main.rs|é",
        "main.rs|Z",
        "main.rs|a",
        "main.rs||Work",
    ]
    .iter()
    .enumerate()
    {
        fixture.replace_document_title(i64::try_from(index).expect("index") + 1, title);
    }
    let ranking = fixture.document_ranking();
    assert_eq!(
        ranking
            .documents
            .iter()
            .map(|row| row.project.as_deref())
            .collect::<Vec<_>>(),
        vec![
            None,
            Some(""),
            Some(""),
            Some(""),
            Some("Z"),
            Some("a"),
            Some("é")
        ]
    );
    assert_eq!(
        ranking.documents[1..4]
            .iter()
            .map(|row| row.profile.as_deref())
            .collect::<Vec<_>>(),
        vec![None, Some(""), Some("Work")]
    );
}

#[test]
fn document_reference_rejects_tampering_missing_or_short_ranges_and_changed_inputs() {
    let mut fixture = QueryFixture::new(1);
    let ranking = fixture.document_ranking();
    let request = ranking.detail_request(0);
    for reference_range in [
        None,
        Some(quartz_schema::query::ReferenceRange {
            start_utc_ms: fixture.start,
            end_utc_ms: ranking.reference_range.end_utc_ms,
        }),
        Some(quartz_schema::query::ReferenceRange {
            start_utc_ms: ranking.reference_range.start_utc_ms - 1,
            ..ranking.reference_range
        }),
    ] {
        let mut invalid = request.clone();
        invalid.reference_range = reference_range;
        assert_eq!(
            fixture
                .run(QueryRequest::EntityDetail(invalid))
                .expect_err("invalid reference range")
                .kind(),
            DataErrorKind::BadRequest
        );
    }
    let mut tampered = request.clone();
    let quartz_schema::query::DetailEntity::Document { document_ref } = &mut tampered.entity else {
        panic!("document")
    };
    *document_ref = quartz_schema::query::DocumentRef::from_encoded(
        document_ref
            .as_str()
            .replace("private title fixture", "changed title"),
    );
    assert_eq!(
        fixture
            .run(QueryRequest::EntityDetail(tampered))
            .expect_err("checksum")
            .kind(),
        DataErrorKind::BadRequest
    );
    fixture.bump_fact_version();
    assert_eq!(
        fixture
            .run(QueryRequest::EntityDetail(request))
            .expect_err("stale reference")
            .kind(),
        DataErrorKind::StaleDocumentRef
    );
    let refreshed = fixture.document_ranking();
    let request = refreshed.detail_request(0);
    fixture.bump_metadata();
    assert_eq!(
        fixture
            .run(QueryRequest::EntityDetail(request))
            .expect_err("stale metadata")
            .kind(),
        DataErrorKind::StaleDocumentRef
    );
}

#[test]
fn title_hidden_and_excluded_facts_never_produce_document_rankings() {
    let mut fixture = QueryFixture::new(3);
    let ranking = fixture.document_ranking();
    let request = ranking.detail_request(0);
    for level in [
        enums::CaptureLevel::TitleHidden,
        enums::CaptureLevel::Excluded,
    ] {
        fixture.redact_titles(level);
        fixture.bump_fact_version();
        let ranking = fixture.document_ranking();
        assert!(ranking.documents.is_empty());
        assert_eq!(
            ranking.applications.is_empty(),
            level == enums::CaptureLevel::Excluded
        );
        let QueryRequest::Timeline(timeline) = fixture.request_timeline() else {
            panic!("timeline")
        };
        let page = collect_timeline(&mut fixture, QueryRequest::Timeline(timeline));
        assert!(page.iter().all(|segment| segment.document_ref.is_none()));
        assert_eq!(
            fixture
                .run(QueryRequest::EntityDetail(request.clone()))
                .expect_err("old visible reference")
                .kind(),
            DataErrorKind::StaleDocumentRef
        );
    }
}

#[test]
fn document_detail_collects_clean_dirty_and_fallback_titles_and_final_rules() {
    let mut fixture = QueryFixture::new(3);
    fixture.use_document_app();
    for (index, title) in [
        "main.rs - Visual Studio Code",
        "● main.rs - Visual Studio Code",
        "main.rs - Application 1",
    ]
    .iter()
    .enumerate()
    {
        fixture.replace_document_title(i64::try_from(index).expect("index") + 1, title);
    }
    fixture.mask_idle(1000, 2000);
    fixture.annotate(
        1,
        quartz_schema::annotations::AnnotationKind::ActiveOverride,
        1000,
        2000,
        None,
    );
    let ranking = fixture.document_ranking();
    assert_eq!(ranking.documents.len(), 1);
    assert_eq!(ranking.documents[0].active_ms, 3000);
    let detail = fixture.document_detail(ranking.detail_request(0));
    let titles = detail.titles;
    assert_eq!(titles.len(), 3);
    assert_eq!(
        titles.iter().map(|title| title.duration_ms).sum::<i64>(),
        3000
    );
    assert_eq!(
        detail.extraction,
        vec![
            quartz_schema::query::EntityExtractionProvenance {
                extractor_rule: None,
                status: quartz_schema::query::ExtractionStatus::Fallback
            },
            quartz_schema::query::EntityExtractionProvenance {
                extractor_rule: Some("builtin.extraction/vscode-document@1".into()),
                status: quartz_schema::query::ExtractionStatus::Extracted
            }
        ]
    );
    assert_eq!(detail.rules.len(), 1);
    assert_eq!(
        detail.rules[0].rule.as_str(),
        format!(
            "builtin.classification/vscode@{}",
            quartz_domain::rules::BUILTIN_CLASSIFICATION_REVISION
        )
    );
    fixture.annotate(
        2,
        quartz_schema::annotations::AnnotationKind::CategoryOverride,
        0,
        3000,
        Some(quartz_schema::BuiltinCategory::Learning),
    );
    let ranking = fixture.document_ranking();
    assert!(
        fixture
            .document_detail(ranking.detail_request(0))
            .rules
            .is_empty(),
        "overridden classification rules supplied no final classification"
    );
}

#[test]
fn document_entity_each_day_matches_that_days_ranking() {
    let mut fixture = QueryFixture::new(2);
    fixture.use_document_app();
    const DAYS_BEFORE: i64 = 3;
    let origin = fixture.start - DAYS_BEFORE * UTC_DAY_MS;
    diesel::update(capture_runs::table)
        .set(capture_runs::started_utc_ms.eq(origin))
        .execute(&mut fixture.store.writer)
        .expect("run origin");
    let mut clock = clock_segments::table
        .select(crate::store::rows::ClockSegmentsRow::as_select())
        .first::<crate::store::rows::ClockSegmentsRow>(&mut fixture.store.writer)
        .expect("clock");
    clock.start_utc_ms = origin;
    clock.end_mono_ms = Some((DAYS_BEFORE + 1) * UTC_DAY_MS);
    diesel::update(clock_segments::table)
        .set(clock.clone())
        .execute(&mut fixture.store.writer)
        .expect("clock origin");
    for id in 1..=2_i64 {
        let mut row = intervals::table
            .filter(intervals::id.eq(Some(id)))
            .select(crate::store::rows::IntervalsRow::as_select())
            .first::<crate::store::rows::IntervalsRow>(&mut fixture.store.writer)
            .expect("fact");
        if id == 1 {
            row.start_mono_ms = DAYS_BEFORE * UTC_DAY_MS;
            row.end_mono_ms = Some(row.start_mono_ms + 1000);
        } else {
            row.start_utc_ms = origin;
            row.end_utc_ms = Some(origin + 2000);
            row.start_mono_ms = 0;
            row.end_mono_ms = Some(2000);
        }
        diesel::update(intervals::table.filter(intervals::id.eq(Some(id))))
            .set(row.clone())
            .execute(&mut fixture.store.writer)
            .expect("fact boundaries");
    }
    let ranking = fixture.document_ranking();
    let detail = fixture.document_detail(ranking.detail_request(0));
    let daily = detail.daily;
    assert_eq!(daily.iter().map(|day| day.active_ms).sum::<i64>(), 3000);
    for day in daily {
        let request = quartz_schema::query::QueryDayRequest {
            local_date: day.local_date,
        };
        let QueryResponse::Day(page) = fixture.run(QueryRequest::Day(request)).expect("day") else {
            panic!("day")
        };
        let active_ms: i64 = page
            .documents
            .iter()
            .map(|document| document.active_ms)
            .sum();
        assert_eq!(day.active_ms, active_ms, "date {}", day.local_date);
    }
}

#[test]
fn document_details_validate_versions_in_the_entire_original_timeline_range() {
    let mut fixture = QueryFixture::new(1);
    let QueryRequest::Timeline(mut timeline) = fixture.request_timeline() else {
        panic!("timeline")
    };
    timeline.start_utc_ms = fixture.start - 7 * UTC_DAY_MS;
    timeline.end_utc_ms = fixture.start + UTC_DAY_MS;
    let QueryResponse::Timeline(page) = fixture
        .run(QueryRequest::Timeline(timeline))
        .expect("eight-day timeline")
    else {
        panic!("timeline")
    };
    let document_ref = page
        .segments
        .iter()
        .find_map(|segment| segment.document_ref.clone())
        .expect("visible document");
    let request = quartz_schema::query::QueryEntityDetailRequest {
        entity: quartz_schema::query::DetailEntity::Document { document_ref },
        local_date: FIXTURE_DATE.parse().expect("date"),
        reference_range: page.reference_range,
    };
    let detail = fixture.document_detail(request.clone());
    assert_eq!(detail.daily.last().expect("selected day").active_ms, 1000);
    diesel::insert_into(crate::store::schema::data_day_versions::table)
        .values(crate::store::rows::DataDayVersionsRow {
            source: enums::DataSource::Intervals,
            utc_date: (fixture.start - 7 * UTC_DAY_MS).div_euclid(UTC_DAY_MS),
            version: 1,
        })
        .execute(&mut fixture.store.writer)
        .expect("version outside detail within reference");
    assert_eq!(
        fixture
            .run(QueryRequest::EntityDetail(request))
            .expect_err("original reference inputs changed")
            .kind(),
        DataErrorKind::StaleDocumentRef
    );
}

#[test]
fn empty_unknown_and_workspace_only_extractions_are_excluded_from_rankings() {
    let mut fixture = QueryFixture::new(4);
    fixture.use_document_app();
    fixture.replace_document_title(1, "");
    fixture.replace_document_title(2, "Quartz (Workspace) - Visual Studio Code");
    diesel::update(intervals::table.filter(intervals::id.eq(Some(3_i64))))
        .set(intervals::title_id.eq(None::<i64>))
        .execute(&mut fixture.store.writer)
        .expect("unavailable title");
    let ranking = fixture.document_ranking();
    assert_eq!(ranking.applications[0].active_ms, 4000);
    assert_eq!(ranking.documents.len(), 1);
    assert_eq!(ranking.documents[0].active_ms, 1000);
}

impl QueryFixture {
    fn unclassified_request(
        &self,
        group_by: quartz_schema::query::UnclassifiedGroupBy,
    ) -> quartz_schema::query::QueryUnclassifiedRequest {
        let start_date: quartz_schema::topic::LocalDate = FIXTURE_DATE.parse().expect("date");
        quartz_schema::query::QueryUnclassifiedRequest {
            start_date,
            end_date: start_date.tomorrow().expect("next date"),
            group_by,
            search: None,
        }
    }
    fn unclassified(
        &mut self,
        request: quartz_schema::query::QueryUnclassifiedRequest,
    ) -> quartz_schema::query::QueryUnclassifiedResponse {
        let response = self
            .run(QueryRequest::Unclassified(request))
            .expect("unclassified query");
        assert!(
            serde_json::to_vec(&response).expect("wire").len()
                <= crate::store::test_support::QUERY_LIMITS.max_document_reference_bytes
        );
        let QueryResponse::Unclassified(page) = response else {
            panic!("unclassified response")
        };
        page
    }
    fn unclassified_metric(&mut self) -> i64 {
        let request = self.request_day();
        let QueryResponse::Day(day) = self.run(request).expect("day") else {
            panic!("day response")
        };
        day.metrics.unclassified_ms
    }
}
#[test]
fn unclassified_groups_equal_day_metric_with_apps_and_omit_entityless_active_time() {
    use quartz_schema::{BuiltinCategory, annotations::AnnotationKind, query::UnclassifiedGroupBy};
    let mut fixture = QueryFixture::new(4);
    fixture.mask_idle(500, 750);
    fixture.annotate(
        1,
        AnnotationKind::CategoryOverride,
        1000,
        2000,
        Some(BuiltinCategory::Learning),
    );
    fixture.annotate(2, AnnotationKind::ActiveOverride, 500, 750, None);
    fixture.annotate(3, AnnotationKind::Note, 0, 500, None);
    let request = fixture.unclassified_request(UnclassifiedGroupBy::App);
    let page = fixture.unclassified(request);
    assert_eq!(
        page.items.len(),
        3,
        "the classified app is removed; note and unclassified active override remain"
    );
    let grouped_ms: i64 = page.items.iter().map(|item| item.active_ms).sum();
    assert_eq!(grouped_ms, 3000);
    assert_eq!(
        grouped_ms,
        fixture.unclassified_metric(),
        "without search, every unclassified active slice with a visible app contributes exactly once"
    );
    fixture.mask_idle(3000, 4000);
    fixture.annotate(4, AnnotationKind::OfflineActivity, 3000, 4000, None);
    let request = fixture.unclassified_request(UnclassifiedGroupBy::App);
    let page = fixture.unclassified(request);
    let grouped_ms: i64 = page.items.iter().map(|item| item.active_ms).sum();
    assert_eq!(grouped_ms, 2000);
    assert_eq!(
        fixture.unclassified_metric() - grouped_ms,
        1000,
        "entityless offline time is the exact omitted duration"
    );
    let request = fixture.unclassified_request(UnclassifiedGroupBy::Document);
    let documents = fixture.unclassified(request);
    assert_eq!(
        documents
            .items
            .iter()
            .map(|item| item.active_ms)
            .sum::<i64>(),
        grouped_ms,
        "these captured facts all have document identities"
    );
    fixture.replace_document_title(1, "");
    let request = fixture.unclassified_request(UnclassifiedGroupBy::Document);
    let documents = fixture.unclassified(request);
    let document_ms: i64 = documents.items.iter().map(|item| item.active_ms).sum();
    assert_eq!(document_ms, 1000);
    assert!(document_ms <= grouped_ms && grouped_ms <= fixture.unclassified_metric());
}
#[test]
fn unclassified_privacy_hides_stored_titles_and_excluded_apps_from_search_and_groups() {
    use quartz_schema::query::{UnclassifiedGroupBy, WorkEntity};
    let mut fixture = QueryFixture::new(3);
    diesel::update(intervals::table.filter(intervals::id.eq(Some(1_i64))))
        .set(intervals::capture_level.eq(enums::CaptureLevel::Excluded.code()))
        .execute(&mut fixture.store.writer)
        .expect("excluded");
    diesel::update(intervals::table.filter(intervals::id.eq(Some(2_i64))))
        .set(intervals::capture_level.eq(enums::CaptureLevel::TitleHidden.code()))
        .execute(&mut fixture.store.writer)
        .expect("hidden title");
    fixture.replace_document_title(3, "");
    let request = fixture.unclassified_request(UnclassifiedGroupBy::App);
    let page = fixture.unclassified(request);
    assert_eq!(page.items.len(), 2);
    assert!(matches!(
        page.items[0].entity,
        WorkEntity::App {
            id: quartz_schema::query::ApplicationId(2),
            ..
        }
    ));
    let wire = serde_json::to_string(&page).expect("wire");
    assert!(!wire.contains("private title fixture"));
    assert!(!wire.contains("Application 1"));
    for grouping in [UnclassifiedGroupBy::App, UnclassifiedGroupBy::Document] {
        let mut request = fixture.unclassified_request(grouping);
        request.search = Some("private title fixture".into());
        assert!(
            fixture.unclassified(request).items.is_empty(),
            "hidden fields never match"
        );
    }
    let request = fixture.unclassified_request(UnclassifiedGroupBy::Document);
    assert!(
        fixture.unclassified(request).items.is_empty(),
        "TitleHidden and empty titles have no document group"
    );
}
#[test]
fn unclassified_filters_before_capping_sets_truncated_and_matches_segment_document_refs() {
    use quartz_schema::query::{UNCLASSIFIED_MAX_ITEMS, UnclassifiedGroupBy, WorkEntity};
    let mut fixture = QueryFixture::new(1000);
    for grouping in [UnclassifiedGroupBy::App, UnclassifiedGroupBy::Document] {
        let mut request = fixture.unclassified_request(grouping);
        let response = fixture.unclassified(request.clone());
        let reference_range = response.reference_range.expect("reference range");
        assert_eq!(reference_range.start_utc_ms, fixture.start);
        assert!(response.truncated);
        assert_eq!(response.items.len(), UNCLASSIFIED_MAX_ITEMS);
        for (index, item) in response.items.iter().enumerate() {
            let app = match &item.entity {
                WorkEntity::App { id, .. } => *id,
                WorkEntity::Document {
                    app, document_ref, ..
                } => {
                    if index == 0 || index == response.items.len() - 1 {
                        let raw_request = QueryRequest::SegmentDetail(
                            quartz_schema::query::QuerySegmentDetailRequest {
                                start_utc_ms: reference_range.start_utc_ms,
                                end_utc_ms: reference_range.end_utc_ms,
                                app: Some(*app),
                                window_instance: None,
                            },
                        );
                        let QueryResponse::SegmentDetail(raw) =
                            fixture.run(raw_request).expect("same range raw projection")
                        else {
                            panic!("raw response")
                        };
                        assert_eq!(raw.versions, response.versions);
                        assert!(
                            raw.intervals
                                .iter()
                                .any(|segment| segment.document_ref.as_ref() == Some(document_ref)),
                            "document references agree across queries over the same range"
                        );
                    }
                    *app
                }
                WorkEntity::Website { .. } => panic!("application or document grouping"),
            };
            assert_eq!(app.0, i64::try_from(index).expect("index") + 1);
        }
        request.search = Some("Application 1".into());
        let filtered = fixture.unclassified(request);
        assert!(!filtered.truncated, "filter applied before the item cap");
        assert_eq!(filtered.items.len(), 112);
    }
}
#[test]
fn unclassified_folds_multiple_days_and_binds_the_entire_request_range() {
    use quartz_schema::query::UnclassifiedGroupBy;
    let mut fixture = QueryFixture::new(2);
    let tomorrow = fixture.start + UTC_DAY_MS;
    diesel::update(capture_runs::table)
        .set(capture_runs::ended_utc_ms.eq(Some(tomorrow + UTC_DAY_MS)))
        .execute(&mut fixture.store.writer)
        .expect("run end");
    diesel::update(clock_segments::table)
        .set(clock_segments::end_utc_ms.eq(Some(tomorrow + UTC_DAY_MS)))
        .execute(&mut fixture.store.writer)
        .expect("clock end");
    diesel::update(clock_segments::table)
        .set(clock_segments::end_mono_ms.eq(Some(2 * UTC_DAY_MS)))
        .execute(&mut fixture.store.writer)
        .expect("clock duration");
    let mut row = intervals::table
        .filter(intervals::id.eq(Some(2_i64)))
        .select(crate::store::rows::IntervalsRow::as_select())
        .first::<crate::store::rows::IntervalsRow>(&mut fixture.store.writer)
        .expect("second fact");
    row.start_utc_ms = tomorrow;
    row.end_utc_ms = Some(tomorrow + 1000);
    row.start_mono_ms = UTC_DAY_MS;
    row.end_mono_ms = Some(UTC_DAY_MS + 1000);
    row.app_id = Some(1);
    diesel::update(intervals::table.filter(intervals::id.eq(Some(2_i64))))
        .set(row.clone())
        .execute(&mut fixture.store.writer)
        .expect("next-day fact");
    let mut request = fixture.unclassified_request(UnclassifiedGroupBy::Document);
    request.end_date = request.end_date.tomorrow().expect("two days");
    let page = fixture.unclassified(request.clone());
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].active_ms, 2000);
    assert_eq!(page.items[0].sample_ranges.len(), 2);
    assert_eq!(page.items[0].sample_ranges[1].start_utc_ms, tomorrow);
    assert_eq!(
        page.reference_range.expect("range").end_utc_ms,
        tomorrow + UTC_DAY_MS
    );
    let mut sum = 0;
    for date in [
        request.start_date,
        request.start_date.tomorrow().expect("tomorrow"),
    ] {
        let QueryResponse::Day(day) = fixture
            .run(QueryRequest::Day(quartz_schema::query::QueryDayRequest {
                local_date: date,
            }))
            .expect("daily baseline")
        else {
            panic!("day")
        };
        sum += day.metrics.unclassified_ms;
    }
    assert_eq!(page.items[0].active_ms, sum);
    let next_day = tomorrow.div_euclid(UTC_DAY_MS);
    diesel::insert_into(crate::store::schema::data_day_versions::table)
        .values(crate::store::rows::DataDayVersionsRow {
            source: enums::DataSource::Intervals,
            utc_date: next_day,
            version: 1,
        })
        .execute(&mut fixture.store.writer)
        .expect("later input version");
    let updated = fixture.unclassified(request);
    assert_ne!(page.versions, updated.versions);
}
#[test]
fn unclassified_invalid_dates_and_search_return_bad_request_and_restore_the_reader() {
    use quartz_schema::query::UnclassifiedGroupBy;
    let mut fixture = QueryFixture::new(1);
    let mut request = fixture.unclassified_request(UnclassifiedGroupBy::App);
    request.end_date = request.start_date;
    assert_eq!(
        fixture
            .run(QueryRequest::Unclassified(request.clone()))
            .expect_err("empty range")
            .kind(),
        DataErrorKind::BadRequest
    );
    request.end_date = "2026-01-04".parse().expect("date");
    assert_eq!(
        fixture
            .run(QueryRequest::Unclassified(request.clone()))
            .expect_err("too many logical days")
            .kind(),
        DataErrorKind::BadRequest
    );
    request.end_date = request.start_date.tomorrow().expect("date");
    request.search = Some("界".repeat(quartz_schema::query::UNCLASSIFIED_MAX_SEARCH_SCALARS + 1));
    assert_eq!(
        fixture
            .run(QueryRequest::Unclassified(request))
            .expect_err("search bound")
            .kind(),
        DataErrorKind::BadRequest
    );
    let request = fixture.unclassified_request(UnclassifiedGroupBy::App);
    assert_eq!(fixture.unclassified(request).items.len(), 1);
}

#[test]
fn unclassified_document_ties_use_canonical_identity_and_distinguish_null_and_empty() {
    use quartz_schema::query::{UnclassifiedGroupBy, WorkEntity};
    let mut fixture = QueryFixture::new(5);
    diesel::update(intervals::table)
        .set(intervals::app_id.eq(Some(1_i64)))
        .execute(&mut fixture.store.writer)
        .expect("same app");
    fixture.install_document_rules("format='quartz-rules/1'\n[set]\nkey='user.document-tests'\nkind='extraction'\nname='Parts'\n[[rule]]\nid='parts'\nlabel='Parts'\napp=[{field='app.exe_name',op='regex',value='.*'}]\npattern='\\A(?P<document>[^|]+)(?:\\|(?P<project>[^|]*))?(?:\\|(?P<profile>[^|]*))?\\z'".into());
    for (index, title) in [
        "main.rs||",
        "main.rs|",
        "main.rs",
        "cafe\u{301}.rs",
        "café.rs",
    ]
    .iter()
    .enumerate()
    {
        fixture.replace_document_title(i64::try_from(index).expect("index") + 1, title);
    }
    let request = fixture.unclassified_request(UnclassifiedGroupBy::Document);
    let page = fixture.unclassified(request);
    assert_eq!(page.items.len(), 4);
    assert_eq!(page.items[0].active_ms, 2000);
    let WorkEntity::Document { document, .. } = &page.items[0].entity else {
        panic!("document")
    };
    assert_eq!(document, "café.rs");
    for (index, item) in page.items.iter().enumerate().skip(1) {
        let WorkEntity::Document {
            document,
            project,
            profile,
            ..
        } = &item.entity
        else {
            panic!("document")
        };
        assert_eq!(document, "main.rs");
        assert_eq!(project.as_deref(), if index == 1 { None } else { Some("") });
        assert_eq!(profile.as_deref(), if index == 3 { Some("") } else { None });
    }
}
#[test]
fn unclassified_uses_final_rule_classification_and_classified_active_overrides() {
    use quartz_schema::{BuiltinCategory, annotations::AnnotationKind, query::UnclassifiedGroupBy};
    let mut fixture = QueryFixture::new(3);
    diesel::update(applications::table.filter(applications::id.eq(Some(1_i64))))
        .set(applications::exe_name.eq("code.exe"))
        .execute(&mut fixture.store.writer)
        .expect("classified editor");
    fixture.mask_idle(1000, 2000);
    fixture.annotate(
        1,
        AnnotationKind::ActiveOverride,
        1000,
        2000,
        Some(BuiltinCategory::Learning),
    );
    let request = fixture.unclassified_request(UnclassifiedGroupBy::App);
    let page = fixture.unclassified(request);
    assert_eq!(
        page.items.len(),
        1,
        "rule and manual classification both remove active work"
    );
    assert_eq!(page.items[0].active_ms, 1000);
    assert_eq!(fixture.unclassified_metric(), 1000);
}
#[test]
fn unclassified_returns_effective_day_offset_and_updates_versions_after_offset_changes() {
    use quartz_schema::query::UnclassifiedGroupBy;
    let mut fixture = QueryFixture::new(1);
    let request = fixture.unclassified_request(UnclassifiedGroupBy::App);
    let before = fixture.unclassified(request.clone());
    fixture
        .store
        .test_day_offset_write(240)
        .expect("day offset");
    let after = fixture.unclassified(request);
    assert_ne!(before.versions, after.versions);
    assert_eq!(after.day_start_offset_min, 240);
    assert!(!after.time_zone.is_empty());
    let expected = crate::query::calendar::DayCalendar::new(
        FIXTURE_DATE.parse().expect("date"),
        DayStartOffset::try_from(240).expect("offset"),
    )
    .expect("offset calendar");
    let range = after.reference_range.expect("first range");
    assert_eq!(range.start_utc_ms, expected.range.start);
    assert_eq!(range.end_utc_ms, expected.range.end);
    assert!(
        after.items.is_empty(),
        "midnight fixture falls before the shifted day start"
    );
}

impl QueryFixture {
    fn range_request(
        &self,
        bucket: quartz_schema::query::RangeBucket,
    ) -> quartz_schema::query::QueryRangeRequest {
        let start_date: quartz_schema::topic::LocalDate = FIXTURE_DATE.parse().expect("date");
        quartz_schema::query::QueryRangeRequest {
            start_date,
            end_date: start_date.tomorrow().expect("end"),
            bucket,
            dimensions: vec![
                quartz_schema::query::RangeDimension::Category,
                quartz_schema::query::RangeDimension::App,
                quartz_schema::query::RangeDimension::Document,
            ],
        }
    }
    fn range_page(
        &mut self,
        request: quartz_schema::query::QueryRangeRequest,
    ) -> quartz_schema::query::QueryRangeResponse {
        let response = self.run(QueryRequest::Range(request)).expect("range query");
        assert!(
            serde_json::to_vec(&response).expect("wire").len()
                <= crate::store::test_support::QUERY_LIMITS.max_document_reference_bytes
        );
        let QueryResponse::Range(page) = response else {
            panic!("range response")
        };
        page
    }
    fn run_in_zone(
        &mut self,
        request: QueryRequest,
        zone: jiff::tz::TimeZone,
    ) -> Result<QueryResponse, RunQueryError> {
        let mut reader = self.store.take_query_reader();
        match QueryJob::start_in_zone(
            crate::store::test_support::QUERY_LIMITS,
            &mut reader,
            request,
            self.rules(),
            zone,
            || Ok(quartz_schema::state::Weekday::Monday),
        ) {
            Ok(job) => {
                let completed = job.run_measured()?;
                self.store.return_query_reader(completed.reader);
                Ok(completed.response)
            }
            Err(error) => {
                self.store
                    .return_query_reader(reader.expect("restored reader"));
                Err(error)
            }
        }
    }
    fn set_first_weekday(&mut self, first: quartz_schema::settings::FirstDayOfWeekSetting) {
        crate::store::settings::Settings::new(&mut self.store.writer)
            .update_ui(&crate::store::SettingsPatch {
                first_day_of_week: Some(first),
                ..Default::default()
            })
            .expect("weekday setting");
    }
}
#[test]
fn range_rejects_empty_duplicate_dimensions_and_invalid_dates_as_bad_request() {
    use quartz_schema::query::{RangeBucket, RangeDimension};
    let mut fixture = QueryFixture::new(1);
    let original = fixture.range_request(RangeBucket::Day);
    let mut invalid = Vec::new();
    for dimensions in [vec![], vec![RangeDimension::App, RangeDimension::App]] {
        let mut request = original.clone();
        request.dimensions = dimensions;
        invalid.push(request);
    }
    for end in ["2025-01-02", "2025-01-01", "2026-01-04"] {
        let mut request = original.clone();
        request.end_date = end.parse().expect("end");
        invalid.push(request);
    }
    for request in invalid {
        assert_eq!(
            fixture
                .run(QueryRequest::Range(request))
                .expect_err("invalid range")
                .kind(),
            DataErrorKind::BadRequest
        );
    }
    assert_eq!(fixture.range_page(original).buckets.len(), 1);
}
#[test]
fn range_privacy_and_offline_activity_match_day_metrics_and_rankings() {
    use quartz_schema::{
        annotations::AnnotationKind,
        query::{RangeBucket, RangeDimension, RangeEntity, WorkEntity},
    };
    for level in [
        enums::CaptureLevel::Full,
        enums::CaptureLevel::TitleHidden,
        enums::CaptureLevel::Excluded,
    ] {
        let mut fixture = QueryFixture::new(4);
        fixture.mask_idle(500, 750);
        fixture.annotate(
            1,
            AnnotationKind::OfflineActivity,
            500,
            750,
            Some(quartz_schema::BuiltinCategory::Learning),
        );
        fixture.annotate(
            2,
            AnnotationKind::CategoryOverride,
            1000,
            2000,
            Some(quartz_schema::BuiltinCategory::Development),
        );
        fixture.redact_titles(level);
        let request = fixture.range_request(RangeBucket::Day);
        let page = fixture.range_page(request);
        let bucket = &page.buckets[0];
        let day_request = fixture.request_day();
        let QueryResponse::Day(day) = fixture.run(day_request).expect("day") else {
            panic!("day")
        };
        assert_eq!(bucket.active_ms, day.metrics.active_ms);
        let app_groups: Vec<_> = bucket
            .groups
            .iter()
            .filter(|group| group.dimension == RangeDimension::App)
            .collect();
        assert_eq!(app_groups.len(), day.applications.len());
        for (group, app) in app_groups.iter().zip(day.applications) {
            assert_eq!(group.active_ms, app.active_ms);
            assert!(
                matches!(&group.entity, RangeEntity::Work(WorkEntity::App {id, ..}) if *id == app.app.id)
            );
        }
        let documents: Vec<_> = bucket
            .groups
            .iter()
            .filter(|group| group.dimension == RangeDimension::Document)
            .collect();
        if level != enums::CaptureLevel::Full {
            assert!(documents.is_empty());
        }
        let category_ms: i64 = bucket
            .groups
            .iter()
            .filter(|group| group.dimension == RangeDimension::Category)
            .map(|group| group.active_ms)
            .sum();
        assert_eq!(category_ms, bucket.active_ms);
        let wire = serde_json::to_string(&page).expect("wire");
        if level != enums::CaptureLevel::Full {
            assert!(!wire.contains("private title fixture"));
        }
        if level == enums::CaptureLevel::Excluded {
            assert!(!wire.contains("Application"));
        }
    }
}

fn range_entity_key(entity: &quartz_schema::query::RangeEntity) -> String {
    let mut value = serde_json::to_value(entity).expect("entity");
    value
        .as_object_mut()
        .expect("object")
        .remove("document_ref");
    serde_json::to_string(&value).expect("identity")
}
#[test]
fn range_every_dimension_equals_sum_of_days_across_clock_changes_and_day_offsets() {
    use quartz_schema::query::{
        CategoryEntity, RangeBucket, RangeDimension, RangeEntity, RangeGroup, WorkEntity,
    };
    let mut fixture = QueryFixture::new(8);
    fixture.store.test_day_offset_write(240).expect("offset");
    fixture.set_first_weekday(quartz_schema::settings::FirstDayOfWeekSetting::Sunday);
    let end = fixture.start + 9 * UTC_DAY_MS;
    diesel::update(capture_runs::table)
        .set(capture_runs::ended_utc_ms.eq(Some(end)))
        .execute(&mut fixture.store.writer)
        .expect("run");
    diesel::update(clock_segments::table)
        .set((
            clock_segments::end_utc_ms.eq(Some(end)),
            clock_segments::end_mono_ms.eq(Some(9 * UTC_DAY_MS)),
        ))
        .execute(&mut fixture.store.writer)
        .expect("clock");
    for id in 1..=8_i64 {
        let start = (id - 1) * UTC_DAY_MS + 5 * 3_600_000;
        diesel::update(intervals::table.filter(intervals::id.eq(Some(id))))
            .set((
                intervals::start_utc_ms.eq(fixture.start + start),
                intervals::end_utc_ms.eq(Some(fixture.start + start + 1000)),
                intervals::start_mono_ms.eq(start),
                intervals::end_mono_ms.eq(Some(start + 1000)),
            ))
            .execute(&mut fixture.store.writer)
            .expect("spread facts");
    }
    // A second clock segment revisits the same UTC interval with a different monotonic slope.
    let mut clock = clock_segments::table
        .select(crate::store::rows::ClockSegmentsRow::as_select())
        .first::<crate::store::rows::ClockSegmentsRow>(&mut fixture.store.writer)
        .expect("clock");
    clock.id = Some(2);
    clock.start_utc_ms = fixture.start + 5 * 3_600_000;
    clock.start_mono_ms = 10 * UTC_DAY_MS;
    clock.end_utc_ms = Some(clock.start_utc_ms + 1000);
    clock.end_mono_ms = Some(clock.start_mono_ms + 2000);
    diesel::insert_into(clock_segments::table)
        .values(clock.clone())
        .execute(&mut fixture.store.writer)
        .expect("repeated UTC clock");
    diesel::update(intervals::table.filter(intervals::id.eq(Some(8_i64))))
        .set((
            intervals::clock_segment_id.eq(2_i64),
            intervals::start_utc_ms.eq(clock.start_utc_ms),
            intervals::end_utc_ms.eq(clock.end_utc_ms),
            intervals::start_mono_ms.eq(clock.start_mono_ms),
            intervals::end_mono_ms.eq(clock.end_mono_ms),
            intervals::duration_ms.eq(Some(2000_i64)),
        ))
        .execute(&mut fixture.store.writer)
        .expect("repeated UTC fact");
    fixture.mask_idle(5 * 3_600_000 + 100, 5 * 3_600_000 + 300);
    fixture.annotate(
        1,
        quartz_schema::annotations::AnnotationKind::OfflineActivity,
        5 * 3_600_000 + 100,
        5 * 3_600_000 + 300,
        Some(quartz_schema::BuiltinCategory::Learning),
    );
    let mut request = fixture.range_request(RangeBucket::Day);
    request.end_date = request
        .start_date
        .checked_add(jiff::Span::new().days(9))
        .expect("end");
    let day_range = fixture.range_page(request.clone());
    assert_eq!(day_range.buckets.len(), 9);
    let mut expected_total = 0;
    let mut expected_groups = std::collections::BTreeMap::<String, i64>::new();
    for bucket in day_range.buckets {
        let day_request = quartz_schema::query::QueryDayRequest {
            local_date: bucket.start_date,
        };
        let mut daily_groups = std::collections::BTreeMap::<String, i64>::new();
        let QueryResponse::Day(day) = fixture
            .run(QueryRequest::Day(day_request))
            .expect("daily baseline")
        else {
            panic!("day")
        };
        assert_eq!(bucket.active_ms, day.metrics.active_ms);
        expected_total += day.metrics.active_ms;
        for hour in day.hours {
            for category in hour
                .categories
                .into_iter()
                .filter(|category| category.duration_ms > 0)
            {
                let key = range_entity_key(&RangeEntity::Category(CategoryEntity::Category {
                    category: category.category,
                }));
                *daily_groups.entry(key).or_default() += category.duration_ms;
            }
        }
        for app in day.applications {
            let key = range_entity_key(&RangeEntity::Work(WorkEntity::App {
                id: app.app.id,
                exe_name: app.app.exe_name,
                display_name: app.app.display_name,
            }));
            *daily_groups.entry(key).or_default() += app.active_ms;
        }
        for document in day.documents {
            let key = range_entity_key(&RangeEntity::Work(WorkEntity::Document {
                document_ref: document.document_ref,
                app: document.app,
                document: document.document,
                project: document.project,
                profile: document.profile,
            }));
            *daily_groups.entry(key).or_default() += document.active_ms;
        }
        let actual: std::collections::BTreeMap<_, _> = bucket
            .groups
            .iter()
            .map(|group| (range_entity_key(&group.entity), group.active_ms))
            .collect();
        assert_eq!(actual, daily_groups, "day {}", bucket.start_date);
        for group in bucket.groups {
            *expected_groups
                .entry(range_entity_key(&group.entity))
                .or_default() += group.active_ms;
        }
    }
    request.bucket = RangeBucket::Week;
    let page = fixture.range_page(request.clone());
    assert_eq!(
        page.buckets.first().expect("first").start_date,
        request.start_date
    );
    assert_eq!(
        page.buckets.last().expect("last").end_date,
        request.end_date
    );
    assert!(
        page.buckets
            .iter()
            .skip(1)
            .all(|bucket| bucket.start_date.weekday() == jiff::civil::Weekday::Sunday)
    );
    assert_eq!(
        page.buckets
            .iter()
            .map(|bucket| bucket.active_ms)
            .sum::<i64>(),
        expected_total
    );
    let mut actual = std::collections::BTreeMap::<String, i64>::new();
    for RangeGroup {
        entity, active_ms, ..
    } in page.buckets.into_iter().flat_map(|bucket| bucket.groups)
    {
        *actual.entry(range_entity_key(&entity)).or_default() += active_ms;
    }
    assert_eq!(actual, expected_groups);
    // Requesting one dimension preserves its result and the same denominator.
    request.bucket = RangeBucket::Day;
    for dimension in [
        RangeDimension::Category,
        RangeDimension::App,
        RangeDimension::Document,
    ] {
        request.dimensions = vec![dimension];
        let page = fixture.range_page(request.clone());
        assert_eq!(
            page.buckets
                .iter()
                .map(|bucket| bucket.active_ms)
                .sum::<i64>(),
            expected_total
        );
        assert!(
            page.buckets
                .iter()
                .flat_map(|bucket| &bucket.groups)
                .all(|group| group.dimension == dimension)
        );
    }
}
#[test]
fn range_and_unclassified_document_refs_round_trip_across_a_366_day_dst_range() {
    use quartz_schema::query::{
        DetailEntity, QueryEntityDetailRequest, RangeBucket, RangeDimension, RangeEntity,
        WorkEntity,
    };
    let mut fixture = QueryFixture::new(1);
    fixture.store.test_day_offset_write(240).expect("offset");
    fixture.set_first_weekday(quartz_schema::settings::FirstDayOfWeekSetting::Sunday);
    let zone = jiff::tz::TimeZone::get("America/Los_Angeles").expect("zone");
    let mut request = fixture.range_request(RangeBucket::Week);
    request.start_date = "2024-11-01".parse().expect("start");
    request.end_date = "2025-11-02".parse().expect("end");
    request.dimensions = vec![RangeDimension::Document];
    let unclassified = quartz_schema::query::QueryUnclassifiedRequest {
        start_date: request.start_date,
        end_date: request.end_date,
        group_by: quartz_schema::query::UnclassifiedGroupBy::Document,
        search: None,
    };
    for query in [
        QueryRequest::Range(request),
        QueryRequest::Unclassified(unclassified),
    ] {
        let response = fixture
            .run_in_zone(query, zone.clone())
            .expect("366 logical days");
        struct IssuedDocument {
            reference_range: quartz_schema::query::ReferenceRange,
            document_ref: quartz_schema::query::DocumentRef,
        }
        let issued = match response {
            QueryResponse::Range(page) => {
                let entity = page
                    .buckets
                    .into_iter()
                    .flat_map(|bucket| bucket.groups)
                    .find_map(|group| match group.entity {
                        RangeEntity::Work(WorkEntity::Document { document_ref, .. }) => {
                            Some(document_ref)
                        }
                        _ => None,
                    })
                    .expect("document");
                IssuedDocument {
                    reference_range: page.reference_range.expect("range"),
                    document_ref: entity,
                }
            }
            QueryResponse::Unclassified(page) => {
                let WorkEntity::Document { document_ref, .. } =
                    page.items.into_iter().next().expect("item").entity
                else {
                    panic!("document")
                };
                IssuedDocument {
                    reference_range: page.reference_range.expect("range"),
                    document_ref,
                }
            }
            _ => panic!("group query"),
        };
        let reference_range = issued.reference_range;
        assert_eq!(
            reference_range.end_utc_ms - reference_range.start_utc_ms,
            366 * UTC_DAY_MS + 3_600_000
        );
        let detail = QueryEntityDetailRequest {
            entity: DetailEntity::Document {
                document_ref: issued.document_ref,
            },
            reference_range: Some(reference_range),
            local_date: "2025-01-07".parse().expect("detail date"),
        };
        let QueryResponse::EntityDetail(page) = fixture
            .run_in_zone(QueryRequest::EntityDetail(detail.clone()), zone.clone())
            .expect("document round trip")
        else {
            panic!("detail")
        };
        assert_eq!(
            page.daily.iter().map(|day| day.active_ms).sum::<i64>(),
            1000
        );
        let mut invalid = detail;
        invalid.reference_range.as_mut().expect("range").end_utc_ms =
            reference_range.start_utc_ms + 367 * UTC_DAY_MS + 1;
        assert_eq!(
            fixture
                .run_in_zone(QueryRequest::EntityDetail(invalid), zone.clone())
                .expect_err("reference bound")
                .kind(),
            DataErrorKind::BadRequest
        );
    }
}

#[test]
fn range_dst_day_buckets_equal_day_queries_with_a_four_hour_start_offset() {
    use crate::query::calendar::DayCalendar;
    use quartz_schema::query::{QueryDayRequest, RangeBucket};
    struct Case {
        start: &'static str,
        end: &'static str,
        hours: i64,
    }
    let zone = jiff::tz::TimeZone::get("America/Los_Angeles").expect("zone");
    for case in [
        Case {
            start: "2026-03-07",
            end: "2026-03-09",
            hours: 47,
        },
        Case {
            start: "2026-10-31",
            end: "2026-11-02",
            hours: 49,
        },
    ] {
        let mut fixture = QueryFixture::new(1);
        fixture.store.test_day_offset_write(240).expect("offset");
        let offset = DayStartOffset::try_from(240).expect("offset");
        let start_date = case.start.parse().expect("date");
        let end_date: quartz_schema::topic::LocalDate = case.end.parse().expect("date");
        let start = DayCalendar::in_zone(start_date, offset, zone.clone())
            .expect("start")
            .range
            .start;
        let end = DayCalendar::in_zone(
            end_date.yesterday().expect("last date"),
            offset,
            zone.clone(),
        )
        .expect("end")
        .range
        .end;
        let duration = end - start;
        diesel::update(capture_runs::table)
            .set((
                capture_runs::started_utc_ms.eq(start),
                capture_runs::ended_utc_ms.eq(Some(end)),
            ))
            .execute(&mut fixture.store.writer)
            .expect("run");
        diesel::update(clock_segments::table)
            .set((
                clock_segments::start_utc_ms.eq(start),
                clock_segments::end_utc_ms.eq(Some(end)),
                clock_segments::end_mono_ms.eq(Some(duration)),
            ))
            .execute(&mut fixture.store.writer)
            .expect("clock");
        // Stored closed facts are at most one UTC day; split the synthetic activity accordingly.
        const FACT_CHUNK_MS: i64 = UTC_DAY_MS / 2;
        let mut fact = intervals::table
            .select(crate::store::rows::IntervalsRow::as_select())
            .first::<crate::store::rows::IntervalsRow>(&mut fixture.store.writer)
            .expect("fact template");
        diesel::delete(intervals::table)
            .execute(&mut fixture.store.writer)
            .expect("replace fact");
        let mut at = start;
        let mut sequence = 0;
        while at < end {
            let next = (at + FACT_CHUNK_MS).min(end);
            sequence += 1;
            fact.id = None;
            fact.sequence = sequence;
            fact.start_utc_ms = at;
            fact.end_utc_ms = Some(next);
            fact.start_mono_ms = at - start;
            fact.end_mono_ms = Some(next - start);
            fact.duration_ms = Some(next - at);
            diesel::insert_into(intervals::table)
                .values(fact.clone())
                .execute(&mut fixture.store.writer)
                .expect("bounded fact");
            at = next;
        }
        let mut request = fixture.range_request(RangeBucket::Day);
        request.start_date = start_date;
        request.end_date = end_date;
        let QueryResponse::Range(page) = fixture
            .run_in_zone(QueryRequest::Range(request), zone.clone())
            .expect("range")
        else {
            panic!("range")
        };
        assert_eq!(page.time_zone, "America/Los_Angeles");
        assert_eq!(page.day_start_offset_min, 240);
        let mut total = 0;
        for bucket in page.buckets {
            let QueryResponse::Day(day) = fixture
                .run_in_zone(
                    QueryRequest::Day(QueryDayRequest {
                        local_date: bucket.start_date,
                    }),
                    zone.clone(),
                )
                .expect("day")
            else {
                panic!("day")
            };
            let active = day.metrics.active_ms;
            assert_eq!(bucket.active_ms, active);
            assert_eq!(bucket.groups.len(), 3);
            assert!(bucket.groups.iter().all(|group| group.active_ms == active));
            total += active;
        }
        assert_eq!(total, case.hours * 3_600_000);
    }
}

#[test]
fn range_caps_groups_per_dimension_and_sets_truncated_while_keeping_totals() {
    use quartz_schema::query::{RANGE_MAX_GROUPS_PER_DIMENSION, RangeBucket};
    let mut fixture = QueryFixture::new(150);
    fixture.set_first_weekday(quartz_schema::settings::FirstDayOfWeekSetting::Sunday);
    let mut request = fixture.range_request(RangeBucket::Week);
    request.end_date = "2025-01-11".parse().expect("clipped end");
    let page = fixture.range_page(request);
    assert!(page.truncated);
    assert_eq!(page.buckets.len(), 2);
    assert_eq!(page.buckets[0].active_ms, 150_000);
    assert_eq!(
        page.buckets[0].groups.len(),
        1 + 2 * RANGE_MAX_GROUPS_PER_DIMENSION
    );
    assert_eq!(page.buckets[1].active_ms, 0);
    assert!(page.buckets[1].groups.is_empty());
}

fn reject_snapshot_rollback(reader: &mut ReadOnlyStore) {
    use libsqlite3_sys as sqlite;
    unsafe extern "C" fn authorize(
        _context: *mut std::ffi::c_void,
        action: std::ffi::c_int,
        argument: *const std::ffi::c_char,
        _second: *const std::ffi::c_char,
        _database: *const std::ffi::c_char,
        _trigger: *const std::ffi::c_char,
    ) -> std::ffi::c_int {
        if action == sqlite::SQLITE_TRANSACTION && !argument.is_null() {
            // SAFETY: SQLite supplies a valid C string for the duration of this callback.
            let operation = unsafe { std::ffi::CStr::from_ptr(argument) };
            if operation.to_bytes() == b"ROLLBACK" {
                return sqlite::SQLITE_DENY;
            }
        }
        sqlite::SQLITE_OK
    }
    // SAFETY: The callback has no borrowed state and changes no Diesel transaction or statement.
    let status = unsafe {
        reader.connection.with_raw_connection(|connection| {
            sqlite::sqlite3_set_authorizer(connection, Some(authorize), std::ptr::null_mut())
        })
    };
    assert_eq!(status, sqlite::SQLITE_OK, "install rollback failure");
}

#[test]
fn preparation_rollback_failure_returns_error_to_owner_and_recovers_reader() {
    let mut fixture = QueryFixture::new(1);
    reject_snapshot_rollback(fixture.store.reader.as_mut().expect("resident reader"));
    let rules = fixture.rules();
    let mut reader = fixture.store.take_query_reader();
    let error = crate::query::QueryJob::start(
        crate::store::test_support::QUERY_LIMITS,
        &mut reader,
        QueryRequest::Annotations(quartz_schema::annotations::QueryAnnotationsRequest {
            start_utc_ms: 1,
            end_utc_ms: 0,
        }),
        rules,
        || Ok(quartz_schema::state::Weekday::Monday),
    )
    .expect_err("rollback failure");
    assert!(matches!(error, RunQueryError::Cleanup { .. }));
    assert_eq!(error.kind(), DataErrorKind::Internal);
    if let Some(reader) = reader {
        fixture.store.return_query_reader(reader);
    }
    let error = error.recover_reader(&mut fixture.store);
    assert!(matches!(error, RunQueryError::Cleanup { .. }));
    assert!(
        fixture.store.reader.is_some(),
        "failed preparation must restore the resident reader"
    );
    fixture
        .run(fixture.request_day())
        .expect("subsequent query succeeds");
}

#[test]
fn facts_convert_a_bounded_batch_per_turn() {
    let mut fixture = QueryFixture::new(1000);
    let mut job = fixture.start(QueryRequest::Facts(
        quartz_schema::query::QueryFactsRequest {
            local_date: FIXTURE_DATE.parse().expect("date"),
            after: None,
            limit: Some(1000),
        },
    ));
    let mut conversions = 0;
    loop {
        crate::store::facts::work::RECORDS.set(0);
        let response = job.advance().expect("advance");
        let count = crate::store::facts::work::RECORDS.get();
        assert!(
            count <= crate::query::FINALIZE_BATCH_RECORDS,
            "one turn converted {count} records"
        );
        conversions += count;
        if response.is_some() {
            break;
        }
    }
    assert!(conversions >= 1000);
    fixture
        .store
        .return_query_reader(job.finish().expect("finish"));
}

#[test]
fn website_sweep_open_row_classifies_only_until_its_confirmed_end() {
    use test_support::WebIntervalEnd;
    let mut fixture = QueryFixture::new(1);
    let now = quartz_domain::capture::UtcInstant::try_from(0).expect("UTC");
    let mut registry =
        crate::rules::registry::RegistryShell::open(&mut fixture.store, now).expect("registry");
    registry.run(&mut fixture.store, now, quartz_domain::rules::registry::RegistryCommand::Apply {
        key: "user.website".parse().expect("key"),
        file: "website.toml".into(),
        text: "format='quartz-rules/1'\n[set]\nkey='user.website'\nkind='classification'\nname='Website'\n[[rule]]\nid='github'\nlabel='GitHub'\ncategory='builtin:learning'\npriority=80\nwhen=[{field='web.domain',op='domain_suffix',value='github.com'}]".into(),
        base_version: 0,
    }).expect("website classification rule");
    fixture.insert_web_interval(1, 1, 0, WebIntervalEnd::Open(400), Some("github.com"));
    let start = fixture.start;
    let active: Vec<_> = collect_timeline(
        &mut fixture,
        QueryRequest::Timeline(quartz_schema::query::QueryTimelineRequest {
            start_utc_ms: start,
            end_utc_ms: start + 1_000,
            detail: quartz_schema::query::TimelineDetail::Raw,
            ms_per_pixel: quartz_schema::query::MillisecondsPerPixel(std::num::NonZeroU64::MIN),
        }),
    )
    .into_iter()
    .filter(|segment| matches!(segment.activity, Activity::Active))
    .collect();
    assert_eq!(active.len(), 2);
    assert_eq!(active[0].end_utc_ms, fixture.start + 400);
    assert_eq!(active[0].duration_ms, 400);
    assert_eq!(active[0].domain.as_deref(), Some("github.com"));
    assert!(
        matches!(&active[0].category, quartz_schema::query::CategoryRef::Classified { category } if category.builtin_key == Some(quartz_schema::BuiltinCategory::Learning))
    );
    assert_eq!(active[1].duration_ms, 600);
    assert_eq!(
        active[1].category,
        quartz_schema::query::CategoryRef::Unclassified
    );
    let QueryResponse::Day(day) = fixture.run(fixture.request_day()).expect("day") else {
        panic!("day response")
    };
    assert_eq!(day.metrics.active_ms, 1_000);
    assert_eq!(day.metrics.unclassified_ms, 600);
    assert_eq!(day.websites[0].active_ms, 400);
}

fn install_web_read_rule(fixture: &mut QueryFixture) -> crate::rules::registry::RegistryShell {
    let now = quartz_domain::capture::UtcInstant::try_from(0).expect("UTC");
    let mut registry =
        crate::rules::registry::RegistryShell::open(&mut fixture.store, now).expect("registry");
    registry.run(&mut fixture.store, now, quartz_domain::rules::registry::RegistryCommand::Apply {
        key: "user.web-read".parse().expect("key"),
        file: "web-read.toml".into(),
        text: "format='quartz-rules/1'\n[set]\nkey='user.web-read'\nkind='classification'\nname='Website'\n[[rule]]\nid='github'\nlabel='GitHub'\ncategory='builtin:learning'\npriority=80\nwhen=[{field='web.domain',op='domain_suffix',value='github.com'}]".into(),
        base_version: 0,
    }).expect("website rule");
    registry
}

fn web_read_requests(fixture: &QueryFixture) -> Vec<QueryRequest> {
    use quartz_schema::query::{
        ApplicationId, DetailEntity, MillisecondsPerPixel, QueryEntityDetailRequest,
        QuerySegmentDetailRequest, QueryTimelineRequest, RangeBucket, TimelineDetail,
        UnclassifiedGroupBy,
    };
    let timeline = QueryTimelineRequest {
        start_utc_ms: fixture.start,
        end_utc_ms: fixture.start + fixture.count * 1_000,
        detail: TimelineDetail::Raw,
        ms_per_pixel: MillisecondsPerPixel(std::num::NonZeroU64::MIN),
    };
    vec![
        fixture.request_day(),
        QueryRequest::Timeline(timeline.clone()),
        QueryRequest::Timeline(QueryTimelineRequest {
            detail: TimelineDetail::Category,
            ..timeline
        }),
        QueryRequest::Range(fixture.range_request(RangeBucket::Day)),
        QueryRequest::Unclassified(fixture.unclassified_request(UnclassifiedGroupBy::App)),
        QueryRequest::EntityDetail(QueryEntityDetailRequest {
            entity: DetailEntity::App {
                id: ApplicationId(1),
            },
            reference_range: None,
            local_date: FIXTURE_DATE.parse().expect("date"),
        }),
        QueryRequest::SegmentDetail(QuerySegmentDetailRequest {
            start_utc_ms: fixture.start,
            end_utc_ms: fixture.start + fixture.count * 1_000,
            app: None,
            window_instance: None,
        }),
    ]
}

fn run_web_read_query(fixture: &mut QueryFixture, request: QueryRequest) -> (QueryResponse, usize) {
    let mut job = fixture.start(request);
    let result = loop {
        let response = job.advance().expect("query batch");
        let batches = job.web_read_batches();
        if let Some(response) = response {
            break (response, batches);
        }
    };
    fixture
        .store
        .return_query_reader(job.finish().expect("finish query"));
    result
}

fn learning_duration(response: &QueryResponse) -> i64 {
    use quartz_schema::{
        BuiltinCategory,
        query::{CategoryEntity, CategoryRef, RangeEntity},
    };
    let is_learning = |category: &CategoryRef| matches!(category, CategoryRef::Classified { category } if category.builtin_key == Some(BuiltinCategory::Learning));
    match response {
        QueryResponse::Day(day) => day
            .hours
            .iter()
            .flat_map(|hour| &hour.categories)
            .filter(|bucket| is_learning(&bucket.category))
            .map(|bucket| bucket.duration_ms)
            .sum(),
        QueryResponse::Timeline(timeline) => timeline
            .segments
            .iter()
            .filter(|segment| is_learning(&segment.category))
            .map(|segment| segment.duration_ms)
            .sum(),
        QueryResponse::SegmentDetail(detail) => detail
            .intervals
            .iter()
            .filter(|segment| is_learning(&segment.category))
            .map(|segment| segment.duration_ms)
            .sum(),
        QueryResponse::Range(range) => range
            .buckets
            .iter()
            .flat_map(|bucket| &bucket.groups)
            .filter(|group| {
                matches!(&group.entity, RangeEntity::Category(CategoryEntity::Category { category }) if is_learning(category))
            })
            .map(|group| group.active_ms)
            .sum(),
        _ => panic!("response has no category durations"),
    }
}

#[test]
fn web_read_queries_share_domain_classification_and_skip_unneeded_reads() {
    use test_support::WebIntervalEnd;
    let mut fixture = QueryFixture::new(2);
    for (interval, start) in [(1, 0), (2, 1_000)] {
        fixture.insert_web_interval(
            1,
            interval,
            start,
            WebIntervalEnd::Closed(start + 400),
            Some("github.com"),
        );
        fixture.insert_web_interval(
            1,
            interval,
            start + 400,
            WebIntervalEnd::Closed(start + 1_000),
            Some("other.example"),
        );
    }
    for request in web_read_requests(&fixture) {
        let display = matches!(
            request,
            QueryRequest::Day(_) | QueryRequest::SegmentDetail(_)
        ) || matches!(&request, QueryRequest::Timeline(request) if request.detail != quartz_schema::query::TimelineDetail::Category);
        let (_, batches) = run_web_read_query(&mut fixture, request);
        assert_eq!(
            batches > 0,
            display,
            "without domain rules only website output reads web rows"
        );
    }
    install_web_read_rule(&mut fixture);
    for request in web_read_requests(&fixture) {
        let (response, batches) = run_web_read_query(&mut fixture, request);
        assert!(batches > 0);
        match &response {
            QueryResponse::Unclassified(page) => assert_eq!(
                page.items.iter().map(|item| item.active_ms).sum::<i64>(),
                1_200
            ),
            QueryResponse::EntityDetail(detail) => assert!(
                detail
                    .rules
                    .iter()
                    .any(|rule| rule.rule.as_str() == "user.web-read/github@1")
            ),
            _ => assert_eq!(learning_duration(&response), 800),
        }
    }
}

#[test]
fn web_read_decision_tracks_effective_rule_enablement() {
    use quartz_domain::rules::{Enablement, registry::RegistryCommand};
    use test_support::WebIntervalEnd;
    let mut fixture = QueryFixture::new(1);
    fixture.insert_web_interval(1, 1, 0, WebIntervalEnd::Closed(1_000), Some("github.com"));
    let mut registry = install_web_read_rule(&mut fixture);
    let QueryRequest::Timeline(mut request) = fixture.request_timeline() else {
        panic!("timeline")
    };
    request.detail = quartz_schema::query::TimelineDetail::Category;
    for (enabled, version) in [(true, 1), (false, 2), (true, 3)] {
        if version > 1 {
            registry
                .run(
                    &mut fixture.store,
                    quartz_domain::capture::UtcInstant::try_from(0).expect("UTC"),
                    RegistryCommand::Toggle {
                        key: "user.web-read".parse().expect("key"),
                        base_version: version - 1,
                        enabled: if enabled {
                            Enablement::Enabled
                        } else {
                            Enablement::Disabled
                        },
                    },
                )
                .expect("toggle rule set");
        }
        let (response, batches) =
            run_web_read_query(&mut fixture, QueryRequest::Timeline(request.clone()));
        assert_eq!(batches > 0, enabled);
        assert_eq!(
            learning_duration(&response),
            if enabled { 1_000 } else { 0 }
        );
    }
}

#[test]
fn web_read_paging_restarts_each_day_without_accumulating_display_rows() {
    use quartz_schema::query::{RangeBucket, UnclassifiedGroupBy};
    use test_support::WebIntervalEnd;
    let mut fixture = QueryFixture::new(2);
    let web_rows = i64::try_from(READ_BATCH_ROWS + 44).expect("web row count");
    let foreground_end = web_rows * 2 + 400;
    diesel::update(intervals::table.filter(intervals::id.eq(1_i64)))
        .set((
            intervals::end_utc_ms.eq(Some(fixture.start + foreground_end)),
            intervals::end_mono_ms.eq(Some(foreground_end)),
            intervals::duration_ms.eq(Some(foreground_end)),
        ))
        .execute(&mut fixture.store.writer)
        .expect("foreground covers every web batch");
    let tomorrow = fixture.start + UTC_DAY_MS;
    diesel::update(capture_runs::table)
        .set(capture_runs::ended_utc_ms.eq(Some(tomorrow + UTC_DAY_MS)))
        .execute(&mut fixture.store.writer)
        .expect("run end");
    diesel::update(clock_segments::table)
        .set((
            clock_segments::end_utc_ms.eq(Some(tomorrow + UTC_DAY_MS)),
            clock_segments::end_mono_ms.eq(Some(2 * UTC_DAY_MS)),
        ))
        .execute(&mut fixture.store.writer)
        .expect("clock end");
    diesel::update(intervals::table.filter(intervals::id.eq(2_i64)))
        .set((
            intervals::app_id.eq(Some(1_i64)),
            intervals::start_utc_ms.eq(tomorrow),
            intervals::end_utc_ms.eq(Some(tomorrow + 1_000)),
            intervals::start_mono_ms.eq(UTC_DAY_MS),
            intervals::end_mono_ms.eq(Some(UTC_DAY_MS + 1_000)),
        ))
        .execute(&mut fixture.store.writer)
        .expect("next-day foreground");
    for index in 0..web_rows {
        fixture.insert_web_interval(
            1,
            1,
            index * 2,
            WebIntervalEnd::Closed(index * 2 + 2),
            Some(if index % 2 == 0 {
                "github.com"
            } else {
                "other.example"
            }),
        );
    }
    fixture.insert_web_interval(
        1,
        2,
        UTC_DAY_MS,
        WebIntervalEnd::Closed(UTC_DAY_MS + 1_000),
        Some("github.com"),
    );
    install_web_read_rule(&mut fixture);
    let mut range = fixture.range_request(RangeBucket::Day);
    range.end_date = range.end_date.tomorrow().expect("two days");
    let (response, batches) = run_web_read_query(&mut fixture, QueryRequest::Range(range));
    assert!(batches >= 7, "both days restart their web scan");
    assert_eq!(learning_duration(&response), web_rows + 1_000);
    let mut unclassified = fixture.unclassified_request(UnclassifiedGroupBy::App);
    unclassified.end_date = unclassified.end_date.tomorrow().expect("two days");
    let (QueryResponse::Unclassified(page), batches) =
        run_web_read_query(&mut fixture, QueryRequest::Unclassified(unclassified))
    else {
        panic!("unclassified")
    };
    assert!(batches >= 7);
    assert_eq!(
        page.items.iter().map(|item| item.active_ms).sum::<i64>(),
        web_rows + 400
    );
}

#[test]
fn web_read_version_change_expires_document_references() {
    let mut fixture = QueryFixture::new(1);
    let QueryResponse::Day(page) = fixture.run(fixture.request_day()).expect("day") else {
        panic!("day")
    };
    let document_ref = page.documents.first().expect("document reference");
    let request = QueryRequest::EntityDetail(quartz_schema::query::QueryEntityDetailRequest {
        entity: quartz_schema::query::DetailEntity::Document {
            document_ref: document_ref.document_ref.clone(),
        },
        local_date: FIXTURE_DATE.parse().expect("date"),
        reference_range: page.reference_range,
    });
    fixture.run(request.clone()).expect("fresh reference");
    fixture.bump_web_version();
    assert_eq!(
        fixture.run(request).expect_err("web input changed").kind(),
        DataErrorKind::StaleDocumentRef
    );
    let QueryResponse::Day(updated) = fixture.run(fixture.request_day()).expect("updated day")
    else {
        panic!("day")
    };
    assert_ne!(page.versions, updated.versions);
}

#[test]
fn websites_sum_across_foreground_pieces_exclude_idle_and_ignore_domainless_rows() {
    use test_support::WebIntervalEnd;

    let mut fixture = QueryFixture::new(2);
    fixture.mask_idle(500, 1_200);
    fixture.insert_web_interval(1, 1, 0, WebIntervalEnd::Closed(600), Some("github.com"));
    fixture.insert_web_interval(1, 1, 600, WebIntervalEnd::Closed(1_000), Some("docs.rs"));
    fixture.insert_web_interval(
        1,
        2,
        1_000,
        WebIntervalEnd::Closed(1_500),
        Some("github.com"),
    );
    fixture.insert_web_interval(1, 2, 1_500, WebIntervalEnd::Closed(1_800), Some("docs.rs"));
    fixture.insert_web_interval(1, 2, 1_800, WebIntervalEnd::Closed(2_000), None);
    install_web_read_rule(&mut fixture);

    let QueryResponse::Day(day) = fixture.run(fixture.request_day()).expect("day websites") else {
        panic!("day response");
    };
    assert_eq!(
        day.websites,
        vec![
            quartz_schema::query::WebsiteRank {
                domain: "github.com".into(),
                active_ms: 800,
            },
            quartz_schema::query::WebsiteRank {
                domain: "docs.rs".into(),
                active_ms: 300,
            },
        ]
    );
    assert_eq!(learning_duration(&QueryResponse::Day(day)), 800);
}

#[test]
fn website_display_pages_share_classification_ranking_timeline_and_detail_pieces() {
    use test_support::WebIntervalEnd;
    let mut fixture = QueryFixture::new(1);
    diesel::update(intervals::table.filter(intervals::id.eq(1_i64)))
        .set((
            intervals::end_mono_ms.eq(Some(333_i64)),
            intervals::duration_ms.eq(Some(333_i64)),
        ))
        .execute(&mut fixture.store.writer)
        .expect("monotonic foreground duration");
    for index in 0..300 {
        fixture.insert_web_interval(
            1,
            1,
            index * 2,
            WebIntervalEnd::Closed(index * 2 + 2),
            Some(if index % 2 == 0 {
                "github.com"
            } else {
                "docs.github.com"
            }),
        );
    }
    install_web_read_rule(&mut fixture);
    let request = fixture.request_day();
    let (response, batches) = run_web_read_query(&mut fixture, request);
    assert!(batches >= 3 + 300 / READ_BATCH_ROWS);
    let classified_ms = learning_duration(&response);
    let QueryResponse::Day(day) = response else {
        panic!("day")
    };
    assert_eq!(day.metrics.active_ms, 333);
    assert_eq!(classified_ms, 199);
    assert_eq!(
        day.websites.iter().map(|row| row.active_ms).sum::<i64>(),
        classified_ms
    );
    assert!(!day.truncated);

    let QueryResponse::Timeline(timeline) = fixture
        .run(fixture.request_timeline())
        .expect("raw timeline")
    else {
        panic!("timeline")
    };
    let pieces: Vec<_> = timeline
        .segments
        .iter()
        .filter(|segment| {
            segment.start_utc_ms < fixture.start + 1_000 && segment.end_utc_ms > fixture.start
        })
        .collect();
    assert_eq!(pieces.len(), 301);
    assert_eq!(
        pieces
            .iter()
            .filter(|segment| segment.domain.is_some())
            .map(|segment| segment.duration_ms)
            .sum::<i64>(),
        classified_ms
    );
    for (index, piece) in pieces.iter().take(300).enumerate() {
        assert_eq!(
            piece.domain.as_deref(),
            Some(if index % 2 == 0 {
                "github.com"
            } else {
                "docs.github.com"
            })
        );
    }
    assert!(pieces[300].domain.is_none());

    let QueryResponse::SegmentDetail(detail) = fixture
        .run(QueryRequest::SegmentDetail(
            quartz_schema::query::QuerySegmentDetailRequest {
                start_utc_ms: fixture.start,
                end_utc_ms: fixture.start + 1_000,
                app: None,
                window_instance: None,
            },
        ))
        .expect("detail")
    else {
        panic!("detail")
    };
    assert_eq!(detail.intervals.len(), 301);
    assert_eq!(detail.evidence.len(), 128);
    assert!(detail.truncated);
    for (evidence, interval) in detail.evidence.iter().zip(&detail.intervals) {
        assert_eq!(evidence.fact_id, FactId::new(1));
        assert_eq!(evidence.start_utc_ms, interval.start_utc_ms);
        assert_eq!(evidence.end_utc_ms, interval.end_utc_ms);
        assert_eq!(evidence.domain, interval.domain);
    }
}

#[test]
fn website_crossing_midnight_clips_to_logical_day_and_open_row_uses_confirmed_time() {
    use test_support::WebIntervalEnd;

    const BEFORE_MIDNIGHT_MS: i64 = 5_000;
    let mut fixture = QueryFixture::new(2);
    diesel::update(clock_segments::table.filter(clock_segments::id.eq(1_i64)))
        .set((
            clock_segments::start_utc_ms.eq(fixture.start - BEFORE_MIDNIGHT_MS),
            clock_segments::start_mono_ms.eq(0_i64),
            clock_segments::end_mono_ms.eq(Some(UTC_DAY_MS + BEFORE_MIDNIGHT_MS)),
        ))
        .execute(&mut fixture.store.writer)
        .expect("clock spanning midnight");
    diesel::update(intervals::table.filter(intervals::id.eq(1_i64)))
        .set((
            intervals::start_utc_ms.eq(fixture.start - 2_000),
            intervals::end_utc_ms.eq(Some(fixture.start + 3_000)),
            intervals::start_mono_ms.eq(BEFORE_MIDNIGHT_MS - 2_000),
            intervals::end_mono_ms.eq(Some(BEFORE_MIDNIGHT_MS + 3_000)),
            intervals::duration_ms.eq(Some(5_000)),
        ))
        .execute(&mut fixture.store.writer)
        .expect("foreground spanning midnight");
    diesel::update(intervals::table.filter(intervals::id.eq(2_i64)))
        .set((
            intervals::start_utc_ms.eq(fixture.start + 3_000),
            intervals::end_utc_ms.eq(None::<i64>),
            intervals::confirmed_utc_ms.eq(Some(fixture.start + 5_000)),
            intervals::start_mono_ms.eq(BEFORE_MIDNIGHT_MS + 3_000),
            intervals::end_mono_ms.eq(None::<i64>),
            intervals::confirmed_mono_ms.eq(Some(BEFORE_MIDNIGHT_MS + 5_000)),
            intervals::duration_ms.eq(None::<i64>),
        ))
        .execute(&mut fixture.store.writer)
        .expect("open foreground row");

    fixture.insert_web_interval(
        1,
        1,
        -2_000,
        WebIntervalEnd::Closed(3_000),
        Some(quartz_schema::browser::INTERNAL_BROWSER_DOMAIN),
    );
    fixture.insert_web_interval(
        1,
        2,
        3_000,
        WebIntervalEnd::Open(4_200),
        Some(quartz_schema::browser::LOCAL_FILE_BROWSER_DOMAIN),
    );

    let QueryResponse::Day(day) = fixture.run(fixture.request_day()).expect("day websites") else {
        panic!("day response");
    };
    assert_eq!(
        day.websites,
        vec![
            quartz_schema::query::WebsiteRank {
                domain: quartz_schema::browser::INTERNAL_BROWSER_DOMAIN.into(),
                active_ms: 3_000,
            },
            quartz_schema::query::WebsiteRank {
                domain: quartz_schema::browser::LOCAL_FILE_BROWSER_DOMAIN.into(),
                active_ms: 1_200,
            },
        ]
    );
}

#[test]
fn websites_sort_by_duration_desc_domain_asc_cap_at_limit_and_invalidate_on_web_version() {
    use test_support::WebIntervalEnd;

    const TOTAL_DOMAINS: usize = quartz_schema::query::DAY_MAX_WEBSITES + 2;
    const SPAN_MS: i64 = 10_000;
    const TIE_MS: i64 = 20;
    const SLICE_MS: i64 = 10;

    let mut fixture = QueryFixture::new(1);
    diesel::update(intervals::table.filter(intervals::id.eq(1_i64)))
        .set((
            intervals::end_utc_ms.eq(Some(fixture.start + SPAN_MS)),
            intervals::end_mono_ms.eq(Some(SPAN_MS)),
            intervals::duration_ms.eq(Some(SPAN_MS)),
        ))
        .execute(&mut fixture.store.writer)
        .expect("extended foreground interval");

    fixture.insert_web_interval(1, 1, 0, WebIntervalEnd::Closed(TIE_MS), Some("b.example"));
    fixture.insert_web_interval(
        1,
        1,
        TIE_MS,
        WebIntervalEnd::Closed(2 * TIE_MS),
        Some("a.example"),
    );
    let mut cursor = 2 * TIE_MS;
    for index in 0..(TOTAL_DOMAINS - 2) {
        let domain = format!("site-{index:04}.example");
        fixture.insert_web_interval(
            1,
            1,
            cursor,
            WebIntervalEnd::Closed(cursor + SLICE_MS),
            Some(&domain),
        );
        cursor += SLICE_MS;
    }

    let request = fixture.request_day();
    let QueryResponse::Day(day) = fixture.run(request.clone()).expect("capped day websites") else {
        panic!("day response");
    };
    assert!(day.truncated);
    assert_eq!(day.websites.len(), quartz_schema::query::DAY_MAX_WEBSITES);
    assert_eq!(
        day.websites[0],
        quartz_schema::query::WebsiteRank {
            domain: "a.example".into(),
            active_ms: TIE_MS,
        }
    );
    assert_eq!(
        day.websites[1],
        quartz_schema::query::WebsiteRank {
            domain: "b.example".into(),
            active_ms: TIE_MS,
        }
    );
    assert_eq!(day.websites[2].domain, "site-0000.example");
    assert_eq!(day.websites[2].active_ms, SLICE_MS);
    assert!(
        day.websites[2..]
            .windows(2)
            .all(|pair| pair[0].active_ms == SLICE_MS && pair[0].domain < pair[1].domain)
    );

    fixture.bump_web_version();
    let QueryResponse::Day(refreshed) = fixture.run(request).expect("refreshed day websites")
    else {
        panic!("day response");
    };
    assert_ne!(day.versions, refreshed.versions);
}

#[test]
fn snapshot_shares_text_within_each_day_and_releases_dictionaries_between_days() {
    let mut fixture = QueryFixture::new(3);
    diesel::insert_into(window_instances::table)
        .values(crate::store::rows::WindowInstancesRow {
            id: Some(1),
            run_id: 1,
            app_id: 1,
            pid: 1,
            process_created_utc_ms: None,
            hwnd: 1,
            generation: 1,
            retired_utc_ms: None,
            window_class: Some("SharedClass".into()),
            first_seen_utc_ms: fixture.start,
            last_seen_utc_ms: fixture.start,
        })
        .execute(&mut fixture.store.writer)
        .expect("window dictionary");
    diesel::update(intervals::table)
        .set(intervals::window_instance_id.eq(Some(1_i64)))
        .execute(&mut fixture.store.writer)
        .expect("shared window");
    for id in 1..=3 {
        fixture.insert_web_interval(
            1,
            id,
            (id - 1) * 1000,
            test_support::WebIntervalEnd::Closed(id * 1000),
            Some("shared.example"),
        );
    }
    let range = QueryRange {
        start: fixture.start,
        end: fixture.start + 3000,
    };
    let mut snapshot = fixture
        .store
        .take_query_reader()
        .expect("reader")
        .snapshot();
    snapshot.begin().expect("snapshot");
    let mut foregrounds = Vec::new();
    let mut web = Vec::new();
    for _ in 0..2 {
        while let Some(rows) = snapshot.read_batch(range).expect("facts") {
            foregrounds.extend(rows.into_iter().filter_map(|row| match row {
                InputRow::Foreground(row) => Some(row),
                _ => None,
            }));
        }
        while let Some(rows) = snapshot.read_web_batch(range).expect("web facts") {
            web.extend(rows);
        }
        snapshot.restart_scan();
        assert!(snapshot.titles.0.is_empty());
        assert!(snapshot.window_classes.0.is_empty());
        assert!(snapshot.domains.0.is_empty());
        assert!(snapshot.applications.len() <= MAX_RETAINED_APPLICATIONS);
    }
    assert_eq!(foregrounds.len(), 6);
    assert_eq!(web.len(), 6);
    for day in foregrounds.chunks(3) {
        for row in day {
            assert!(std::ptr::eq(
                row.visible_title().expect("title"),
                day[0].visible_title().expect("first title")
            ));
            assert!(std::ptr::eq(
                row.visible_window_class().expect("class"),
                day[0].visible_window_class().expect("first class")
            ));
        }
    }
    for day in web.chunks(3) {
        assert!(
            day.iter()
                .all(|row| Arc::ptr_eq(&row.domain, &day[0].domain))
        );
    }
    assert_eq!(
        foregrounds[0].visible_title(),
        foregrounds[3].visible_title()
    );
    assert_eq!(web[0].domain, web[3].domain);
    fixture
        .store
        .return_query_reader(snapshot.finish().expect("finish"));
}

#[test]
fn only_query_readers_use_the_eight_mib_page_cache_including_reopens() {
    #[derive(diesel::QueryableByName)]
    struct CacheSize {
        #[diesel(sql_type = diesel::sql_types::BigInt)]
        cache_size: i64,
    }
    fn cache_size(connection: &mut diesel::SqliteConnection) -> i64 {
        diesel::sql_query("PRAGMA cache_size")
            .get_result::<CacheSize>(connection)
            .expect("cache size")
            .cache_size
    }
    let mut fixture = QueryFixture::new(1);
    assert_eq!(cache_size(&mut fixture.store.writer), -2048);
    let mut reader = fixture.store.take_query_reader().expect("query reader");
    assert_eq!(cache_size(&mut reader.connection), -8192);
    fixture.store.return_query_reader(reader);
    fixture
        .store
        .reopen_query_reader()
        .expect("reopen query reader");
    let mut reader = fixture.store.take_query_reader().expect("reopened reader");
    assert_eq!(cache_size(&mut reader.connection), -8192);
    fixture.store.return_query_reader(reader);
    let mut facts = ReadOnlyStore::open_facts(&fixture.store.path).expect("fact reader");
    assert_eq!(cache_size(&mut facts.connection), -2048);
}

#[test]
fn restart_keeps_snapshot_applications_and_resets_owning_clocks() {
    let mut fixture = QueryFixture::new(1);
    let range = QueryRange {
        start: fixture.start,
        end: fixture.start + 1000,
    };
    let mut snapshot = fixture
        .store
        .take_query_reader()
        .expect("reader")
        .snapshot();
    snapshot.begin().expect("begin");
    while snapshot.read_batch(range).expect("facts").is_some() {}
    let app = snapshot.applications[&ApplicationId(1)].clone();
    assert!(!snapshot.clocks.is_empty());
    snapshot.restart_scan();
    assert!(snapshot.clocks.is_empty());
    assert!(Arc::ptr_eq(&app, &snapshot.applications[&ApplicationId(1)]));
    while snapshot.read_batch(range).expect("next scan").is_some() {}
    assert!(Arc::ptr_eq(&app, &snapshot.applications[&ApplicationId(1)]));
    assert!(!snapshot.clocks.is_empty());
    fixture
        .store
        .return_query_reader(snapshot.finish().expect("finish"));
}

#[test]
fn query_foreground_scan_continues_after_a_negative_fact_cursor() {
    let mut fixture = QueryFixture::new(1);
    let row = StartCursor {
        start_utc_ms: fixture.start,
        id: FactId::new(-1),
    };
    diesel::update(intervals::table)
        .set(intervals::id.eq(Some(-1_i64)))
        .execute(&mut fixture.store.writer)
        .expect("negative SQLite row ID");
    let range = QueryRange {
        start: fixture.start,
        end: fixture.start + 1000,
    };
    let mut scan = ScanCursor::ForegroundClosed(StartCursor::initial(FactId::new(i64::MIN)));
    let first = scan
        .load_foreground_closed(
            &mut fixture.store.writer,
            range,
            StartCursor::initial(FactId::new(i64::MIN)),
        )
        .expect("initial scan");
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].id, Some(-1));
    let after = scan
        .load_foreground_closed(&mut fixture.store.writer, range, row)
        .expect("negative cursor");
    assert!(after.is_empty());
}

#[test]
fn supplied_response_budget_bounds_day_timeline_range_and_facts() {
    let mut fixture = QueryFixture::new(128);
    let requests = [
        fixture.request_day(),
        fixture.request_timeline(),
        QueryRequest::Range(fixture.range_request(quartz_schema::query::RangeBucket::Day)),
        QueryRequest::Facts(quartz_schema::query::QueryFactsRequest {
            local_date: FIXTURE_DATE.parse().expect("fixture date"),
            after: None,
            limit: None,
        }),
    ];
    for request in requests {
        let mut limits = crate::store::test_support::QUERY_LIMITS;
        let full = fixture.run(request.clone()).expect("full response");
        let budget = crate::budget::JsonBytes::measure(&full).expect("full JSON") - 1;
        limits.max_response_bytes = budget;
        let bounded = fixture
            .run_with_limits(limits, request)
            .expect("bounded response");
        assert!(crate::budget::JsonBytes::measure(&bounded).expect("bounded JSON") <= budget);
        match (full, bounded) {
            (QueryResponse::Day(full), QueryResponse::Day(bounded)) => {
                assert!(bounded.truncated);
                assert_eq!(bounded.versions, full.versions);
                assert_eq!(bounded.metrics, full.metrics);
            }
            (QueryResponse::Timeline(full), QueryResponse::Timeline(bounded)) => {
                assert!(bounded.truncated);
                assert_eq!(bounded.versions, full.versions);
                assert!(bounded.segments.len() < full.segments.len());
            }
            (QueryResponse::Range(full), QueryResponse::Range(bounded)) => {
                assert!(bounded.truncated);
                assert_eq!(bounded.versions, full.versions);
                assert_eq!(
                    bounded.buckets.first().expect("bounded bucket").active_ms,
                    full.buckets.first().expect("full bucket").active_ms
                );
            }
            (QueryResponse::Facts(full), QueryResponse::Facts(bounded)) => {
                assert!(bounded.next_after.is_some());
                assert!(bounded.facts.len() < full.facts.len());
            }
            _ => panic!("response kind changed with the byte budget"),
        }
    }
}
