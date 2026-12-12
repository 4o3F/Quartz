use super::pipeline::DayAggregation;
use super::*;
use input::{
    Availability, CaptureLevel, ClockSegment, FactId, FactSpan, Foreground, ForegroundKind,
    InputRow,
};
use quartz_domain::{
    capture::StopReason,
    facts::{ApplicationId, ApplicationRef, ClockSegmentId},
};
use quartz_schema::query::{Activity, QueryStopReason};

fn span(id: i64, start: i64, end: i64) -> FactSpan {
    FactSpan {
        id: FactId::from(id),
        segment: ClockSegmentId(1),
        start_utc_ms: start,
        end_utc_ms: end,
        start_mono_ms: start,
        end_mono_ms: end,
    }
}
fn clock(id: i64, utc: i64, mono: i64, duration: i64) -> InputRow {
    InputRow::Clock(ClockSegment {
        id: ClockSegmentId(id),
        start_utc_ms: utc,
        end_utc_ms: utc + duration,
        start_mono_ms: mono,
        end_mono_ms: mono + duration,
    })
}
fn window(id: i64, start: i64, end: i64) -> InputRow {
    InputRow::Foreground(Foreground::new(
        span(id, start, end),
        ForegroundKind::Window,
        CaptureLevel::Full,
        quartz_domain::facts::ForegroundContent {
            window_instance: Some(quartz_domain::facts::WindowInstanceId(id)),
            window_class: None,
            app: Some(
                ApplicationRef {
                    id: ApplicationId(id),
                    identity_key: r"exe:c:ixture\editor.exe".into(),
                    exe_name: Some("editor.exe".into()),
                    display_name: "Editor".into(),
                    aumid: None,
                }
                .into(),
            ),
            title: Some("document".into()),
            title_id: Some(quartz_domain::facts::TitleId(1)),
        },
    ))
}
pub(super) fn edit_foreground(
    row: &mut Foreground,
    level: CaptureLevel,
    edit: impl FnOnce(&mut quartz_domain::facts::ForegroundContent),
) {
    let mut content = quartz_domain::facts::ForegroundContent {
        window_instance: row.visible_window_instance(),
        window_class: row.visible_window_class().map(std::sync::Arc::from),
        app: row.visible_app().cloned(),
        title: row.visible_title().map(std::sync::Arc::from),
        title_id: row.visible_title_id(),
    };
    edit(&mut content);
    *row = Foreground::new(row.span.clone(), row.kind.clone(), level, content);
}
fn derive(rows: Vec<InputRow>, range: QueryRange) -> pipeline::DerivedSegments {
    let mut pipeline = Pipeline::new(
        range,
        super::classification::Classifier::new(
            quartz_domain::rules::registry::RuleRegistry::from_state(Default::default())
                .expect("empty rules")
                .snapshots()
                .load(),
            Vec::new(),
        ),
    );
    for row in rows {
        pipeline.ingest(row).expect("valid input row");
    }
    pipeline.finish_input();
    while !pipeline.advance() {}
    pipeline.into_segments()
}
#[test]
fn idle_masks_window_and_overlapping_stop_reasons_slice_boundaries() {
    let rows = vec![
        clock(1, 0, 0, 100),
        window(1, 0, 100),
        InputRow::Availability {
            span: span(2, 20, 40),
            state: Availability::Idle,
        },
        InputRow::Availability {
            span: span(3, 50, 80),
            state: Availability::Stopped(StopReason::Locked),
        },
        InputRow::Availability {
            span: span(4, 60, 90),
            state: Availability::Stopped(StopReason::Paused),
        },
    ];
    let segments = derive(rows, QueryRange { start: 0, end: 100 });
    assert_eq!(
        segments
            .segments
            .iter()
            .map(|segment| segments.project(segment).duration_ms)
            .sum::<i64>(),
        100
    );
    let idle = segments
        .segments
        .iter()
        .find(|segment| segments.project(segment).activity == Activity::Idle)
        .expect("idle slice");
    assert_eq!(idle.interval_id, Some(FactId::from(1_i64)));
    assert_eq!(segments.project(idle).start_utc_ms, 20);
    assert_eq!(segments.project(idle).end_utc_ms, 40);
    assert!(segments.segments.iter().any(|segment| {
        segments.project(segment).activity
            == Activity::Stopped {
                reasons: vec![QueryStopReason::Locked, QueryStopReason::Paused],
            }
    }));
    let calendar = DayCalendar::new(
        "1970-01-01".parse().expect("date"),
        crate::query::calendar::DayStartOffset::MIDNIGHT,
    )
    .expect("calendar");
    let aggregate = DayAggregation::new(calendar, &segments);
    assert_eq!(aggregate.metrics.active_ms, 40);
    assert_eq!(aggregate.metrics.unclassified_ms, 40);
}
#[test]
fn active_union_does_not_double_count_overlapping_windows_and_clock_utc_repeats() {
    let mut second = window(3, 100, 200);
    if let InputRow::Foreground(row) = &mut second {
        row.span.segment = ClockSegmentId(2);
        row.span.start_utc_ms -= 100;
        row.span.end_utc_ms -= 100;
    }
    let rows = vec![
        clock(1, 0, 0, 100),
        clock(2, 0, 100, 100),
        window(1, 0, 100),
        window(2, 20, 80),
        second,
    ];
    let segments = derive(rows, QueryRange { start: 0, end: 100 });
    assert_eq!(
        segments
            .segments
            .iter()
            .filter(|segment| segments.project(segment).activity == Activity::Active)
            .map(|segment| segments.project(segment).duration_ms)
            .sum::<i64>(),
        200
    );
    assert!(
        segments
            .segments
            .iter()
            .all(|segment| { segments.project(segment).clock_segment_id.is_some() })
    );
}
#[test]
fn ordinary_day_hours_cover_the_logical_range() {
    let day = DayCalendar::new(
        "2025-01-02".parse().expect("date"),
        crate::query::calendar::DayStartOffset::MIDNIGHT,
    )
    .expect("day");
    assert_eq!(day.hours.len(), 24);
    assert_eq!(
        day.hours.first().expect("hour").start_utc_ms,
        day.range.start
    );
    assert_eq!(day.hours.last().expect("hour").end_utc_ms, day.range.end);
    assert!(
        day.hours
            .windows(2)
            .all(|pair| pair[0].end_utc_ms == pair[1].start_utc_ms)
    );
    let shifted = DayCalendar::new(
        "2025-01-02".parse().expect("date"),
        crate::query::calendar::DayStartOffset::try_from(240).expect("offset"),
    )
    .expect("shifted day");
    assert_eq!(shifted.range.start - day.range.start, 14_400_000);
}
#[test]
fn timeline_merge_is_strictly_subpixel_and_respects_projection_and_activity() {
    let segments = derive(
        vec![
            clock(1, 0, 0, 30),
            window(1, 0, 10),
            window(2, 10, 20),
            window(3, 20, 30),
        ],
        QueryRange { start: 0, end: 30 },
    );
    let mut category = TimelineProjection::default();
    let mut app = TimelineProjection::default();
    for segment in &segments.segments {
        category.push(
            segment,
            &segments.facts,
            quartz_schema::query::TimelineDetail::Category,
            30,
        );
        app.push(
            segment,
            &segments.facts,
            quartz_schema::query::TimelineDetail::App,
            30,
        );
    }
    assert_eq!(
        category.into_segments().len(),
        2,
        "equal to one pixel is retained"
    );
    assert_eq!(
        app.into_segments().len(),
        3,
        "different apps remain distinct"
    );
}

#[test]
fn timeline_merge_keeps_window_instances_and_raw_title_boundaries() {
    use quartz_domain::facts::WindowInstanceId;
    use quartz_schema::query::{TimelineDetail, WindowInstanceRef};
    struct Case {
        second_window: WindowInstanceId,
        expected_app_segments: usize,
    }
    for case in [
        Case {
            second_window: WindowInstanceId(1),
            expected_app_segments: 1,
        },
        Case {
            second_window: WindowInstanceId(2),
            expected_app_segments: 2,
        },
    ] {
        let first = window(1, 0, 10);
        let mut second = window(2, 10, 20);
        let InputRow::Foreground(first_row) = &first else {
            panic!("foreground")
        };
        let InputRow::Foreground(second_row) = &mut second else {
            panic!("foreground")
        };
        edit_foreground(second_row, CaptureLevel::Full, |content| {
            content.app = first_row.visible_app().cloned();
            content.window_instance = Some(case.second_window);
        });
        let segments = derive(
            vec![clock(1, 0, 0, 20), first, second],
            QueryRange { start: 0, end: 20 },
        );
        for detail in [
            TimelineDetail::Category,
            TimelineDetail::App,
            TimelineDetail::Raw,
        ] {
            let mut projection = TimelineProjection::default();
            for segment in &segments.segments {
                projection.push(segment, &segments.facts, detail, 100);
            }
            let result = projection.into_segments();
            let expected = match detail {
                TimelineDetail::Category => 1,
                TimelineDetail::App | TimelineDetail::Raw => case.expected_app_segments,
            };
            assert_eq!(
                result.len(),
                expected,
                "detail {detail:?} window {:?}",
                case.second_window
            );
            assert_eq!(
                result
                    .iter()
                    .map(|segment| segment.duration_ms)
                    .sum::<i64>(),
                20
            );
            let first = result.first().expect("first segment");
            match detail {
                TimelineDetail::Category => assert!(first.window_instance.is_none()),
                TimelineDetail::App | TimelineDetail::Raw => assert_eq!(
                    first.window_instance,
                    Some(WindowInstanceRef::from_stored_id(
                        quartz_schema::facts::WindowInstanceId(1)
                    ))
                ),
            }
            assert_eq!(first.title.is_some(), detail == TimelineDetail::Raw);
        }
    }
    let first = window(1, 0, 10);
    let mut second = window(2, 10, 20);
    let InputRow::Foreground(first_row) = &first else {
        panic!("foreground")
    };
    let InputRow::Foreground(second_row) = &mut second else {
        panic!("foreground")
    };
    edit_foreground(second_row, CaptureLevel::Full, |content| {
        content.app = first_row.visible_app().cloned();
        content.window_instance = first_row.visible_window_instance();
        content.title = Some("another title".into());
    });
    let segments = derive(
        vec![clock(1, 0, 0, 20), first, second],
        QueryRange { start: 0, end: 20 },
    );
    let mut projection = TimelineProjection::default();
    for segment in &segments.segments {
        projection.push(segment, &segments.facts, TimelineDetail::Raw, 100);
    }
    assert_eq!(
        projection.into_segments().len(),
        2,
        "raw preserves title boundaries in the same window"
    );
}

#[test]
fn window_identity_obeys_privacy_and_is_absent_from_non_foreground_states() {
    use quartz_schema::query::TimelineDetail;
    for level in [
        CaptureLevel::Full,
        CaptureLevel::TitleHidden,
        CaptureLevel::Excluded,
    ] {
        let mut foreground = window(1, 0, 40);
        let InputRow::Foreground(row) = &mut foreground else {
            panic!("foreground")
        };
        edit_foreground(row, level, |_| {});
        assert_eq!(
            row.visible_window_instance().is_some(),
            level != CaptureLevel::Excluded
        );
        let segments = derive(
            vec![
                clock(1, 0, 0, 40),
                foreground,
                InputRow::Availability {
                    span: span(2, 10, 20),
                    state: Availability::Idle,
                },
                InputRow::Availability {
                    span: span(3, 20, 30),
                    state: Availability::Stopped(StopReason::Locked),
                },
            ],
            QueryRange { start: 0, end: 40 },
        );
        for detail in [
            TimelineDetail::Category,
            TimelineDetail::App,
            TimelineDetail::Raw,
        ] {
            for segment in &segments.segments {
                let projected = TimelineProjection::project(segment, &segments.facts, detail);
                let expected = detail != TimelineDetail::Category
                    && level != CaptureLevel::Excluded
                    && projected.activity == Activity::Active;
                assert_eq!(
                    projected.window_instance.is_some(),
                    expected,
                    "level {level:?}, detail {detail:?}, activity {:?}",
                    projected.activity
                );
                assert_eq!(
                    projected.title.is_some(),
                    detail == TimelineDetail::Raw && level == CaptureLevel::Full
                );
            }
        }
    }
    let mut row = window(1, 0, 10);
    let InputRow::Foreground(foreground) = &mut row else {
        panic!("foreground")
    };
    foreground.kind = ForegroundKind::NoForeground;
    let segments = derive(
        vec![clock(1, 0, 0, 10), row],
        QueryRange { start: 0, end: 10 },
    );
    assert!(segments.display(0).window_instance.is_none());
}

#[test]
fn gaps_excluded_and_no_foreground_preserve_all_state_boundaries() {
    let mut excluded = window(5, 40, 60);
    if let InputRow::Foreground(row) = &mut excluded {
        edit_foreground(row, CaptureLevel::Excluded, |_| {});
    }
    let mut no_foreground = window(6, 60, 80);
    if let InputRow::Foreground(row) = &mut no_foreground {
        row.kind = ForegroundKind::NoForeground;
        edit_foreground(row, CaptureLevel::Full, |content| {
            content.app = None;
            content.title = None;
        });
    }
    let rows = vec![
        clock(1, 0, 0, 100),
        window(1, 0, 100),
        InputRow::Gap {
            span: span(2, 20, 40),
            reason: quartz_domain::capture::GapReason::DatabaseError,
        },
        excluded,
        no_foreground,
    ];
    let segments = derive(rows, QueryRange { start: 10, end: 90 });
    assert_eq!(segments.segments.len(), 5);
    assert_eq!(segments.display(0).start_utc_ms, 10);
    assert!(matches!(segments.display(1).activity, Activity::Gap { .. }));
    assert_eq!(segments.display(2).activity, Activity::Excluded);
    assert!(segments.display(2).app.is_none());
    assert!(segments.display(2).title.is_none());
    assert_eq!(segments.display(3).activity, Activity::NoForeground);
    assert_eq!(segments.display(4).end_utc_ms, 90);
}
#[test]
fn zero_monotonic_sleep_retains_its_stopped_wall_range() {
    let mut sleeping = span(1, 0, 100);
    sleeping.end_mono_ms = 0;
    let rows = vec![
        InputRow::Clock(ClockSegment {
            id: ClockSegmentId(1),
            start_utc_ms: 0,
            end_utc_ms: 100,
            start_mono_ms: 0,
            end_mono_ms: 0,
        }),
        InputRow::Availability {
            span: sleeping,
            state: Availability::Stopped(StopReason::Suspended),
        },
    ];
    let segments = derive(rows, QueryRange { start: 10, end: 90 });
    assert_eq!(segments.segments.len(), 1);
    assert_eq!(segments.display(0).start_utc_ms, 10);
    assert_eq!(segments.display(0).end_utc_ms, 90);
    assert_eq!(segments.display(0).duration_ms, 0);
    assert_eq!(
        segments.display(0).activity,
        Activity::Stopped {
            reasons: vec![QueryStopReason::Suspended]
        }
    );
}
#[test]
fn timeline_merge_never_crosses_activity_gaps_or_clock_segments() {
    let mut segments = derive(
        vec![
            clock(1, 0, 0, 30),
            window(1, 0, 30),
            InputRow::Availability {
                span: span(2, 10, 20),
                state: Availability::Idle,
            },
        ],
        QueryRange { start: 0, end: 30 },
    );
    let mut projection = TimelineProjection::default();
    for segment in &segments.segments {
        projection.push(
            segment,
            &segments.facts,
            quartz_schema::query::TimelineDetail::Category,
            100,
        );
    }
    assert_eq!(projection.into_segments().len(), 3);
    segments.segments[1].activity = pipeline::Activity::Active;
    segments.segments[1].span.start_utc_ms += 1;
    segments.segments[2].clock_segment_id = Some(ClockSegmentId(2));
    let mut projection = TimelineProjection::default();
    for segment in &segments.segments {
        projection.push(
            segment,
            &segments.facts,
            quartz_schema::query::TimelineDetail::Category,
            100,
        );
    }
    assert_eq!(projection.into_segments().len(), 3);
}

#[test]
fn newly_opened_zero_length_clock_and_foreground_do_not_fail_the_query() {
    let segments = derive(
        vec![clock(1, 10, 10, 0), window(1, 10, 10)],
        QueryRange { start: 0, end: 20 },
    );
    assert_eq!(segments.segments.len(), 1);
    assert_eq!(
        segments.display(0).activity,
        Activity::Stopped {
            reasons: vec![QueryStopReason::CoreOffline]
        }
    );
    assert_eq!(segments.display(0).duration_ms, 20);
}

pub(super) fn categories() -> Vec<quartz_domain::categories::Category> {
    use quartz_domain::categories::{BuiltinCategory, Category, CategoryId};
    BuiltinCategory::ALL
        .into_iter()
        .enumerate()
        .map(|(index, builtin)| Category {
            id: CategoryId(i64::try_from(index + 1).expect("category id")),
            uuid: quartz_domain::categories::builtin_uuid(builtin),
            builtin_key: Some(builtin),
            name: None,
            color: builtin.color(),
            tendency: builtin.tendency(),
        })
        .collect()
}
pub(super) fn classifier(overlays: &[&str]) -> classification::Classifier {
    use quartz_domain::rules::{
        self, ParseContext, ReferenceCatalog, RuleOrigin, RuleSet,
        registry::{RegistryCommand, RegistryState, RuleRegistry},
    };
    let mut references = ReferenceCatalog::default();
    for builtin in quartz_domain::categories::BuiltinCategory::ALL {
        references.insert_category(
            &quartz_domain::categories::builtin_uuid(builtin).0,
            Some(builtin.key()),
            None,
        );
    }
    let mut registry = RuleRegistry::from_state(RegistryState::new(Default::default(), references))
        .expect("registry");
    struct BuiltinSet {
        source: &'static str,
        revision: u32,
    }
    for builtin in [
        BuiltinSet {
            source: rules::BUILTIN_CLASSIFICATION,
            revision: rules::BUILTIN_CLASSIFICATION_REVISION,
        },
        BuiltinSet {
            source: rules::BUILTIN_EXTRACTION,
            revision: rules::BUILTIN_EXTRACTION_REVISION,
        },
    ] {
        let set = RuleSet::parse(
            "builtin.toml",
            builtin.source,
            ParseContext {
                origin: RuleOrigin::Builtin,
                references: registry.state().references(),
            },
        )
        .expect("builtin");
        let decision = registry
            .decide(RegistryCommand::InstallBuiltin {
                set,
                revision: builtin.revision,
            })
            .into_parts();
        decision.reply.expect("install decision");
        registry
            .committed(decision.outcome.expect("install write"))
            .expect("commit builtin");
    }
    for text in overlays {
        let set = RuleSet::parse(
            "overlay.toml",
            text,
            ParseContext {
                origin: RuleOrigin::User,
                references: registry.state().references(),
            },
        )
        .expect("overlay");
        let decision = registry
            .decide(RegistryCommand::Apply {
                key: set.header.key.parse().expect("key"),
                file: "overlay.toml".into(),
                text: (*text).into(),
                base_version: 0,
            })
            .into_parts();
        decision.reply.expect("apply overlay");
        registry
            .committed(decision.outcome.expect("overlay write"))
            .expect("commit overlay");
    }
    classification::Classifier::new(registry.snapshots().load(), categories())
}
pub(super) fn classified_window(id: i64, start: i64, end: i64, exe: &str) -> InputRow {
    let mut input = window(id, start, end);
    if let InputRow::Foreground(row) = &mut input {
        edit_foreground(row, CaptureLevel::Full, |content| {
            let app = std::sync::Arc::make_mut(content.app.as_mut().expect("app"));
            app.exe_name = Some(exe.into());
            app.identity_key = format!(r"exe:c:\fixture\{exe}");
        });
    }
    input
}
fn derive_classified(
    rows: Vec<InputRow>,
    range: QueryRange,
    classifier: classification::Classifier,
) -> pipeline::DerivedSegments {
    let mut pipeline = Pipeline::new(range, classifier);
    for row in rows {
        pipeline.ingest(row).expect("row");
    }
    pipeline.finish_input();
    while !pipeline.advance() {}
    pipeline.into_segments()
}

const WEBSITE_SWEEP_RULE: &str = r"format='quartz-rules/1'
[set]
key='user.website'
kind='classification'
name='Website'
[[rule]]
id='github'
label='GitHub'
category='builtin:learning'
priority=80
when=[{field='app.exe_name',op='equals',value='code.exe'},{field='web.domain',op='domain_suffix',value='github.com'}]
";

fn website_row(interval: i64, start: i64, end: i64, domain: &str) -> InputRow {
    InputRow::Web(crate::store::query::WebInterval {
        interval_id: FactId::from(interval),
        start_utc_ms: start,
        end_utc_ms: end,
        domain: domain.into(),
    })
}

fn website_signature(derived: &pipeline::DerivedSegments) -> Vec<(i64, i64, bool, Option<&str>)> {
    derived
        .segments
        .iter()
        .map(|segment| {
            (
                segment.span.start_utc_ms,
                segment.span.end_utc_ms,
                derived
                    .facts
                    .provides_category(segment, "user.website/github@1"),
                derived
                    .facts
                    .domain(segment)
                    .map(quartz_domain::domain_name::DomainName::as_ascii),
            )
        })
        .collect()
}

#[test]
fn website_sweep_splits_site_switches_and_unlinked_gaps() {
    let derived = derive_classified(
        vec![
            clock(1, 0, 0, 100),
            classified_window(1, 0, 100, "code.exe"),
            website_row(1, 20, 40, "github.com"),
            website_row(1, 40, 60, "other.example"),
            website_row(1, 80, 90, "DOCS.GITHUB.COM."),
        ],
        QueryRange { start: 0, end: 100 },
        classifier(&[WEBSITE_SWEEP_RULE]),
    );
    assert_eq!(
        website_signature(&derived),
        vec![
            (0, 20, false, None),
            (20, 40, true, Some("github.com")),
            (40, 60, false, Some("other.example")),
            (60, 80, false, None),
            (80, 90, true, Some("docs.github.com")),
            (90, 100, false, None),
        ]
    );
    assert_eq!(
        derived
            .segments
            .iter()
            .map(|segment| segment.span.duration_ms)
            .sum::<i64>(),
        100
    );
    assert!(
        matches!(derived.display(1).category, quartz_schema::query::CategoryRef::Classified { category } if category.builtin_key == Some(quartz_schema::BuiltinCategory::Learning))
    );
    assert!(
        matches!(derived.display(2).category, quartz_schema::query::CategoryRef::Classified { category } if category.builtin_key == Some(quartz_schema::BuiltinCategory::Development))
    );
}

#[test]
fn website_sweep_ignores_orphan_rows_and_web_for_unselected_foreground() {
    let derived = derive_classified(
        vec![
            clock(1, 0, 0, 100),
            classified_window(1, 0, 100, "code.exe"),
            classified_window(2, 30, 70, "code.exe"),
            website_row(99, -50, 150, "github.com"),
            website_row(1, 20, 80, "github.com"),
            website_row(2, 40, 60, "other.example"),
        ],
        QueryRange { start: 0, end: 100 },
        classifier(&[WEBSITE_SWEEP_RULE]),
    );
    assert_eq!(
        website_signature(&derived),
        vec![
            (0, 20, false, None),
            (20, 30, true, Some("github.com")),
            (30, 40, false, None),
            (40, 60, false, Some("other.example")),
            (60, 70, false, None),
            (70, 80, true, Some("github.com")),
            (80, 100, false, None),
        ]
    );
}

#[test]
fn website_sweep_conflicts_fall_back_independently_of_input_order() {
    for second_domain in ["github.com", "other.example"] {
        for reverse in [false, true] {
            let mut rows = vec![
                clock(1, 0, 0, 100),
                classified_window(1, 0, 100, "code.exe"),
            ];
            let mut web = vec![
                website_row(1, 10, 70, "github.com"),
                website_row(1, 30, 90, second_domain),
            ];
            if reverse {
                web.reverse();
            }
            rows.extend(web);
            let derived = derive_classified(
                rows,
                QueryRange { start: 0, end: 100 },
                classifier(&[WEBSITE_SWEEP_RULE]),
            );
            assert_eq!(
                website_signature(&derived),
                vec![
                    (0, 10, false, None),
                    (10, 30, true, Some("github.com")),
                    (30, 70, false, None),
                    (70, 90, second_domain == "github.com", Some(second_domain)),
                    (90, 100, false, None),
                ]
            );
            assert!(
                matches!(derived.display(2).category, quartz_schema::query::CategoryRef::Classified { category } if category.builtin_key == Some(quartz_schema::BuiltinCategory::Development))
            );
        }
    }
}

#[test]
fn website_sweep_keeps_duplicate_utc_clocks_separate() {
    let mut second = classified_window(2, 0, 100, "code.exe");
    if let InputRow::Foreground(row) = &mut second {
        row.span.segment = ClockSegmentId(2);
        row.span.start_mono_ms = 100;
        row.span.end_mono_ms = 200;
    }
    let derived = derive_classified(
        vec![
            clock(1, 0, 0, 100),
            clock(2, 0, 100, 100),
            classified_window(1, 0, 100, "code.exe"),
            second,
            website_row(1, 0, 100, "github.com"),
            website_row(2, 0, 100, "other.example"),
        ],
        QueryRange { start: 0, end: 100 },
        classifier(&[WEBSITE_SWEEP_RULE]),
    );
    assert_eq!(
        website_signature(&derived),
        vec![
            (0, 100, true, Some("github.com")),
            (0, 100, false, Some("other.example")),
        ]
    );
    assert_eq!(
        derived.segments[0].clock_segment_id,
        Some(ClockSegmentId(1))
    );
    assert_eq!(
        derived.segments[1].clock_segment_id,
        Some(ClockSegmentId(2))
    );
    assert_eq!(
        derived
            .segments
            .iter()
            .map(|segment| segment.span.duration_ms)
            .sum::<i64>(),
        200
    );
}

#[test]
fn website_sweep_preserves_annotation_priority() {
    use quartz_schema::{
        BuiltinCategory,
        annotations::AnnotationKind,
        query::{CategoryRef, CategorySource},
    };
    let derived = derive_classified(
        vec![
            clock(1, 0, 0, 100),
            classified_window(1, 0, 100, "code.exe"),
            InputRow::Availability {
                span: span(2, 0, 100),
                state: Availability::Idle,
            },
            annotation(1, AnnotationKind::ActiveOverride, 0, 40, None),
            annotation(2, AnnotationKind::ActiveOverride, 40, 100, Some(3)),
            annotation(3, AnnotationKind::CategoryOverride, 60, 80, Some(4)),
            website_row(1, 0, 100, "github.com"),
        ],
        QueryRange { start: 0, end: 100 },
        classifier(&[WEBSITE_SWEEP_RULE]),
    );
    for (index, expected) in [
        BuiltinCategory::Learning,
        BuiltinCategory::Communication,
        BuiltinCategory::Entertainment,
        BuiltinCategory::Communication,
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            matches!(derived.display(index).category, CategoryRef::Classified { category } if category.builtin_key == Some(expected))
        );
        assert!(matches!(
            derived.display(index).activity,
            Activity::ActiveOverride { .. }
        ));
        assert_eq!(
            derived
                .facts
                .domain(&derived.segments[index])
                .expect("retained domain")
                .as_ascii(),
            "github.com"
        );
    }
    assert!(matches!(
        derived.display(0).category_source,
        CategorySource::Rule { .. }
    ));
    assert!(
        matches!(derived.display(2).category_source, CategorySource::Annotation { annotation } if annotation.0.to_string().ends_with("000000000003"))
    );
}

#[test]
fn website_sweep_special_and_invalid_domains_keep_foreground_classification() {
    let domains = ["(internal)", "(local-file)", "https://private.example/path"];
    let mut rows = vec![clock(1, 0, 0, 30), classified_window(1, 0, 30, "code.exe")];
    for (index, domain) in domains.iter().enumerate() {
        let start = i64::try_from(index).expect("index") * 10;
        rows.push(website_row(1, start, start + 10, domain));
    }
    let derived = derive_classified(
        rows,
        QueryRange { start: 0, end: 30 },
        classifier(&[WEBSITE_SWEEP_RULE]),
    );
    assert_eq!(
        website_signature(&derived),
        vec![
            (0, 10, false, None),
            (10, 20, false, None),
            (20, 30, false, None)
        ]
    );
    let debug = format!("{derived:?}");
    for domain in domains {
        assert!(!debug.contains(domain));
    }
}

#[test]
fn website_sweep_clips_web_without_extending_coverage_and_conserves_duration() {
    let mut foreground = classified_window(1, 10, 90, "code.exe");
    if let InputRow::Foreground(row) = &mut foreground {
        row.span.end_mono_ms = 13;
        row.span.start_mono_ms = 10;
    }
    let derived = derive_classified(
        vec![
            clock(1, 0, 0, 100),
            foreground,
            website_row(1, -100, 20, "github.com"),
            website_row(1, 20, 60, "other.example"),
            website_row(1, 60, 200, "github.com"),
            website_row(1, 70, 70, "github.com"),
            website_row(1, 110, 120, "github.com"),
        ],
        QueryRange { start: 5, end: 95 },
        classifier(&[WEBSITE_SWEEP_RULE]),
    );
    assert_eq!(
        website_signature(&derived),
        vec![
            (5, 10, false, None),
            (10, 20, true, Some("github.com")),
            (20, 60, false, Some("other.example")),
            (60, 90, true, Some("github.com")),
            (90, 95, false, None),
        ]
    );
    assert_eq!(
        derived.segments[1..4]
            .iter()
            .map(|segment| segment.span.duration_ms)
            .sum::<i64>(),
        3
    );
    let offline = derive_classified(
        vec![
            clock(1, 20, 20, 60),
            classified_window(1, 20, 80, "code.exe"),
            website_row(1, -100, 200, "github.com"),
        ],
        QueryRange { start: 0, end: 100 },
        classifier(&[WEBSITE_SWEEP_RULE]),
    );
    assert_eq!(
        website_signature(&offline),
        vec![
            (0, 20, false, None),
            (20, 80, true, Some("github.com")),
            (80, 100, false, None)
        ]
    );
    assert!(matches!(
        offline.segments[0].activity,
        pipeline::Activity::CoreOffline
    ));
    assert!(matches!(
        offline.segments[2].activity,
        pipeline::Activity::CoreOffline
    ));
}

#[test]
fn website_sweep_preview_fields_combine_foreground_extraction_and_domain() {
    use quartz_domain::rules::{
        Enablement, InstalledSet, ParseContext, ReferenceCatalog, Resolution, RuleKind, RuleOrigin,
        RuleSet,
    };
    let source = WEBSITE_SWEEP_RULE.replace(
        "value='github.com'}]",
        "value='github.com'},{field='doc.document',op='equals',value='document'}]",
    );
    let mut references = ReferenceCatalog::default();
    let learning = quartz_domain::categories::BuiltinCategory::Learning;
    references.insert_category(
        &quartz_domain::categories::builtin_uuid(learning).0,
        Some(learning.key()),
        None,
    );
    let set = RuleSet::parse(
        "website.toml",
        &source,
        ParseContext {
            origin: RuleOrigin::User,
            references: &references,
        },
    )
    .expect("website rules");
    let compiled = Resolution::resolve(
        &[InstalledSet {
            set,
            version: 1,
            enabled: Enablement::Enabled,
            sibling_order: 0,
        }],
        RuleKind::Classification,
    )
    .effective
    .compile()
    .expect("compiled rules");
    let derived = derive_classified(
        vec![
            clock(1, 0, 0, 100),
            classified_window(1, 0, 100, "code.exe"),
            website_row(1, 0, 100, "docs.github.com"),
        ],
        QueryRange { start: 0, end: 100 },
        classifier(&[&source]),
    );
    let fields = derived
        .facts
        .preview_fields(&derived.segments[0], &compiled);
    assert_eq!(
        fields.domain.as_ref().expect("domain").as_ascii(),
        "docs.github.com"
    );
    assert_eq!(
        fields.text[&quartz_domain::rules::Field::ExeName].as_str(),
        "code.exe"
    );
    assert_eq!(
        fields.text[&quartz_domain::rules::Field::Document].as_str(),
        "document"
    );
    assert_eq!(
        compiled.evaluate(&fields).selected.as_deref(),
        Some("user.website/github@1")
    );
    assert!(
        derived
            .facts
            .provides_category(&derived.segments[0], "user.website/github@1")
    );
    assert!(!format!("{derived:?}").contains("docs.github.com"));
}

#[test]
fn classification_uses_application_fields_and_respects_capture_levels_and_child_order() {
    use quartz_schema::{
        BuiltinCategory,
        query::{CategoryRef, CategorySource},
    };
    const TITLE_RULE: &str = r"format='quartz-rules/1'
[set]
key='user.titles'
kind='classification'
name='Titles'
parent='builtin.classification'
[[rule]]
id='read'
label='Reading title'
category='builtin:learning'
priority=60
when=[{field='title.raw',op='equals',value='document'}]
";
    let mut rows = vec![
        clock(1, 0, 0, 60),
        classified_window(1, 0, 10, "code.exe"),
        classified_window(2, 10, 20, "unknown.exe"),
        classified_window(3, 20, 30, "code.exe"),
        classified_window(4, 30, 40, "unknown.exe"),
        classified_window(4, 40, 50, "unknown.exe"),
        classified_window(5, 50, 60, "code.exe"),
    ];
    if let InputRow::Foreground(row) = &mut rows[3] {
        edit_foreground(row, CaptureLevel::Excluded, |_| {});
    }
    if let InputRow::Foreground(row) = &mut rows[4] {
        edit_foreground(row, CaptureLevel::TitleHidden, |_| {});
    }
    if let InputRow::Foreground(row) = &mut rows[6] {
        edit_foreground(row, CaptureLevel::TitleHidden, |_| {});
    }
    let segments = derive_classified(
        rows.clone(),
        QueryRange { start: 0, end: 60 },
        classifier(&[]),
    );
    assert!(
        matches!(&segments.display(0).category, CategoryRef::Classified { category } if category.builtin_key == Some(BuiltinCategory::Development))
    );
    assert!(
        matches!(&segments.display(0).category_source, CategorySource::Rule { rule } if *rule.as_str() == format!("builtin.classification/vscode@{}", quartz_domain::rules::BUILTIN_CLASSIFICATION_REVISION))
    );
    assert_eq!(segments.display(1).category, CategoryRef::Unclassified);
    assert_eq!(segments.display(2).category, CategoryRef::Unclassified);
    assert_eq!(segments.display(2).activity, Activity::Excluded);
    let titled = derive_classified(
        rows,
        QueryRange { start: 0, end: 60 },
        classifier(&[TITLE_RULE]),
    );
    assert_eq!(
        titled.display(3).category,
        CategoryRef::Unclassified,
        "hidden title cannot match"
    );
    assert!(
        matches!(&titled.display(4).category, CategoryRef::Classified { category } if category.builtin_key == Some(BuiltinCategory::Learning)),
        "same app/title ids at full capture have a separate cache entry"
    );
    assert!(
        matches!(&titled.display(5).category, CategoryRef::Classified { category } if category.builtin_key == Some(BuiltinCategory::Development)),
        "application rules still apply to TitleHidden"
    );
    let mut title_only = window(1, 0, 10);
    if let InputRow::Foreground(row) = &mut title_only {
        edit_foreground(row, row.capture_level(), |content| content.app = None);
    }
    let title_only = derive_classified(
        vec![clock(1, 0, 0, 10), title_only],
        QueryRange { start: 0, end: 10 },
        classifier(&[TITLE_RULE]),
    );
    assert!(
        matches!(&title_only.display(0).category, CategoryRef::Classified { category } if category.builtin_key == Some(BuiltinCategory::Learning)),
        "a window can match its available title without application metadata"
    );
    const CHILD: &str = r"format='quartz-rules/1'
[set]
key='user.child'
kind='classification'
name='Child'
parent='builtin.classification'
[[rule]]
id='code'
label='Treat editor as communication'
category='builtin:communication'
priority=50
when=[{field='app.exe_name',op='equals',value='code.exe'}]
";
    let child = derive_classified(
        vec![clock(1, 0, 0, 10), classified_window(1, 0, 10, "code.exe")],
        QueryRange { start: 0, end: 10 },
        classifier(&[CHILD]),
    );
    assert!(
        matches!(&child.display(0).category_source, CategorySource::Rule { rule } if rule.as_str() == "user.child/code@1"),
        "deeper rule wins equal priority"
    );
}
#[test]
fn classification_preserves_title_dependent_overlays_across_fact_slices() {
    use quartz_schema::{
        BuiltinCategory,
        query::{CategoryRef, CategorySource},
    };
    const TITLE_RULE: &str = r"format='quartz-rules/1'
[set]
key='user.titles'
kind='classification'
name='Titles'
parent='builtin.classification'
[[rule]]
id='read'
label='Reading title'
category='builtin:learning'
priority=60
when=[{field='title.raw',op='equals',value='document'}]
";
    let mut changed_title = classified_window(2, 10, 20, "code.exe");
    if let InputRow::Foreground(row) = &mut changed_title {
        edit_foreground(row, CaptureLevel::Full, |content| {
            std::sync::Arc::make_mut(content.app.as_mut().expect("application")).id =
                ApplicationId(1);
            content.title_id = Some(quartz_domain::facts::TitleId(2));
            content.title = Some("source code".into());
        });
    }
    let segments = derive_classified(
        vec![
            clock(1, 0, 0, 20),
            classified_window(1, 0, 10, "code.exe"),
            changed_title,
            InputRow::Availability {
                span: span(3, 2, 4),
                state: Availability::Idle,
            },
        ],
        QueryRange { start: 0, end: 20 },
        classifier(&[TITLE_RULE]),
    );
    assert_eq!(segments.segments.len(), 4);
    for segment in &segments.segments[..3] {
        assert!(matches!(
            &segments.project(segment).category,
            CategoryRef::Classified { category } if category.builtin_key == Some(BuiltinCategory::Learning)
        ));
        assert!(matches!(
            &segments.project(segment).category_source,
            CategorySource::Rule { rule } if rule.as_str() == "user.titles/read@1"
        ));
    }
    assert!(
        matches!(
            &segments.display(3).category_source,
            CategorySource::Rule { rule } if *rule.as_str() == format!("builtin.classification/vscode@{}", quartz_domain::rules::BUILTIN_CLASSIFICATION_REVISION)
        ),
        "a new title for the same application must be evaluated against the overlay"
    );
}

#[test]
fn day_tendencies_and_focus_continuity_and_category_projection_use_classification() {
    let mut rows = vec![
        clock(1, 0, 0, 110),
        classified_window(1, 0, 20, "code.exe"),
        classified_window(2, 20, 40, "winword.exe"),
        classified_window(3, 40, 50, "vlc.exe"),
        classified_window(4, 50, 60, "unknown.exe"),
        classified_window(5, 60, 100, "code.exe"),
        classified_window(6, 100, 110, "explorer.exe"),
    ];
    rows.push(InputRow::Availability {
        span: span(7, 70, 80),
        state: Availability::Idle,
    });
    let segments = derive_classified(rows, QueryRange { start: 0, end: 110 }, classifier(&[]));
    let calendar = test_day_calendar();
    let aggregate = DayAggregation::new(calendar, &segments);
    assert_eq!(aggregate.metrics.active_ms, 100);
    assert_eq!(aggregate.metrics.focus_ratio, 0.7);
    assert_eq!(aggregate.metrics.distract_ratio, 0.1);
    assert_eq!(aggregate.metrics.unclassified_ms, 10);
    assert_eq!(
        aggregate.metrics.longest_focus_ms, 40,
        "different focus categories stay continuous; idle breaks the later run"
    );
    assert_eq!(
        aggregate.calendar.hours[0]
            .categories
            .iter()
            .map(|bucket| bucket.duration_ms)
            .sum::<i64>(),
        100
    );
    let split = derive_classified(
        vec![
            clock(1, 0, 0, 20),
            classified_window(1, 0, 10, "code.exe"),
            classified_window(2, 10, 20, "devenv.exe"),
        ],
        QueryRange { start: 0, end: 20 },
        classifier(&[]),
    );
    let mut projection = TimelineProjection::default();
    for segment in &split.segments {
        projection.push(
            segment,
            &split.facts,
            quartz_schema::query::TimelineDetail::Category,
            30,
        );
    }
    let merged = projection.into_segments();
    assert_eq!(
        merged.len(),
        1,
        "category detail merges across apps and matching rules"
    );
    assert_eq!(
        merged[0].category_source,
        quartz_schema::query::CategorySource::Mixed
    );
    assert_eq!(merged[0].duration_ms, 20);
    let mut changed_metadata = split.clone();
    changed_metadata
        .facts
        .rename_category(&changed_metadata.segments[1], "Same category identity");
    let mut identity_projection = TimelineProjection::default();
    for segment in &changed_metadata.segments {
        identity_projection.push(
            segment,
            &changed_metadata.facts,
            quartz_schema::query::TimelineDetail::Category,
            30,
        );
    }
    assert_eq!(
        identity_projection.into_segments().len(),
        1,
        "category identity controls merging"
    );
    let mut separated = split;
    separated.segments[1].clock_segment_id = Some(ClockSegmentId(2));
    let aggregate = DayAggregation::new(test_day_calendar(), &separated);
    assert_eq!(
        aggregate.metrics.longest_focus_ms, 10,
        "clock boundary breaks focus continuity"
    );
}

fn test_day_calendar() -> DayCalendar {
    let mut calendar = DayCalendar::new(
        "1970-01-01".parse().expect("date"),
        crate::query::calendar::DayStartOffset::MIDNIGHT,
    )
    .expect("calendar");
    let offset = calendar.range.start;
    calendar.range.start -= offset;
    calendar.range.end -= offset;
    for hour in &mut calendar.hours {
        hour.start_utc_ms -= offset;
        hour.end_utc_ms -= offset;
    }
    calendar
}

#[test]
fn read_errors_day_offsets_and_missing_readers_keep_internal_protocol_codes() {
    for source in [
        ReadQueryError::InvalidSettings,
        ReadQueryError::InvalidFacts,
    ] {
        let error = RunQueryError::from(source);
        assert!(matches!(error, RunQueryError::Read { .. }));
        assert_eq!(error.kind(), crate::error::DataErrorKind::Internal);
    }
    let error = RunQueryError::from(
        crate::query::calendar::DayStartOffset::try_from(-1).expect_err("invalid offset"),
    );
    assert!(matches!(error, RunQueryError::InvalidDayOffset));
    assert_eq!(error.kind(), crate::error::DataErrorKind::Internal);
    let request = QueryRequest::Day(QueryDayRequest {
        local_date: "2025-01-02".parse().expect("date"),
    });
    let rules = quartz_domain::rules::registry::RuleRegistry::from_state(Default::default())
        .expect("empty rules")
        .snapshots()
        .load();
    let error = match QueryJob::start(
        crate::store::test_support::QUERY_LIMITS,
        &mut None,
        request,
        rules,
        || Ok(quartz_schema::state::Weekday::Monday),
    ) {
        Err(error) => error,
        Ok(_) => panic!("a query requires a reader"),
    };
    assert!(matches!(error, RunQueryError::ReaderUnavailable));
    assert_eq!(error.kind(), crate::error::DataErrorKind::Internal);
}

impl pipeline::DerivedSegments {
    fn project(&self, segment: &pipeline::DerivedSegment) -> quartz_schema::query::TimelineSegment {
        TimelineProjection::project(
            segment,
            &self.facts,
            quartz_schema::query::TimelineDetail::Raw,
        )
    }
    fn display(&self, index: usize) -> quartz_schema::query::TimelineSegment {
        TimelineProjection::project(
            &self.segments[index],
            &self.facts,
            quartz_schema::query::TimelineDetail::Raw,
        )
    }
}

fn annotation(
    id: u32,
    kind: quartz_schema::annotations::AnnotationKind,
    start: i64,
    end: i64,
    category: Option<i64>,
) -> InputRow {
    InputRow::Annotation(input::QueryAnnotation {
        id: quartz_schema::annotations::AnnotationId(
            format!("abcdef00-0000-4000-8000-{id:012x}")
                .parse()
                .expect("annotation UUID"),
        ),
        kind,
        range: QueryRange { start, end },
        category: category.map(quartz_domain::categories::CategoryId),
    })
}

#[test]
fn annotation_categories_restore_allowed_idle_and_preserve_ineligible_slices() {
    use quartz_schema::{
        BuiltinCategory,
        annotations::AnnotationKind,
        query::{CategoryRef, CategorySource},
    };
    let mut excluded = classified_window(2, 60, 80, "code.exe");
    if let InputRow::Foreground(row) = &mut excluded {
        edit_foreground(row, CaptureLevel::Excluded, |_| {});
    }
    let no_foreground = InputRow::Foreground(Foreground::new(
        span(3, 80, 100),
        ForegroundKind::NoForeground,
        CaptureLevel::Full,
        Default::default(),
    ));
    let segments = derive_classified(
        vec![
            clock(1, 0, 0, 100),
            classified_window(1, 0, 60, "code.exe"),
            excluded,
            no_foreground,
            InputRow::Availability {
                span: span(4, 20, 100),
                state: Availability::Idle,
            },
            annotation(1, AnnotationKind::CategoryOverride, 0, 100, Some(4)),
            annotation(2, AnnotationKind::ActiveOverride, 40, 100, Some(2)),
        ],
        QueryRange { start: 0, end: 100 },
        classifier(&[]),
    );
    let active = segments.display(0);
    assert_eq!(active.duration_ms, 20);
    assert_eq!(active.activity, Activity::Active);
    assert!(matches!(
        active.category_source,
        CategorySource::Annotation { .. }
    ));
    assert!(
        matches!(active.category, CategoryRef::Classified { category } if category.builtin_key == Some(BuiltinCategory::Entertainment))
    );
    let idle = segments.display(1);
    assert_eq!(idle.activity, Activity::Idle);
    assert!(matches!(idle.category_source, CategorySource::Rule { .. }));
    assert!(
        matches!(idle.category, CategoryRef::Classified { category } if category.builtin_key == Some(BuiltinCategory::Development))
    );
    let restored = segments.display(2);
    assert!(matches!(restored.activity, Activity::ActiveOverride { .. }));
    assert!(
        matches!(restored.category_source, CategorySource::Annotation { annotation } if annotation.0.to_string().ends_with("000000000001"))
    );
    assert!(
        matches!(restored.category, CategoryRef::Classified { category } if category.builtin_key == Some(BuiltinCategory::Entertainment))
    );
    assert_eq!(segments.display(3).activity, Activity::Excluded);
    assert_eq!(
        segments.display(3).category_source,
        CategorySource::Unclassified
    );
    assert_eq!(segments.display(4).activity, Activity::NoForeground);
    let day = DayAggregation::new(
        DayCalendar::new(
            "1970-01-01".parse().expect("date"),
            crate::query::calendar::DayStartOffset::MIDNIGHT,
        )
        .expect("day"),
        &segments,
    );
    assert_eq!(day.metrics.active_ms, 40);
    assert_eq!(day.metrics.distract_ratio, 1.0);
}

#[test]
fn active_override_uses_optional_category_or_rule_and_only_restores_idle() {
    use quartz_schema::{BuiltinCategory, annotations::AnnotationKind, query::CategoryRef};
    let segments = derive_classified(
        vec![
            clock(1, 0, 0, 80),
            classified_window(1, 0, 80, "code.exe"),
            InputRow::Availability {
                span: span(2, 0, 80),
                state: Availability::Idle,
            },
            InputRow::Availability {
                span: span(3, 60, 80),
                state: Availability::Stopped(StopReason::Locked),
            },
            annotation(1, AnnotationKind::ActiveOverride, 0, 20, None),
            annotation(2, AnnotationKind::ActiveOverride, 20, 80, Some(2)),
        ],
        QueryRange { start: 0, end: 80 },
        classifier(&[]),
    );
    assert!(
        matches!(segments.display(0).category, CategoryRef::Classified { category } if category.builtin_key == Some(BuiltinCategory::Development))
    );
    assert!(
        matches!(segments.display(1).category, CategoryRef::Classified { category } if category.builtin_key == Some(BuiltinCategory::Learning))
    );
    assert!(matches!(
        segments.display(2).activity,
        Activity::Stopped { .. }
    ));
    let day = DayAggregation::new(
        DayCalendar::new(
            "1970-01-01".parse().expect("date"),
            crate::query::calendar::DayStartOffset::MIDNIGHT,
        )
        .expect("day"),
        &segments,
    );
    assert_eq!(day.metrics.active_ms, 60);
    assert_eq!(day.metrics.longest_focus_ms, 60);
}

#[test]
fn offline_activity_fills_idle_stopped_gap_no_foreground_and_core_offline_as_a_union() {
    use quartz_schema::{annotations::AnnotationKind, query::CategoryRef};
    let segments = derive_classified(
        vec![
            clock(1, 0, 0, 100),
            classified_window(1, 0, 40, "code.exe"),
            InputRow::Availability {
                span: span(2, 20, 40),
                state: Availability::Idle,
            },
            InputRow::Availability {
                span: span(3, 40, 60),
                state: Availability::Stopped(StopReason::Locked),
            },
            InputRow::Gap {
                span: span(4, 60, 80),
                reason: quartz_domain::capture::GapReason::DatabaseError,
            },
            annotation(1, AnnotationKind::OfflineActivity, 10, 120, Some(2)),
            annotation(2, AnnotationKind::ActiveOverride, 30, 40, None),
            annotation(3, AnnotationKind::OfflineActivity, 120, 130, None),
        ],
        QueryRange { start: 0, end: 140 },
        classifier(&[]),
    );
    for segment in &segments.segments {
        let display = segments.project(segment);
        match display.start_utc_ms {
            0 | 10 => assert_eq!(display.activity, Activity::Active),
            30 => assert!(matches!(display.activity, Activity::ActiveOverride { .. })),
            130 => assert!(
                matches!(display.activity, Activity::Stopped { reasons } if reasons == vec![QueryStopReason::CoreOffline])
            ),
            _ => {
                assert!(matches!(display.activity, Activity::OfflineActivity { .. }));
                assert!(display.app.is_none());
                assert!(display.title.is_none());
            }
        }
    }
    assert_eq!(
        segments
            .segments
            .iter()
            .filter(|segment| matches!(segment.activity, pipeline::Activity::OfflineActivity(_)))
            .map(|segment| segment.span.duration_ms)
            .sum::<i64>(),
        100
    );
    let last_activity = segments
        .segments
        .iter()
        .find(|segment| segment.span.start_utc_ms == 120)
        .expect("unclassified offline");
    assert_eq!(
        segments.project(last_activity).category,
        CategoryRef::Unclassified
    );
    let day = DayAggregation::new(
        DayCalendar::in_zone(
            "1970-01-01".parse().expect("date"),
            crate::query::calendar::DayStartOffset::MIDNIGHT,
            jiff::tz::TimeZone::UTC,
        )
        .expect("day"),
        &segments,
    );
    assert_eq!(day.metrics.active_ms, 130);
    assert_eq!(day.metrics.unclassified_ms, 10);
    assert_eq!(day.metrics.longest_focus_ms, 100);
    assert_eq!(day.ranking[0].active_ms, 30);
    // Every piece in this millisecond-scale fixture is shorter than SWITCH_MIN_DWELL_MS.
    assert_eq!(day.metrics.switches_per_hour, 0.0);
    assert_eq!(
        day.calendar
            .hours
            .iter()
            .flat_map(|hour| &hour.categories)
            .map(|category| category.duration_ms)
            .sum::<i64>(),
        130
    );
}

#[test]
fn notes_and_dismissals_only_split_boundaries_and_annotation_sources_never_merge() {
    use quartz_schema::annotations::AnnotationKind;
    let rows = vec![
        clock(1, 0, 0, 100),
        classified_window(1, 0, 100, "code.exe"),
    ];
    let original = derive_classified(
        rows.clone(),
        QueryRange { start: 0, end: 100 },
        classifier(&[]),
    );
    let mut annotated = rows;
    annotated.extend([
        annotation(1, AnnotationKind::Note, 10, 60, None),
        annotation(2, AnnotationKind::DismissedAway, 40, 80, None),
    ]);
    let segments = derive_classified(
        annotated.clone(),
        QueryRange { start: 0, end: 100 },
        classifier(&[]),
    );
    let calendar = DayCalendar::new(
        "1970-01-01".parse().expect("date"),
        crate::query::calendar::DayStartOffset::MIDNIGHT,
    )
    .expect("day");
    assert_eq!(
        DayAggregation::new(calendar.clone(), &original).metrics,
        DayAggregation::new(calendar, &segments).metrics
    );
    assert!(
        segments
            .segments
            .iter()
            .all(|segment| segments.project(segment).category == original.display(0).category)
    );
    annotated.extend([
        annotation(3, AnnotationKind::CategoryOverride, 0, 50, Some(2)),
        annotation(4, AnnotationKind::CategoryOverride, 50, 100, Some(2)),
    ]);
    let segments = derive_classified(
        annotated,
        QueryRange { start: 0, end: 100 },
        classifier(&[]),
    );
    let mut projection = TimelineProjection::default();
    for segment in &segments.segments {
        projection.push(
            segment,
            &segments.facts,
            quartz_schema::query::TimelineDetail::Category,
            1000,
        );
    }
    let projected = projection.into_segments();
    assert_eq!(projected.len(), 2);
    assert_ne!(projected[0].category_source, projected[1].category_source);
}

#[test]
fn pending_away_uses_idle_availability_even_without_a_window_and_subtracts_stops() {
    const MINUTE_MS: i64 = 60_000;
    let segments = derive(
        vec![
            clock(1, 0, 0, 90 * MINUTE_MS),
            InputRow::Availability {
                span: span(1, 0, 90 * MINUTE_MS),
                state: Availability::Idle,
            },
            InputRow::Availability {
                span: span(2, 30 * MINUTE_MS, 60 * MINUTE_MS),
                state: Availability::Stopped(StopReason::Locked),
            },
            InputRow::Gap {
                span: span(3, 10 * MINUTE_MS, 20 * MINUTE_MS),
                reason: quartz_domain::capture::GapReason::DatabaseError,
            },
        ],
        QueryRange {
            start: 0,
            end: 90 * MINUTE_MS,
        },
    );
    let mut pending = pending_away::PendingAwayAccumulator::default();
    for segment in &segments.segments {
        pending.push(segment);
    }
    assert_eq!(
        pending.finish(),
        vec![
            quartz_schema::query::PendingAway {
                start_utc_ms: 0,
                end_utc_ms: 30 * MINUTE_MS,
                duration_ms: 30 * MINUTE_MS
            },
            quartz_schema::query::PendingAway {
                start_utc_ms: 60 * MINUTE_MS,
                end_utc_ms: 90 * MINUTE_MS,
                duration_ms: 30 * MINUTE_MS
            },
        ]
    );
}

#[test]
fn segment_details_keep_all_activity_states_without_display_merging() {
    use quartz_schema::annotations::AnnotationKind;
    let mut excluded = window(2, 70, 80);
    if let InputRow::Foreground(row) = &mut excluded {
        edit_foreground(row, CaptureLevel::Excluded, |_| {});
    }
    let derived = derive(
        vec![
            clock(1, 0, 0, 100),
            window(1, 0, 70),
            excluded,
            InputRow::Foreground(Foreground::new(
                span(3, 80, 100),
                ForegroundKind::NoForeground,
                CaptureLevel::Full,
                Default::default(),
            )),
            InputRow::Availability {
                span: span(4, 10, 40),
                state: Availability::Idle,
            },
            InputRow::Availability {
                span: span(5, 40, 60),
                state: Availability::Stopped(StopReason::Locked),
            },
            annotation(1, AnnotationKind::ActiveOverride, 20, 30, None),
            annotation(2, AnnotationKind::OfflineActivity, 50, 60, None),
        ],
        QueryRange { start: 0, end: 100 },
    );
    let request = QuerySegmentDetailRequest {
        start_utc_ms: 0,
        end_utc_ms: 100,
        app: None,
        window_instance: None,
    };
    let mut projection = details::SegmentDetailProjection::default();
    for segment in &derived.segments {
        projection.push(segment, &derived.facts, &request);
    }
    let (intervals, _) = projection.finish();
    assert_eq!(
        intervals
            .iter()
            .map(|interval| &interval.activity)
            .collect::<Vec<_>>(),
        vec![
            &Activity::Active,
            &Activity::Idle,
            &Activity::ActiveOverride {
                annotation: quartz_schema::annotations::AnnotationId(
                    "abcdef00-0000-4000-8000-000000000001"
                        .parse()
                        .expect("UUID")
                )
            },
            &Activity::Idle,
            &Activity::Stopped {
                reasons: vec![QueryStopReason::Locked]
            },
            &Activity::OfflineActivity {
                annotation: quartz_schema::annotations::AnnotationId(
                    "abcdef00-0000-4000-8000-000000000002"
                        .parse()
                        .expect("UUID")
                )
            },
            &Activity::Active,
            &Activity::Excluded,
            &Activity::NoForeground,
        ]
    );
}
#[test]
fn entity_details_use_seven_offset_days_across_dst_and_rank_titles() {
    let date: quartz_schema::topic::LocalDate = "2026-03-10".parse().expect("ending date");
    let offset = calendar::DayStartOffset::try_from(240).expect("04:00 offset");
    let zone = jiff::tz::TimeZone::get("America/Los_Angeles").expect("zone");
    let calendar =
        details::EntityCalendar::in_zone(date, offset, zone.clone()).expect("seven days");
    let range = calendar.range;
    let first: quartz_schema::topic::LocalDate = "2026-03-04".parse().expect("first date");
    let mut rows = vec![clock(1, range.start, range.start, range.end - range.start)];
    let mut day = first;
    let mut expected = Vec::new();
    for index in 0..quartz_schema::query::ENTITY_DETAIL_DAYS {
        let boundary = DayCalendar::in_zone(day, offset, zone.clone()).expect("day");
        let mut row = window(1, boundary.range.start, boundary.range.end);
        if let InputRow::Foreground(foreground) = &mut row {
            edit_foreground(foreground, CaptureLevel::Full, |content| {
                content.title = Some(format!("title-{index}").into());
                content.title_id = Some(quartz_domain::facts::TitleId(
                    i64::try_from(index).expect("title id"),
                ));
            });
        }
        rows.push(row);
        expected.push(quartz_schema::query::EntityDailyDuration {
            local_date: day,
            active_ms: boundary.range.end - boundary.range.start,
        });
        day = day.tomorrow().expect("next date");
    }
    let derived = derive(rows, range);
    let mut accumulator = details::EntityDetailAccumulator::new(
        details::EntitySelection::App {
            id: quartz_schema::query::ApplicationId(1),
        },
        calendar,
    );
    for segment in &derived.segments {
        accumulator.push(segment, &derived.facts);
    }
    let response = accumulator.finish(QueryVersions("test".into()));
    let daily = response.daily;
    let titles = response.titles;
    assert_eq!(daily, expected);
    assert_eq!(daily[3].active_ms, 23 * 60 * 60 * 1000);
    assert_eq!(titles.len(), quartz_schema::query::ENTITY_DETAIL_TOP_TITLES);
    assert_eq!(
        titles
            .iter()
            .map(|title| title.title.as_str())
            .collect::<Vec<_>>(),
        vec!["title-0", "title-1", "title-2", "title-4", "title-5"]
    );
    assert!(
        titles
            .windows(2)
            .all(|pair| pair[0].duration_ms >= pair[1].duration_ms)
    );
}

#[test]
fn entity_daily_duration_matches_day_queries_at_integer_clipping_boundaries() {
    let date = "2026-03-10".parse().expect("date");
    let zone = jiff::tz::TimeZone::get("America/Los_Angeles").expect("zone");
    let offset = calendar::DayStartOffset::try_from(240).expect("offset");
    let calendar = details::EntityCalendar::in_zone(date, offset, zone.clone()).expect("week");
    let range = calendar.range;
    let first = DayCalendar::in_zone("2026-03-04".parse().expect("date"), offset, zone.clone())
        .expect("first day");
    let boundary = first.range.end;
    let mut foreground = window(1, boundary - 40, boundary + 60);
    if let InputRow::Foreground(row) = &mut foreground {
        row.span.end_mono_ms = row.span.start_mono_ms + 3;
    }
    let rows = vec![
        clock(1, range.start, range.start, range.end - range.start),
        foreground,
        annotation(
            1,
            quartz_schema::annotations::AnnotationKind::Note,
            boundary - 20,
            boundary + 60,
            None,
        ),
    ];
    let derived = derive(rows.clone(), range);
    let mut accumulator = details::EntityDetailAccumulator::new(
        details::EntitySelection::App {
            id: quartz_schema::query::ApplicationId(1),
        },
        calendar,
    );
    for segment in &derived.segments {
        accumulator.push(segment, &derived.facts);
    }
    let response = accumulator.finish(QueryVersions("test".into()));
    let daily = response.daily;
    for daily in &daily {
        let calendar = DayCalendar::in_zone(daily.local_date, offset, zone.clone()).expect("day");
        let segments = derive(rows.clone(), calendar.range);
        let day = DayAggregation::new(calendar, &segments);
        assert_eq!(daily.active_ms, day.metrics.active_ms);
    }
    assert_eq!(daily[0].active_ms, 1);
    assert_eq!(daily[1].active_ms, 2);
}

#[test]
fn extraction_fields_classify_before_slicing_and_respect_missing_titles() {
    const EXTRACT: &str = "format='quartz-rules/1'\n[set]\nkey='user.extract'\nkind='extraction'\nname='Extract'\nparent='builtin.extraction'\n[[rule]]\nid='document'\nlabel='Named fields'\napp=[{field='app.exe_name',op='equals',value='unknown.exe'}]\npattern='^(?P<document>document) - (?P<project>Quartz) - (?P<profile>Work)$'";
    struct FieldCase {
        field: &'static str,
        value: &'static str,
    }
    for case in [
        FieldCase {
            field: "title.normalized",
            value: "document - Quartz - Work",
        },
        FieldCase {
            field: "doc.document",
            value: "document",
        },
        FieldCase {
            field: "doc.project",
            value: "Quartz",
        },
        FieldCase {
            field: "doc.profile",
            value: "Work",
        },
    ] {
        let rule = format!(
            "format='quartz-rules/1'\n[set]\nkey='user.extracted'\nkind='classification'\nname='Extracted fields'\nparent='builtin.classification'\n[[rule]]\nid='read'\nlabel='Read extracted field'\ncategory='builtin:learning'\nwhen=[{{field='{}',op='equals',value='{}'}}]",
            case.field, case.value
        );
        let mut rows = vec![clock(1, 0, 0, 40)];
        for id in 1..=4 {
            let mut input = classified_window(id, (id - 1) * 10, id * 10, "unknown.exe");
            if let InputRow::Foreground(row) = &mut input {
                let level = match id {
                    2 => CaptureLevel::TitleHidden,
                    3 => CaptureLevel::Excluded,
                    _ => CaptureLevel::Full,
                };
                edit_foreground(row, level, |content| {
                    content.title = (id != 4).then(|| "document - Quartz - Work".into());
                    content.title_id = (id != 4).then_some(quartz_domain::facts::TitleId(1));
                });
            }
            rows.push(input);
        }
        let segments = derive_classified(
            rows.clone(),
            QueryRange { start: 0, end: 40 },
            classifier(&[EXTRACT, &rule]),
        );
        assert!(
            matches!(
                segments.display(0).category,
                quartz_schema::query::CategoryRef::Classified { .. }
            ),
            "{}",
            case.field
        );
        for index in 1..4 {
            assert_eq!(
                segments.display(index).category,
                quartz_schema::query::CategoryRef::Unclassified,
                "{}",
                case.field
            );
        }
        let negated = rule.replace("op='equals'", "negate=true,op='equals'");
        let segments = derive_classified(
            rows,
            QueryRange { start: 0, end: 40 },
            classifier(&[EXTRACT, &negated]),
        );
        assert_eq!(
            segments.display(0).category,
            quartz_schema::query::CategoryRef::Unclassified
        );
        for index in [1, 3] {
            assert!(
                matches!(
                    segments.display(index).category,
                    quartz_schema::query::CategoryRef::Classified { .. }
                ),
                "{}",
                case.field
            );
        }
        assert_eq!(
            segments.display(2).category,
            quartz_schema::query::CategoryRef::Unclassified
        );
        assert_eq!(
            segments
                .segments
                .iter()
                .map(|segment| segments.project(segment).duration_ms)
                .sum::<i64>(),
            40
        );
    }
}

#[test]
fn builtin_manifest_rules_are_narrow_and_user_overrides_win() {
    const OVERRIDE: &str = "format='quartz-rules/1'\n[set]\nkey='user.manifest'\nkind='classification'\nname='Manifest override'\nparent='builtin.classification'\n[[override]]\ntarget='builtin.classification/notepad-cargo-manifest'\nlabel='Read Rust manifests'\ncategory='builtin:learning'\nwhen=[{field='app.exe_name',op='equals',value='notepad.exe'},{field='doc.document',op='equals',value='Cargo.toml'}]";
    struct ManifestCase {
        title: &'static str,
        exe: &'static str,
        expected: Option<quartz_schema::BuiltinCategory>,
    }
    for case in [
        ManifestCase {
            title: "Cargo.toml - Notepad",
            exe: "notepad.exe",
            expected: Some(quartz_schema::BuiltinCategory::Development),
        },
        ManifestCase {
            title: "pyproject.toml - Notepad",
            exe: "notepad.exe",
            expected: Some(quartz_schema::BuiltinCategory::Development),
        },
        ManifestCase {
            title: "notes.txt - Notepad",
            exe: "notepad.exe",
            expected: None,
        },
        ManifestCase {
            title: "My Cargo.toml notes - Notepad",
            exe: "notepad.exe",
            expected: None,
        },
        ManifestCase {
            title: "Cargo.toml - Notepad",
            exe: "unknown.exe",
            expected: None,
        },
    ] {
        let mut input = classified_window(1, 0, 10, case.exe);
        if let InputRow::Foreground(row) = &mut input {
            edit_foreground(row, CaptureLevel::Full, |content| {
                std::sync::Arc::make_mut(content.app.as_mut().expect("app")).display_name =
                    "Notepad".into();
                content.title = Some(case.title.into());
            });
        }
        let result = derive_classified(
            vec![clock(1, 0, 0, 10), input.clone()],
            QueryRange { start: 0, end: 10 },
            classifier(&[]),
        );
        let category = match result.display(0).category {
            quartz_schema::query::CategoryRef::Unclassified => None,
            quartz_schema::query::CategoryRef::Classified { category } => category.builtin_key,
        };
        assert_eq!(category, case.expected);
        if case.exe == "notepad.exe" && case.title.starts_with("Cargo.toml") {
            let result = derive_classified(
                vec![clock(1, 0, 0, 10), input],
                QueryRange { start: 0, end: 10 },
                classifier(&[OVERRIDE]),
            );
            assert!(
                matches!(&result.display(0).category_source, quartz_schema::query::CategorySource::Rule {rule} if rule.as_str() == "user.manifest/notepad-cargo-manifest@1")
            );
            assert!(
                matches!(&result.display(0).category, quartz_schema::query::CategoryRef::Classified {category} if category.builtin_key == Some(quartz_schema::BuiltinCategory::Learning))
            );
        }
    }
}

#[test]
fn document_app_merge_ignores_dirty_churn_and_preserves_raw_display_and_boundaries() {
    use quartz_domain::facts::{TitleId, WindowInstanceId};
    use quartz_schema::query::TimelineDetail;
    let mut first = classified_window(1, 0, 10, "code.exe");
    let mut second = classified_window(2, 10, 20, "code.exe");
    for input in [&mut first, &mut second] {
        let InputRow::Foreground(row) = input else {
            panic!("foreground")
        };
        let title = if row.span.id == FactId::from(1_i64) {
            "main.rs - Quartz - Visual Studio Code"
        } else {
            "● main.rs - Quartz - Visual Studio Code"
        };
        let id = row.span.id.get();
        edit_foreground(row, CaptureLevel::Full, |content| {
            content.window_instance = Some(WindowInstanceId(1));
            content.title_id = Some(TitleId(id));
            content.title = Some(title.into());
            std::sync::Arc::make_mut(content.app.as_mut().expect("app")).id = ApplicationId(1);
        });
    }
    let mut pipeline = Pipeline::new(QueryRange { start: 0, end: 20 }, classifier(&[]));
    for row in [clock(1, 0, 0, 20), first, second] {
        pipeline.ingest(row).expect("row");
    }
    pipeline.finish_input();
    while !pipeline.advance() {}
    let derived = pipeline.into_segments();
    let mut app = TimelineProjection::default();
    let mut raw = TimelineProjection::default();
    let request = QuerySegmentDetailRequest {
        start_utc_ms: 0,
        end_utc_ms: 20,
        app: None,
        window_instance: None,
    };
    let mut detail = details::SegmentDetailProjection::default();
    for segment in &derived.segments {
        app.push(segment, &derived.facts, TimelineDetail::App, 1);
        raw.push(segment, &derived.facts, TimelineDetail::Raw, 100);
        detail.push(segment, &derived.facts, &request);
    }
    let app = app.into_segments();
    let raw = raw.into_segments();
    assert_eq!(app.len(), 1, "document merge precedes pixel merge");
    assert_eq!(app[0].duration_ms, 20);
    let extraction = app[0].extraction.as_ref().expect("visible extraction");
    assert_eq!(extraction.document.as_deref(), Some("main.rs"));
    assert_eq!(extraction.project.as_deref(), Some("Quartz"));
    assert_eq!(extraction.dirty, Some(true));
    assert!(app[0].title.is_none());
    assert_eq!(raw.len(), 2);
    assert_eq!(
        raw,
        detail.finish().0,
        "raw detail preserves each original fact and extraction"
    );
    assert_eq!(
        raw[0].extraction.as_ref().expect("first").dirty,
        Some(false)
    );
    assert_eq!(
        raw[1].title.as_deref(),
        Some("● main.rs - Quartz - Visual Studio Code")
    );

    let mut boundaries = derived.clone();
    boundaries.segments[1].clock_segment_id = Some(ClockSegmentId(2));
    let mut app = TimelineProjection::default();
    for segment in &boundaries.segments {
        app.push(segment, &boundaries.facts, TimelineDetail::App, 100);
    }
    assert_eq!(
        app.into_segments().len(),
        2,
        "document merge respects clock segments"
    );
}

#[test]
fn extraction_projection_hides_private_fields_and_preserves_missing_and_empty() {
    use quartz_schema::query::{ExtractionStatus, TimelineDetail, TitleExtraction};
    for level in [
        CaptureLevel::Full,
        CaptureLevel::TitleHidden,
        CaptureLevel::Excluded,
    ] {
        for title in [None, Some("")] {
            let mut row = window(1, 0, 10);
            let InputRow::Foreground(foreground) = &mut row else {
                panic!("foreground")
            };
            edit_foreground(foreground, level, |content| {
                content.title = title.map(std::sync::Arc::from)
            });
            let derived = derive(
                vec![clock(1, 0, 0, 10), row],
                QueryRange { start: 0, end: 10 },
            );
            let raw = TimelineProjection::project(
                &derived.segments[0],
                &derived.facts,
                TimelineDetail::Raw,
            );
            let extraction = raw.extraction.expect("raw extraction shape");
            assert!(raw.document_ref.is_none());
            if level == CaptureLevel::Full {
                assert_eq!(
                    extraction.status,
                    Some(if title.is_none() {
                        ExtractionStatus::Unknown
                    } else {
                        ExtractionStatus::Empty
                    })
                );
                assert!(extraction.document.is_none());
            } else {
                assert_eq!(extraction, TitleExtraction::default());
            }
            assert!(
                TimelineProjection::project(
                    &derived.segments[0],
                    &derived.facts,
                    TimelineDetail::Category
                )
                .extraction
                .is_none()
            );
        }
    }
}

#[test]
fn app_merge_separates_documents_projects_profiles_case_and_unknown_titles() {
    use quartz_domain::facts::{TitleId, WindowInstanceId};
    use quartz_schema::query::TimelineDetail;
    struct Case {
        first: &'static str,
        second: &'static str,
        exe: &'static str,
        second_app: i64,
        expected: usize,
    }
    for case in [
        Case {
            first: "main.rs - Quartz - Visual Studio Code",
            second: "main.rs - Other - Visual Studio Code",
            exe: "code.exe",
            second_app: 1,
            expected: 2,
        },
        Case {
            first: "main.rs - Quartz - Visual Studio Code",
            second: "Main.rs - Quartz - Visual Studio Code",
            exe: "code.exe",
            second_app: 1,
            expected: 2,
        },
        Case {
            first: "café.rs - Quartz - Visual Studio Code",
            second: "cafe\u{301}.rs - Quartz - Visual Studio Code",
            exe: "code.exe",
            second_app: 1,
            expected: 1,
        },
        Case {
            first: "main.rs - Quartz - Visual Studio Code",
            second: "main.rs - Quartz - Visual Studio Code",
            exe: "code.exe",
            second_app: 2,
            expected: 2,
        },
        Case {
            first: "Page - Google Chrome - Personal",
            second: "Page - Google Chrome - Work",
            exe: "chrome.exe",
            second_app: 1,
            expected: 2,
        },
        Case {
            first: "Quartz (Workspace) - Visual Studio Code",
            second: "Other (Workspace) - Visual Studio Code",
            exe: "code.exe",
            second_app: 1,
            expected: 2,
        },
        Case {
            first: "Quartz (Workspace) - Visual Studio Code",
            second: "Quartz (Workspace) - Visual Studio Code",
            exe: "code.exe",
            second_app: 1,
            expected: 1,
        },
    ] {
        let mut first = classified_window(1, 0, 10, case.exe);
        let mut second = classified_window(2, 10, 20, case.exe);
        let InputRow::Foreground(row) = &mut first else {
            panic!("foreground")
        };
        edit_foreground(row, CaptureLevel::Full, |content| {
            content.title = Some(case.first.into())
        });
        let InputRow::Foreground(row) = &mut second else {
            panic!("foreground")
        };
        edit_foreground(row, CaptureLevel::Full, |content| {
            content.title = Some(case.second.into());
            content.title_id = Some(TitleId(2));
            content.window_instance = Some(WindowInstanceId(1));
            std::sync::Arc::make_mut(content.app.as_mut().expect("app")).id =
                ApplicationId(case.second_app);
        });
        let derived = derive_classified(
            vec![clock(1, 0, 0, 20), first, second],
            QueryRange { start: 0, end: 20 },
            classifier(&[]),
        );
        let mut projection = TimelineProjection::default();
        for segment in &derived.segments {
            projection.push(segment, &derived.facts, TimelineDetail::App, 100);
        }
        assert_eq!(
            projection.into_segments().len(),
            case.expected,
            "{} followed by {}",
            case.first,
            case.second
        );
    }
}

#[test]
fn document_merges_keep_category_source_idle_gap_and_utc_boundaries() {
    use quartz_schema::{annotations::AnnotationKind, query::TimelineDetail};
    for boundary in [
        InputRow::Availability {
            span: span(2, 10, 20),
            state: Availability::Idle,
        },
        InputRow::Gap {
            span: span(2, 10, 20),
            reason: quartz_domain::capture::GapReason::EventOverload,
        },
        annotation(1, AnnotationKind::CategoryOverride, 10, 20, Some(1)),
        annotation(1, AnnotationKind::CategoryOverride, 10, 20, Some(2)),
    ] {
        let derived = derive_classified(
            vec![
                clock(1, 0, 0, 30),
                classified_window(1, 0, 30, "code.exe"),
                boundary,
            ],
            QueryRange { start: 0, end: 30 },
            classifier(&[]),
        );
        for detail in [TimelineDetail::App, TimelineDetail::Raw] {
            let mut projection = TimelineProjection::default();
            for segment in &derived.segments {
                projection.push(segment, &derived.facts, detail, 100);
            }
            assert_eq!(
                projection.into_segments().len(),
                3,
                "boundary survives {detail:?}"
            );
        }
    }
    let mut derived = derive(
        vec![
            clock(1, 0, 0, 30),
            window(1, 0, 30),
            InputRow::Availability {
                span: span(2, 10, 20),
                state: Availability::Idle,
            },
        ],
        QueryRange { start: 0, end: 30 },
    );
    derived.segments[1].activity = pipeline::Activity::Active;
    derived.segments[1].span.start_utc_ms += 1;
    let mut projection = TimelineProjection::default();
    for segment in &derived.segments {
        projection.push(segment, &derived.facts, TimelineDetail::App, 1);
    }
    assert_eq!(
        projection.into_segments().len(),
        2,
        "UTC gap survives document merge"
    );
}

fn unclassified_request(
    group_by: quartz_schema::query::UnclassifiedGroupBy,
) -> quartz_schema::query::QueryUnclassifiedRequest {
    quartz_schema::query::QueryUnclassifiedRequest {
        start_date: "1970-01-01".parse().expect("date"),
        end_date: "1970-01-02".parse().expect("date"),
        group_by,
        search: None,
    }
}
fn grouped_unclassified(
    derived: &pipeline::DerivedSegments,
    request: &quartz_schema::query::QueryUnclassifiedRequest,
) -> Vec<quartz_schema::query::UnclassifiedItem> {
    let mut accumulator = super::unclassified::UnclassifiedAccumulator::new(request);
    for segment in &derived.segments {
        accumulator.push(segment, &derived.facts);
    }
    accumulator
        .finish()
        .into_iter()
        .map(|group| {
            group
                .into_item(
                    quartz_schema::query::ReferenceRange {
                        start_utc_ms: 0,
                        end_utc_ms: 1000,
                    },
                    &quartz_schema::query::QueryVersions("test".into()),
                )
                .expect("group projection")
        })
        .collect()
}
#[test]
fn unclassified_orders_active_durations_and_identity_ties_and_caps_chronological_samples() {
    use quartz_schema::query::{UnclassifiedGroupBy, WorkEntity};
    let mut rows = vec![clock(1, 0, 0, 1000)];
    for index in (0..8).rev() {
        let mut input = classified_window(index + 1, index * 10, index * 10 + 10, "msedge.exe");
        if let InputRow::Foreground(row) = &mut input {
            edit_foreground(row, CaptureLevel::Full, |content| {
                std::sync::Arc::make_mut(content.app.as_mut().expect("app")).id = ApplicationId(2);
            });
        }
        rows.push(input);
    }
    rows.push(classified_window(3, 100, 120, "msedge.exe"));
    rows.push(classified_window(1, 130, 150, "msedge.exe"));
    let derived = derive_classified(
        rows,
        QueryRange {
            start: 0,
            end: 1000,
        },
        classifier(&[]),
    );
    let items = grouped_unclassified(&derived, &unclassified_request(UnclassifiedGroupBy::App));
    assert_eq!(
        items.iter().map(|item| item.active_ms).collect::<Vec<_>>(),
        vec![80, 20, 20]
    );
    let ids: Vec<_> = items
        .iter()
        .map(|item| match item.entity {
            WorkEntity::App { id, .. } => id.0,
            _ => panic!("app group"),
        })
        .collect();
    assert_eq!(ids, vec![2, 1, 3]);
    assert_eq!(
        items[0].sample_ranges.len(),
        quartz_schema::query::UNCLASSIFIED_MAX_SAMPLES
    );
    assert_eq!(
        items[0]
            .sample_ranges
            .iter()
            .map(|sample| sample.start_utc_ms)
            .collect::<Vec<_>>(),
        vec![0, 10, 20, 30, 40]
    );
    let documents = grouped_unclassified(
        &derived,
        &unclassified_request(UnclassifiedGroupBy::Document),
    );
    assert_eq!(
        documents.iter().map(|item| item.active_ms).sum::<i64>(),
        120
    );
}
#[test]
fn unclassified_search_folds_visible_names_documents_projects_and_profiles() {
    use quartz_schema::query::UnclassifiedGroupBy;
    const EXTRACTOR: &str = "format='quartz-rules/1'\n[set]\nkey='user.search'\nkind='extraction'\nname='Search fields'\n[[rule]]\nid='parts'\nlabel='Parts'\napp=[{field='app.exe_name',op='equals',value='msedge.exe'}]\npattern='\\A(?P<document>[^|]+)\\|(?P<project>[^|]+)\\|(?P<profile>[^|]+)\\z'";
    let mut input = classified_window(1, 0, 100, "msedge.exe");
    if let InputRow::Foreground(row) = &mut input {
        edit_foreground(row, CaptureLevel::Full, |content| {
            content.title = Some("Ｓｔｒａße.rs|ＰＲＯＪＥＣＴ|ＷＯＲＫ".into());
            std::sync::Arc::make_mut(content.app.as_mut().expect("app")).display_name =
                "ＥＤＩＴＯＲ".into();
        });
    }
    let derived = derive_classified(
        vec![clock(1, 0, 0, 100), input],
        QueryRange { start: 0, end: 100 },
        classifier(&[EXTRACTOR]),
    );
    let mut request = unclassified_request(UnclassifiedGroupBy::Document);
    for search in ["STRASSE", "project", "work", "editor", "ＭＳＥＤＧＥ", ""] {
        request.search = Some(search.into());
        assert_eq!(
            grouped_unclassified(&derived, &request).len(),
            1,
            "search {search}"
        );
    }
    request.search = Some("missing".into());
    assert!(grouped_unclassified(&derived, &request).is_empty());
    request.group_by = UnclassifiedGroupBy::App;
    request.search = Some("strasse".into());
    assert!(grouped_unclassified(&derived, &request).is_empty());
}
#[test]
fn unclassified_sample_selection_orders_utc_before_clock_identity() {
    use quartz_schema::query::UnclassifiedGroupBy;
    let mut later = classified_window(2, 100, 120, "msedge.exe");
    if let InputRow::Foreground(row) = &mut later {
        row.span.segment = ClockSegmentId(2);
        row.span.start_utc_ms = 0;
        row.span.end_utc_ms = 20;
        edit_foreground(row, CaptureLevel::Full, |content| {
            std::sync::Arc::make_mut(content.app.as_mut().expect("app")).id = ApplicationId(1)
        });
    }
    let derived = derive_classified(
        vec![
            clock(1, 0, 0, 100),
            clock(2, 0, 100, 100),
            classified_window(1, 20, 40, "msedge.exe"),
            later,
        ],
        QueryRange { start: 0, end: 100 },
        classifier(&[]),
    );
    let items = grouped_unclassified(&derived, &unclassified_request(UnclassifiedGroupBy::App));
    assert_eq!(items[0].active_ms, 40);
    assert_eq!(
        items[0]
            .sample_ranges
            .iter()
            .map(|sample| sample.start_utc_ms)
            .collect::<Vec<_>>(),
        vec![0, 20]
    );
    assert_eq!(
        items[0].sample_ranges[0].clock_segment_id,
        Some(quartz_schema::query::ClockSegmentId(2))
    );
}

#[test]
fn entity_detail_ignores_rounded_zero_duration_titles() {
    let calendar = details::EntityCalendar::in_zone(
        "2026-03-10".parse().expect("date"),
        calendar::DayStartOffset::MIDNIGHT,
        jiff::tz::TimeZone::UTC,
    )
    .expect("calendar");
    let start = calendar.range.start;
    let mut row = window(1, start, start + 100);
    if let InputRow::Foreground(foreground) = &mut row {
        foreground.span.end_mono_ms = foreground.span.start_mono_ms + 1;
    }
    let derived = derive(
        vec![clock(1, start, start, 100), row],
        QueryRange {
            start,
            end: start + 1,
        },
    );
    assert!(
        derived
            .segments
            .iter()
            .any(|segment| segment.activity.is_active() && segment.span.duration_ms == 0)
    );
    let mut accumulator = details::EntityDetailAccumulator::new(
        details::EntitySelection::App {
            id: quartz_schema::query::ApplicationId(1),
        },
        calendar,
    );
    for segment in &derived.segments {
        accumulator.push(segment, &derived.facts);
    }
    let response = accumulator.finish(QueryVersions("test".into()));
    assert!(response.titles.is_empty());
    assert!(response.rules.is_empty());
    assert!(response.extraction.is_empty());
}

#[test]
fn rejected_search_identity_is_normalized_once() {
    let derived = derive(
        vec![clock(1, 0, 0, 100), window(1, 0, 100)],
        QueryRange { start: 0, end: 100 },
    );
    let request = quartz_schema::query::QueryUnclassifiedRequest {
        start_date: "2025-01-02".parse().expect("start"),
        end_date: "2025-01-03".parse().expect("end"),
        group_by: quartz_schema::query::UnclassifiedGroupBy::App,
        search: Some("does not match".into()),
    };
    let mut accumulator = UnclassifiedAccumulator::new(&request);
    let segment = derived
        .segments
        .iter()
        .find(|segment| segment.activity.is_active())
        .expect("active");
    accumulator.push(segment, &derived.facts);
    let once = accumulator.search_evaluations.get();
    assert!(once > 0);
    for _ in 0..100 {
        accumulator.push(segment, &derived.facts);
    }
    assert_eq!(accumulator.search_evaluations.get(), once);
    assert!(accumulator.finish().is_empty());
}

#[test]
fn range_completion_measures_aggregation_and_page_encoding() {
    use crate::store::query::test_support::{FIXTURE_DATE, QueryFixture};
    let mut fixture = QueryFixture::new(200);
    let date: quartz_schema::topic::LocalDate = FIXTURE_DATE.parse().expect("date");
    let mut job = fixture.start(QueryRequest::Range(
        quartz_schema::query::QueryRangeRequest {
            start_date: date,
            end_date: date.checked_add(jiff::Span::new().days(2)).expect("end"),
            bucket: quartz_schema::query::RangeBucket::Day,
            dimensions: vec![
                quartz_schema::query::RangeDimension::App,
                quartz_schema::query::RangeDimension::Document,
            ],
        },
    ));
    loop {
        timing::MEASURED_STAGES.with_borrow_mut(Vec::clear);
        if let Some(response) = job.advance().expect("advance") {
            let QueryResponse::Range(page) = response else {
                panic!("range response")
            };
            assert!(page.truncated, "fixture exceeds per-dimension cap");
            timing::MEASURED_STAGES.with_borrow(|stages| {
                assert!(
                    stages.ends_with(&[QueryStage::Aggregate, QueryStage::PageEncode]),
                    "final operations must be measured: {stages:?}"
                );
            });
            break;
        }
    }
    fixture
        .store
        .return_query_reader(job.finish().expect("finish"));
}

#[test]
fn document_details_filter_before_projection_with_normalized_optional_fields() {
    use documents::DocumentIdentity;
    const EXTRACTOR: &str = r"format='quartz-rules/1'
[set]
key='user.detail'
kind='extraction'
name='Document detail'
[[rule]]
id='parts'
label='Named fields'
app=[{field='app.exe_name',op='equals',value='unknown.exe'}]
pattern='\A(?P<document>[^|]+)(?:\|(?P<project>[^|]+))?(?:\|(?P<profile>[^|]+))?\z'";
    let date = "2026-03-10".parse().expect("date");
    let zone = jiff::tz::TimeZone::UTC;
    let calendar =
        details::EntityCalendar::in_zone(date, calendar::DayStartOffset::MIDNIGHT, zone.clone())
            .expect("calendar");
    let start = calendar.range.start;
    let mut rows = vec![clock(1, start, start, 30)];
    let mut at = start;
    for (index, title) in ["Cafe\u{301}|Re\u{301}po|Pe\u{301}rson", "Café", "Café|Répo"]
        .into_iter()
        .enumerate()
    {
        let id = i64::try_from(index + 1).expect("fact ID");
        let mut input = classified_window(id, at, at + 10, "unknown.exe");
        if let InputRow::Foreground(row) = &mut input {
            edit_foreground(row, CaptureLevel::Full, |content| {
                content.title = Some(title.into());
                content.title_id = Some(quartz_domain::facts::TitleId(id));
                std::sync::Arc::make_mut(content.app.as_mut().expect("app")).id = ApplicationId(1);
            });
        }
        rows.push(input);
        at += 10;
    }
    let derived = derive_classified(
        rows,
        QueryRange { start, end: at },
        classifier(&[EXTRACTOR]),
    );
    assert_eq!(derived.segments.len(), 3);
    let selected = DocumentIdentity {
        app: quartz_schema::query::ApplicationId(1),
        document: "Café".into(),
        project: Some("Répo".into()),
        profile: Some("Pérson".into()),
    };
    assert_eq!(
        DocumentIdentity::new(
            selected.app,
            &derived.facts.extraction(&derived.segments[0])
        ),
        Some(selected.clone())
    );
    struct Case {
        identity: DocumentIdentity,
        expected_segments: usize,
    }
    let cases = [
        Case {
            identity: selected.clone(),
            expected_segments: 1,
        },
        Case {
            identity: DocumentIdentity {
                app: quartz_schema::query::ApplicationId(2),
                ..selected.clone()
            },
            expected_segments: 0,
        },
        Case {
            identity: DocumentIdentity {
                document: "Other".into(),
                ..selected.clone()
            },
            expected_segments: 0,
        },
        Case {
            identity: DocumentIdentity {
                project: None,
                ..selected.clone()
            },
            expected_segments: 0,
        },
        Case {
            identity: DocumentIdentity {
                profile: None,
                ..selected.clone()
            },
            expected_segments: 1,
        },
        Case {
            identity: DocumentIdentity {
                project: None,
                profile: None,
                ..selected.clone()
            },
            expected_segments: 1,
        },
        Case {
            identity: DocumentIdentity {
                project: Some(String::new()),
                profile: None,
                ..selected
            },
            expected_segments: 0,
        },
    ];
    for case in cases {
        let expected: Vec<_> = derived
            .segments
            .iter()
            .filter(|segment| {
                let projected = TimelineProjection::project(
                    segment,
                    &derived.facts,
                    quartz_schema::query::TimelineDetail::Raw,
                );
                segment.activity.is_active()
                    && segment.span.duration_ms > 0
                    && DocumentIdentity::from_segment(&projected).as_ref() == Some(&case.identity)
            })
            .collect();
        assert_eq!(
            expected.len(),
            case.expected_segments,
            "fixture identity {:?}",
            case.identity
        );
        let mut accumulator = details::EntityDetailAccumulator::new(
            details::EntitySelection::Document {
                identity: case.identity.clone(),
            },
            details::EntityCalendar::in_zone(
                date,
                calendar::DayStartOffset::MIDNIGHT,
                zone.clone(),
            )
            .expect("calendar"),
        );
        pipeline::PROJECTED_SEGMENTS.set(0);
        for segment in &derived.segments {
            accumulator.push(segment, &derived.facts);
        }
        assert_eq!(
            pipeline::PROJECTED_SEGMENTS.get(),
            expected.len(),
            "identity {:?}",
            case.identity
        );
        let response = accumulator.finish(QueryVersions("test".into()));
        assert_eq!(
            response.daily.iter().map(|day| day.active_ms).sum::<i64>(),
            expected
                .iter()
                .map(|segment| segment.span.duration_ms)
                .sum::<i64>()
        );
    }
}

#[test]
fn frame_fit_helpers_truncate_longest_list_and_set_truncated() {
    #[derive(serde::Serialize)]
    struct Single {
        items: Vec<String>,
        truncated: bool,
    }
    let single = Single {
        items: (0..20).map(|i| format!("item-{i:04}-payload")).collect(),
        truncated: false,
    };
    let fitted =
        fit_single_list(single, 120, |r| &mut r.items, |r| r.truncated = true).expect("fit single");
    assert!(fitted.truncated);
    assert!(!fitted.items.is_empty() && fitted.items.len() < 20);
    assert!(serde_json::to_vec(&fitted).expect("json").len() <= 120);

    #[derive(serde::Serialize)]
    struct Dual {
        short: Vec<String>,
        long: Vec<String>,
        truncated: bool,
    }
    let dual = Dual {
        short: vec!["keep-0".into(), "keep-1".into()],
        long: (0..20).map(|i| format!("long-{i:04}-payload")).collect(),
        truncated: false,
    };
    let fitted = fit_two_lists(
        dual,
        180,
        |r| &mut r.short,
        |r| &mut r.long,
        |r| r.truncated = true,
    )
    .expect("fit two");
    assert!(fitted.truncated);
    assert_eq!(fitted.short.len(), 2, "shorter list preserved first");
    assert!(fitted.long.len() < 20);
    assert!(serde_json::to_vec(&fitted).expect("json").len() <= 180);

    let bucket_date: quartz_schema::topic::LocalDate = "2025-01-02".parse().expect("date");
    let range = QueryRangeResponse {
        time_zone: "UTC".into(),
        day_start_offset_min: 0,
        reference_range: None,
        buckets: vec![quartz_schema::query::RangeSummaryBucket {
            start_date: bucket_date,
            end_date: bucket_date.tomorrow().expect("end"),
            active_ms: 10_000,
            groups: (0..20)
                .map(|i| quartz_schema::query::RangeGroup {
                    dimension: quartz_schema::query::RangeDimension::App,
                    entity: quartz_schema::query::RangeEntity::Work(
                        quartz_schema::query::WorkEntity::App {
                            id: quartz_schema::query::ApplicationId(i + 1),
                            exe_name: Some(format!("app-{i}.exe")),
                            display_name: format!("Application {i}"),
                        },
                    ),
                    active_ms: 500,
                })
                .collect(),
        }],
        versions: QueryVersions("v".into()),
        truncated: false,
    };
    let fitted = fit_range_response(range, 800).expect("fit range");
    assert!(fitted.truncated);
    assert_eq!(fitted.buckets.len(), 1);
    assert_eq!(fitted.buckets[0].active_ms, 10_000);
    assert!(fitted.buckets[0].groups.len() < 20);
    assert!(serde_json::to_vec(&fitted).expect("json").len() <= 800);
}

#[test]
fn application_switches_ignore_transient_pieces_and_reset_across_gaps() {
    const HOUR_MS: f64 = 3_600_000.0;
    const DWELL_MS: i64 = 10_000;
    const MIN_DWELL_MS: i64 = 2_000;
    const TRANSIT_MS: i64 = 300;
    const SHORT_APP_MS: i64 = 1_000;
    const NO_FOREGROUND_MS: i64 = 5;
    const GAP_MS: i64 = 1_000;
    const APP_A: i64 = 1;
    const APP_B: i64 = 2;
    const APP_EXPLORER: i64 = 3;

    let app_window = |fact_id: i64, app_id: i64, start: i64, end: i64, exe: &str| {
        let mut input = classified_window(fact_id, start, end, exe);
        if let InputRow::Foreground(row) = &mut input {
            edit_foreground(row, CaptureLevel::Full, |content| {
                std::sync::Arc::make_mut(content.app.as_mut().expect("app")).id =
                    ApplicationId(app_id);
            });
        }
        input
    };
    let no_foreground = |fact_id: i64, start: i64, end: i64| {
        InputRow::Foreground(Foreground::new(
            span(fact_id, start, end),
            ForegroundKind::NoForeground,
            CaptureLevel::Full,
            Default::default(),
        ))
    };
    let assert_switches = |label: &str,
                           end: i64,
                           rows: Vec<InputRow>,
                           expected_active_ms: i64,
                           expected_switches: u32| {
        let segments = derive(rows, QueryRange { start: 0, end });
        let day = DayAggregation::new(test_day_calendar(), &segments);
        assert_eq!(day.metrics.active_ms, expected_active_ms, "{label}");
        let expected_rate = f64::from(expected_switches) * HOUR_MS
            / f64::from(u32::try_from(expected_active_ms).expect("active duration fits u32"));
        assert_eq!(day.metrics.switches_per_hour, expected_rate, "{label}");
    };

    // A(10 s) -> explorer(300 ms) -> B(10 s) = 1 switch.
    let end = 2 * DWELL_MS + TRANSIT_MS;
    assert_switches(
        "single switch across task switcher transit",
        end,
        vec![
            clock(1, 0, 0, end),
            app_window(1, APP_A, 0, DWELL_MS, "code.exe"),
            app_window(
                2,
                APP_EXPLORER,
                DWELL_MS,
                DWELL_MS + TRANSIT_MS,
                "explorer.exe",
            ),
            app_window(3, APP_B, DWELL_MS + TRANSIT_MS, end, "chrome.exe"),
        ],
        end,
        1,
    );

    // A -> B -> A with transits = 2 switches.
    let b_start = DWELL_MS + TRANSIT_MS;
    let b_end = b_start + DWELL_MS;
    let a2_start = b_end + TRANSIT_MS;
    let end = a2_start + DWELL_MS;
    assert_switches(
        "round-trip switch with transits",
        end,
        vec![
            clock(1, 0, 0, end),
            app_window(1, APP_A, 0, DWELL_MS, "code.exe"),
            app_window(2, APP_EXPLORER, DWELL_MS, b_start, "explorer.exe"),
            app_window(3, APP_B, b_start, b_end, "chrome.exe"),
            app_window(4, APP_EXPLORER, b_end, a2_start, "explorer.exe"),
            app_window(5, APP_A, a2_start, end, "code.exe"),
        ],
        end,
        2,
    );

    // A(10 s) -> B(1 s) -> A(10 s) = 0 switches.
    let a2_start = DWELL_MS + SHORT_APP_MS;
    let end = a2_start + DWELL_MS;
    assert_switches(
        "brief peek at another app and back",
        end,
        vec![
            clock(1, 0, 0, end),
            app_window(1, APP_A, 0, DWELL_MS, "code.exe"),
            app_window(2, APP_B, DWELL_MS, a2_start, "chrome.exe"),
            app_window(3, APP_A, a2_start, end, "code.exe"),
        ],
        end,
        0,
    );

    // A(10 s) -> no-foreground(5 ms) -> A(10 s) = 0 switches.
    let a2_start = DWELL_MS + NO_FOREGROUND_MS;
    let end = a2_start + DWELL_MS;
    assert_switches(
        "brief no-foreground flicker",
        end,
        vec![
            clock(1, 0, 0, end),
            app_window(1, APP_A, 0, DWELL_MS, "code.exe"),
            no_foreground(2, DWELL_MS, a2_start),
            app_window(3, APP_A, a2_start, end, "code.exe"),
        ],
        2 * DWELL_MS,
        0,
    );

    // A(10 s) -> no-foreground(5 ms) -> B(10 s) = 1 switch: the flicker bridges the chain.
    let b_start = DWELL_MS + NO_FOREGROUND_MS;
    let end = b_start + DWELL_MS;
    assert_switches(
        "no-foreground flicker between two apps",
        end,
        vec![
            clock(1, 0, 0, end),
            app_window(1, APP_A, 0, DWELL_MS, "code.exe"),
            no_foreground(2, DWELL_MS, b_start),
            app_window(3, APP_B, b_start, end, "chrome.exe"),
        ],
        2 * DWELL_MS,
        1,
    );

    // A(10 s) -> gap -> B(10 s) = 0 switches.
    let b_start = DWELL_MS + GAP_MS;
    let end = b_start + DWELL_MS;
    assert_switches(
        "gap resets dwell chain",
        end,
        vec![
            clock(1, 0, 0, end),
            app_window(1, APP_A, 0, DWELL_MS, "code.exe"),
            InputRow::Gap {
                span: span(2, DWELL_MS, b_start),
                reason: quartz_domain::capture::GapReason::EventOverload,
            },
            app_window(3, APP_B, b_start, end, "chrome.exe"),
        ],
        2 * DWELL_MS,
        0,
    );

    // Non-contiguous active slices without an intervening inactive slice also reset the chain.
    let mut gapped = derive(
        vec![
            clock(1, 0, 0, 2 * DWELL_MS),
            app_window(1, APP_A, 0, DWELL_MS, "code.exe"),
            app_window(2, APP_B, DWELL_MS, 2 * DWELL_MS, "chrome.exe"),
        ],
        QueryRange {
            start: 0,
            end: 2 * DWELL_MS,
        },
    );
    gapped.segments[1].span.start_utc_ms += 1;
    let day = DayAggregation::new(test_day_calendar(), &gapped);
    assert_eq!(day.metrics.active_ms, 2 * DWELL_MS);
    assert_eq!(day.metrics.switches_per_hour, 0.0, "UTC gap resets chain");

    // A(10 s) -> B(2 s exactly) = 1 switch.
    let end = DWELL_MS + MIN_DWELL_MS;
    assert_switches(
        "dwell threshold boundary is inclusive",
        end,
        vec![
            clock(1, 0, 0, end),
            app_window(1, APP_A, 0, DWELL_MS, "code.exe"),
            app_window(2, APP_B, DWELL_MS, end, "chrome.exe"),
        ],
        end,
        1,
    );

    const PIECE_MS: i64 = 500;
    for (b_pieces, expected_switches) in [(3, 0), (4, 1), (6, 1)] {
        let end = MIN_DWELL_MS + b_pieces * PIECE_MS;
        let mut rows = vec![clock(1, 0, 0, end)];
        for index in 0..4 + b_pieces {
            let (app, exe) = if index < 4 {
                (APP_A, "code.exe")
            } else {
                (APP_B, "chrome.exe")
            };
            rows.push(app_window(
                index + 1,
                app,
                index * PIECE_MS,
                (index + 1) * PIECE_MS,
                exe,
            ));
        }
        assert_switches(
            &format!("continuous dwell across {b_pieces} short target pieces"),
            end,
            rows,
            end,
            expected_switches,
        );
    }

    for (return_ms, expected_switches) in [(PIECE_MS, 1), (MIN_DWELL_MS, 2)] {
        let end = 2 * MIN_DWELL_MS + return_ms;
        assert_switches(
            "return to the previous app needs its own dwell threshold",
            end,
            vec![
                clock(1, 0, 0, end),
                app_window(1, APP_A, 0, MIN_DWELL_MS, "code.exe"),
                app_window(2, APP_B, MIN_DWELL_MS, 2 * MIN_DWELL_MS, "chrome.exe"),
                app_window(3, APP_A, 2 * MIN_DWELL_MS, end, "code.exe"),
            ],
            end,
            expected_switches,
        );
    }

    let end = 2 * MIN_DWELL_MS + 3 * PIECE_MS;
    assert_switches(
        "separate visits to the same app do not accumulate dwell",
        end,
        vec![
            clock(1, 0, 0, end),
            app_window(1, APP_A, 0, MIN_DWELL_MS, "code.exe"),
            app_window(
                2,
                APP_B,
                MIN_DWELL_MS,
                MIN_DWELL_MS + 3 * PIECE_MS,
                "chrome.exe",
            ),
            app_window(
                3,
                APP_EXPLORER,
                MIN_DWELL_MS + 3 * PIECE_MS,
                MIN_DWELL_MS + 4 * PIECE_MS,
                "explorer.exe",
            ),
            app_window(4, APP_B, MIN_DWELL_MS + 4 * PIECE_MS, end, "chrome.exe"),
        ],
        end,
        0,
    );

    for (label, middle, expected_switches) in [
        (
            "idle resets accumulated dwell",
            InputRow::Availability {
                span: span(3, 3_000, 4_000),
                state: Availability::Idle,
            },
            0,
        ),
        (
            "gap resets accumulated dwell",
            InputRow::Gap {
                span: span(3, 3_000, 4_000),
                reason: quartz_domain::capture::GapReason::EventOverload,
            },
            0,
        ),
        (
            "brief no-foreground preserves accumulated active dwell",
            no_foreground(3, 3_000, 4_000),
            1,
        ),
    ] {
        assert_switches(
            label,
            5_000,
            vec![
                clock(1, 0, 0, 5_000),
                app_window(1, APP_A, 0, 2_000, "code.exe"),
                app_window(2, APP_B, 2_000, 5_000, "chrome.exe"),
                middle,
            ],
            4_000,
            expected_switches,
        );
    }

    for boundary in [1_000, 2_000, 3_000] {
        let end = 4_000;
        let mut rows = vec![
            clock(1, 0, 0, boundary),
            clock(2, boundary, boundary, end - boundary),
        ];
        for index in 0..4 {
            let start = index * 1_000;
            let (app, exe) = if index < 2 {
                (APP_A, "code.exe")
            } else {
                (APP_B, "chrome.exe")
            };
            let mut row = app_window(index + 1, app, start, start + 1_000, exe);
            if let InputRow::Foreground(row) = &mut row {
                row.span.segment = ClockSegmentId(if start < boundary { 1 } else { 2 });
            }
            rows.push(row);
        }
        assert_switches(
            &format!("clock boundary at {boundary} resets accumulated and confirmed dwell"),
            end,
            rows,
            end,
            0,
        );
    }
}

#[test]
fn adjudication_evidence_preserves_fact_identity_and_filters_hidden_application_fields() {
    let mut hidden = window(2, 50, 100);
    if let InputRow::Foreground(row) = &mut hidden {
        edit_foreground(row, CaptureLevel::Excluded, |_| {});
    }
    let derived = derive(
        vec![
            clock(1, 0, 0, 100),
            window(1, 0, 50),
            hidden,
            website_row(1, 0, 50, "visible.example"),
            website_row(2, 50, 100, "hidden.example"),
        ],
        QueryRange { start: 0, end: 100 },
    );
    let request = QuerySegmentDetailRequest {
        start_utc_ms: 0,
        end_utc_ms: 100,
        app: None,
        window_instance: None,
    };
    let mut detail = details::SegmentDetailProjection::default();
    for segment in &derived.segments {
        detail.push(segment, &derived.facts, &request);
    }
    let (intervals, evidence) = detail.finish();
    assert!(evidence.iter().any(|e| e.fact_id == FactId::new(1)
        && e.application_identity.is_some()
        && e.domain.as_deref() == Some("visible.example")));
    assert!(
        evidence
            .iter()
            .filter(|e| e.fact_id == FactId::new(2))
            .all(|e| e.application_identity.is_none() && e.domain.is_none())
    );
    assert!(
        intervals
            .iter()
            .filter(|i| i.start_utc_ms >= 50)
            .all(|i| i.app.is_none() && i.title.is_none())
    );
}

#[test]
fn unclassified_partial_fold_retains_groups_outside_top_page_and_equals_final() {
    use quartz_schema::query::{ReferenceRange, UnclassifiedGroupBy, WorkEntity};
    let count = i64::try_from(quartz_schema::query::UNCLASSIFIED_MAX_ITEMS).expect("page size") + 2;
    let end = count * 10 + 200;
    let mut rows = vec![clock(1, 0, 0, end)];
    for id in 1..=count {
        rows.push(classified_window(id, (id - 1) * 10, id * 10, "msedge.exe"));
    }
    let mut last = classified_window(count + 1, count * 10, end, "msedge.exe");
    if let InputRow::Foreground(row) = &mut last {
        edit_foreground(row, CaptureLevel::Full, |content| {
            std::sync::Arc::make_mut(content.app.as_mut().expect("app")).id = ApplicationId(count);
        });
    }
    rows.push(last);
    let derived = derive_classified(rows, QueryRange { start: 0, end }, classifier(&[]));
    let request = unclassified_request(UnclassifiedGroupBy::App);
    let mut accumulator = UnclassifiedAccumulator::new(&request);
    let range = ReferenceRange {
        start_utc_ms: 0,
        end_utc_ms: 1000,
    };
    let versions = QueryVersions("test".into());
    let mut previous_page = Vec::new();
    let mut saw_excluded_group = false;
    for segment in &derived.segments {
        accumulator.push(segment, &derived.facts);
        if segment.span.end_utc_ms == count * 10 {
            let (page, truncated) = accumulator
                .partial_items(range, &versions)
                .expect("first full page");
            assert!(truncated);
            assert!(
                !page
                    .iter()
                    .any(|item| matches!(item.entity, WorkEntity::App { id, .. } if id.0 == count))
            );
            saw_excluded_group = true;
        }
        let (page, _) = accumulator
            .partial_items(range, &versions)
            .expect("partial page");
        assert!(page.len() <= quartz_schema::query::UNCLASSIFIED_MAX_ITEMS);
        previous_page = page;
    }
    assert!(
        saw_excluded_group,
        "group was outside an emitted top page before accumulating more time"
    );
    assert!(matches!(previous_page[0].entity, WorkEntity::App { id, .. } if id.0 == count));
    assert_eq!(previous_page[0].active_ms, 210);
    let mut expected = grouped_unclassified(&derived, &request);
    expected.truncate(quartz_schema::query::UNCLASSIFIED_MAX_ITEMS);
    assert_eq!(previous_page, expected);
    let (snapshot, truncated) = accumulator
        .partial_items(range, &versions)
        .expect("same snapshot");
    assert!(truncated);
    assert_eq!(snapshot, expected);
    let final_items: Vec<_> = accumulator
        .finish()
        .into_iter()
        .take(quartz_schema::query::UNCLASSIFIED_MAX_ITEMS)
        .map(|group| group.into_item(range, &versions).expect("final item"))
        .collect();
    assert_eq!(snapshot, final_items);
}

#[test]
fn timeline_keeps_website_domains_separate_for_details_subject_actions() {
    let derived = derive(
        vec![
            clock(1, 0, 0, 100),
            window(1, 0, 100),
            website_row(1, 10, 40, "first.example"),
            website_row(1, 40, 80, "second.example"),
        ],
        QueryRange { start: 0, end: 100 },
    );
    let mut projection = TimelineProjection::default();
    for segment in &derived.segments {
        projection.push(
            segment,
            &derived.facts,
            quartz_schema::query::TimelineDetail::Raw,
            1000,
        );
    }
    let segments = projection.into_segments();
    assert_eq!(
        segments
            .iter()
            .map(|s| (s.start_utc_ms, s.end_utc_ms, s.domain.as_deref()))
            .collect::<Vec<_>>(),
        vec![
            (0, 10, None),
            (10, 40, Some("first.example")),
            (40, 80, Some("second.example")),
            (80, 100, None)
        ]
    );
    assert_eq!(segments.iter().map(|s| s.duration_ms).sum::<i64>(), 100);
    let mut category = TimelineProjection::default();
    for segment in &derived.segments {
        category.push(
            segment,
            &derived.facts,
            quartz_schema::query::TimelineDetail::Category,
            1000,
        );
    }
    let categories = category.into_segments();
    assert!(categories.iter().all(|s| s.domain.is_none()));
}

#[test]
fn website_display_preserves_special_pages_and_hides_idle_and_offline_sites() {
    use quartz_schema::annotations::AnnotationKind;
    let derived = derive_classified(
        vec![
            clock(1, 0, 0, 100),
            classified_window(1, 0, 100, "code.exe"),
            InputRow::Availability {
                span: span(2, 10, 80),
                state: Availability::Idle,
            },
            annotation(1, AnnotationKind::ActiveOverride, 20, 40, None),
            annotation(2, AnnotationKind::OfflineActivity, 50, 70, None),
            website_row(1, 0, 20, "github.com"),
            website_row(1, 20, 30, "(internal)"),
            website_row(1, 30, 40, "(local-file)"),
            website_row(1, 40, 60, "github.com"),
            website_row(1, 60, 100, "github.com"),
        ],
        QueryRange { start: 0, end: 100 },
        classifier(&[WEBSITE_SWEEP_RULE]),
    );
    let day = DayAggregation::new(test_day_calendar(), &derived);
    assert_eq!(day.metrics.active_ms, 70);
    assert_eq!(
        day.websites
            .iter()
            .map(|row| (row.domain.as_str(), row.active_ms))
            .collect::<Vec<_>>(),
        vec![("github.com", 30), ("(internal)", 10), ("(local-file)", 10)]
    );
    let request = QuerySegmentDetailRequest {
        start_utc_ms: 0,
        end_utc_ms: 100,
        app: None,
        window_instance: None,
    };
    let mut details = details::SegmentDetailProjection::default();
    for segment in &derived.segments {
        details.push(segment, &derived.facts, &request);
    }
    let (intervals, evidence) = details.finish();
    assert_eq!(intervals.len(), derived.segments.len());
    for interval in &intervals {
        match interval.activity {
            Activity::Idle | Activity::OfflineActivity { .. } => assert!(interval.domain.is_none()),
            Activity::ActiveOverride { .. } => assert!(matches!(
                interval.domain.as_deref(),
                Some("(internal)" | "(local-file)")
            )),
            _ => assert_eq!(interval.domain.as_deref(), Some("github.com")),
        }
    }
    assert_eq!(evidence.len(), 7);
    for item in &evidence {
        let interval = intervals
            .iter()
            .find(|interval| interval.start_utc_ms == item.start_utc_ms)
            .expect("evidence piece");
        assert_eq!(item.fact_id, FactId::new(1));
        assert_eq!(item.end_utc_ms, interval.end_utc_ms);
        assert_eq!(item.domain, interval.domain);
    }
    assert!(
        evidence
            .iter()
            .all(|item| item.end_utc_ms <= 50 || item.start_utc_ms >= 70)
    );
}

#[test]
fn website_display_conflicting_web_rows_have_no_site_or_website_ranking() {
    for reverse in [false, true] {
        let mut web = vec![
            website_row(1, 20, 80, "github.com"),
            website_row(1, 40, 60, "github.com"),
        ];
        if reverse {
            web.reverse();
        }
        let mut rows = vec![
            clock(1, 0, 0, 100),
            classified_window(1, 0, 100, "code.exe"),
        ];
        rows.extend(web);
        let derived = derive_classified(
            rows,
            QueryRange { start: 0, end: 100 },
            classifier(&[WEBSITE_SWEEP_RULE]),
        );
        let day = DayAggregation::new(test_day_calendar(), &derived);
        assert_eq!(day.websites.len(), 1);
        assert_eq!(day.websites[0].active_ms, 40);
        let request = QuerySegmentDetailRequest {
            start_utc_ms: 0,
            end_utc_ms: 100,
            app: None,
            window_instance: None,
        };
        let mut details = details::SegmentDetailProjection::default();
        for segment in &derived.segments {
            details.push(segment, &derived.facts, &request);
        }
        let (intervals, evidence) = details.finish();
        let conflict = intervals
            .iter()
            .find(|interval| interval.start_utc_ms == 40)
            .expect("conflict piece");
        assert_eq!(conflict.end_utc_ms, 60);
        assert!(conflict.domain.is_none());
        assert!(
            evidence
                .iter()
                .find(|item| item.start_utc_ms == 40)
                .expect("conflict evidence")
                .domain
                .is_none()
        );
        assert_eq!(
            intervals
                .iter()
                .map(|interval| interval.duration_ms)
                .sum::<i64>(),
            100
        );
    }
}

#[test]
fn web_read_predicate_distinguishes_classification_and_website_output() {
    use quartz_domain::rules::Field;
    assert!(!needs_web_rows([], WebPurpose::ClassificationOnly));
    assert!(!needs_web_rows(
        [Field::ExeName, Field::RawTitle],
        WebPurpose::ClassificationOnly
    ));
    assert!(needs_web_rows(
        [Field::ExeName, Field::Domain],
        WebPurpose::ClassificationOnly
    ));
    assert!(needs_web_rows([], WebPurpose::WebsiteOutput));
}

#[test]
fn repeated_extracted_titles_share_normalized_document_identity() {
    let range = QueryRange { start: 0, end: 30 };
    let mut rows = vec![clock(1, 0, 0, 30)];
    for id in 1..=3 {
        let mut input = classified_window(id, (id - 1) * 10, id * 10, "unknown.exe");
        if let InputRow::Foreground(row) = &mut input {
            edit_foreground(row, CaptureLevel::Full, |content| {
                std::sync::Arc::make_mut(content.app.as_mut().expect("app")).id = ApplicationId(1);
                content.title_id = Some(quartz_domain::facts::TitleId(1));
                content.title = Some("Cafe\u{301}".into());
            });
        }
        rows.push(input);
    }
    let derived = derive_classified(rows, range, classifier(&[]));
    let identities: Vec<_> = derived
        .segments
        .iter()
        .filter_map(|segment| derived.facts.cached_document_identity(segment))
        .collect();
    assert_eq!(identities.len(), 3);
    assert_eq!(identities[0].document, "Café");
    assert!(
        identities
            .iter()
            .all(|identity| std::sync::Arc::ptr_eq(identities[0], identity))
    );
    for segment in &derived.segments {
        assert_eq!(
            derived.facts.document_identity(segment),
            documents::DocumentIdentity::new(
                quartz_schema::query::ApplicationId(1),
                &derived.facts.extraction(segment)
            )
        );
    }
}

#[test]
fn pixel_compaction_merges_alternating_app_switches_and_preserves_durations() {
    use quartz_schema::query::{
        Activity, ApplicationId as WireAppId, ApplicationRef, CategoryRef, CategorySource,
        TimelineSegment,
    };

    let app_a = ApplicationRef {
        id: WireAppId(1),
        exe_name: Some("code.exe".into()),
        aumid: None,
        display_name: "Code".into(),
    };
    let app_b = ApplicationRef {
        id: WireAppId(2),
        exe_name: Some("chrome.exe".into()),
        aumid: None,
        display_name: "Chrome".into(),
    };

    let mut segments = Vec::with_capacity(5_000);
    // 5,000 alternating 5-second slices across ~7 hours (exceeds TIMELINE_MAX_SEGMENTS = 4,000).
    for i in 0..5_000_i64 {
        let start = i * 5_000;
        let end = start + 5_000;
        let is_a = i % 2 == 0;
        segments.push(TimelineSegment {
            start_utc_ms: start,
            end_utc_ms: end,
            duration_ms: 5_000,
            clock_segment_id: Some(ClockSegmentId(1)),
            activity: Activity::Active,
            category: CategoryRef::Unclassified,
            category_source: CategorySource::Unclassified,
            app: Some(if is_a { app_a.clone() } else { app_b.clone() }),
            window_instance: None,
            domain: if is_a {
                None
            } else {
                Some(format!("site-{i}.example"))
            },
            title: Some(format!("title-{i}")),
            extraction: None,
            document_ref: None,
        });
    }

    let compacted = TimelineProjection::compact_by_pixel(segments, 60_000);
    assert_eq!(
        compacted.len(),
        2,
        "alternating 5s slices within 60s bucket collapse into one span per app"
    );
    assert!(compacted.iter().all(|s| s.title.is_none()));
    assert_eq!(compacted[0].start_utc_ms, 0);
    assert_eq!(compacted[0].end_utc_ms, 4_998 * 5_000 + 5_000);
    assert_eq!(compacted[0].duration_ms, 2_500 * 5_000);
    assert_eq!(compacted[1].start_utc_ms, 5_000);
    assert_eq!(compacted[1].end_utc_ms, 4_999 * 5_000 + 5_000);
    assert_eq!(compacted[1].duration_ms, 2_500 * 5_000);
    assert!(
        compacted[1].domain.is_none(),
        "differing domains are cleared on compaction"
    );
}
