use crate::format::categories::CategoryFormat;
use crate::format::today::TodayFormat;

use super::*;
use crate::format::Formatter;
use crate::model::{CategoryColor, PaletteSlot, RankingKind};
use quartz_i18n::Language;
fn data() -> DayData {
    let category = wire::query::CategoryRef::Classified {
        category: wire::query::Category {
            id: wire::query::CategoryId(7),
            uuid: wire::query::CategoryUuid("builtin-development".into()),
            builtin_key: Some(wire::BuiltinCategory::Development),
            name: None,
            color: "cat.8".parse().expect("valid category color"),
            tendency: wire::CategoryTendency::Focus,
        }
        .into(),
    };
    let app = wire::query::ApplicationRef {
        id: wire::query::ApplicationId(91),
        exe_name: Some("editor.exe".into()),
        display_name: "Editor".into(),
        aumid: None,
    };
    let page = wire::query::QueryDayResponse {
        reference_range: None,
        documents: Vec::new(),
        metrics: wire::query::DayMetrics {
            active_ms: 4000,
            focus_ratio: 0.5,
            distract_ratio: 0.25,
            unclassified_ms: 1000,
            longest_focus_ms: 2000,
            switches_per_hour: 3.5,
        },
        hours: vec![wire::query::HourStack {
            start_utc_ms: 0,
            end_utc_ms: 86_400_000,
            local_start: "1970-01-01T00:00:00+00:00[UTC]".into(),
            categories: vec![
                wire::query::CategoryDuration {
                    category: category.clone(),
                    duration_ms: 2000,
                },
                wire::query::CategoryDuration {
                    category: wire::query::CategoryRef::Unclassified,
                    duration_ms: 2000,
                },
            ],
        }],
        applications: vec![wire::query::ApplicationRank {
            app: app.clone(),
            active_ms: 2000,
        }],
        websites: Vec::new(),
        versions: wire::query::QueryVersions("v1".into()),
        truncated: false,
    };
    let page: wire::query::QueryDayResponse =
        serde_json::from_value(serde_json::to_value(page).expect("protocol JSON"))
            .expect("typed day fixture");
    let annotation = wire::annotations::AnnotationId(
        "abcdef00-0000-4000-8000-000000000001"
            .parse()
            .expect("UUID"),
    );
    let first = wire::query::TimelineSegment {
        domain: None,
        extraction: None,
        document_ref: None,
        start_utc_ms: 1,
        end_utc_ms: 2001,
        duration_ms: 2000,
        clock_segment_id: Some(wire::query::ClockSegmentId(1)),
        activity: wire::query::Activity::ActiveOverride {
            annotation: annotation.clone(),
        },
        category,
        category_source: wire::query::CategorySource::Annotation {
            annotation: annotation.clone(),
        },
        app: Some(app),
        title: Some("raw title".into()),
        window_instance: Some(wire::query::WindowInstanceRef::from_stored_id(
            wire::facts::WindowInstanceId(33),
        )),
    };
    let mut offline = first.clone();
    offline.start_utc_ms = 2001;
    offline.end_utc_ms = 4001;
    offline.activity = wire::query::Activity::OfflineActivity { annotation };
    offline.category = wire::query::CategoryRef::Unclassified;
    offline.app = None;
    offline.title = None;
    offline.window_instance = None;
    let timeline = wire::query::QueryTimelineResponse {
        reference_range: None,
        segments: vec![first, offline],
        versions: wire::query::QueryVersions("v1".into()),
        truncated: false,
    };
    let timeline: wire::query::QueryTimelineResponse =
        serde_json::from_value(serde_json::to_value(timeline).expect("timeline JSON"))
            .expect("typed timeline fixture");
    DayData {
        date: "1970-01-01".parse().expect("date"),
        bounds: UtcRange {
            start: 0,
            end: 86_400_000,
        },
        visible: UtcRange {
            start: 0,
            end: 86_400_000,
        },
        reference_range: Some(wire::query::ReferenceRange {
            start_utc_ms: 0,
            end_utc_ms: 86_400_000,
        }),
        metrics: page.metrics,
        hours: page.hours,
        applications: page.applications,
        documents: page.documents,
        websites: page.websites,
        truncated: page.truncated,
        timeline_truncated: timeline.truncated,
        categories: timeline.segments.clone(),
        raw: timeline.segments,
        pending: Vec::new(),
    }
}
#[test]
fn live_segment_retains_website_subject_for_details_actions() {
    let mut input = data();
    input.raw.first_mut().expect("segment").domain = Some("example.org".into());
    input.timeline_truncated = true;
    let day = Day::from_protocol(input).expect("day");
    assert_eq!(
        day.segments.first().expect("segment").domain.as_deref(),
        Some("example.org")
    );
    assert!(day.timeline_truncated());
}

#[test]
fn wide_timeline_requests_app_detail_and_zoomed_requests_raw() {
    let wide = quartz_schema::query::MillisecondsPerPixel(
        std::num::NonZeroU64::new(crate::link::RAW_DETAIL_MAX_MS_PER_PIXEL + 1).expect("nonzero"),
    );
    let zoomed = quartz_schema::query::MillisecondsPerPixel(
        std::num::NonZeroU64::new(crate::link::RAW_DETAIL_MAX_MS_PER_PIXEL).expect("nonzero"),
    );
    assert_eq!(
        crate::link::DayRequest::lane_detail(wide),
        wire::query::TimelineDetail::App
    );
    assert_eq!(
        crate::link::DayRequest::lane_detail(zoomed),
        wire::query::TimelineDetail::Raw
    );
}

#[test]
fn projected_titles_have_no_label_or_tooltip_title_row() {
    let mut input = data();
    input.raw.first_mut().expect("raw").title = None;
    let day = Day::from_protocol(input).expect("day");
    assert_eq!(day.segments.first().expect("segment").visible_title(), None);
}

#[test]
fn live_activity_range_includes_offline_activity_without_raw_application_segments() {
    let mut input = data();
    input.raw.clear();
    let day = Day::from_protocol(input).expect("day");
    assert_eq!(
        day.activity_range(),
        Some(TimeSpan::new(
            TimeOfDay::from_elapsed_millis(1),
            TimeOfDay::from_elapsed_millis(4001)
        ))
    );
}

#[test]
fn live_category_totals_drop_zeros_and_sort_by_descending_duration() {
    let mut input = data();
    let hour = input.hours.first_mut().expect("hour");
    hour.categories.first_mut().expect("classified").duration_ms = 1000;
    hour.categories
        .last_mut()
        .expect("unclassified")
        .duration_ms = 3000;
    let day = Day::from_protocol(input.clone()).expect("day");
    let durations: Vec<_> = day
        .category_totals()
        .iter()
        .map(|total| total.total.as_millis())
        .collect();
    assert_eq!(durations, [3000, 1000]);
    input
        .hours
        .first_mut()
        .expect("hour")
        .categories
        .last_mut()
        .expect("unclassified")
        .duration_ms = 0;
    let day = Day::from_protocol(input).expect("day");
    assert_eq!(day.category_totals().len(), 1);
}

#[test]
fn multicolored_rollback_hour_preserves_all_categories_and_exact_labels() {
    let mut data = data();
    let hour = data.hours.first_mut().expect("hour");
    hour.categories
        .first_mut()
        .expect("development")
        .duration_ms = 3_600_000;
    hour.categories
        .get_mut(1)
        .expect("second category")
        .duration_ms = 1_800_000;
    hour.categories.push(wire::query::CategoryDuration {
        category: wire::query::CategoryRef::Unclassified,
        duration_ms: 0,
    });
    let day = Day::from_protocol(data).expect("day");
    let bar = day.hourly().first().expect("hour");
    let scale = bar.chart_scale(Duration::from_hours(1));
    assert_eq!(scale, Duration::from_mins(90));
    let shares: Vec<_> = bar
        .visible_parts()
        .map(|part| part.chart_share(scale).fraction())
        .collect();
    assert_eq!(shares.len(), 2);
    assert!((shares.first().expect("first") - 2. / 3.).abs() < f32::EPSILON);
    assert!((shares.get(1).expect("second") - 1. / 3.).abs() < f32::EPSILON);
    assert!((shares.iter().sum::<f32>() - 1.).abs() < f32::EPSILON);
    let formatter = Formatter::new(Language::English);
    let label = formatter.hourly_bar(bar, &day).expect("active hour label");
    assert!(
        label.contains(&formatter.detail_duration(Duration::from_hours(1))),
        "{label}"
    );
    assert!(
        label.contains(&formatter.detail_duration(Duration::from_mins(30))),
        "{label}"
    );
    assert_eq!(
        label.matches(';').count(),
        1,
        "zero placeholders are absent: {label}"
    );
}
#[test]
fn rollback_hour_saturates_chart_and_preserves_exact_accessible_duration() {
    const HOUR_MS: i64 = 3_600_000;
    let mut data = data();
    let mut first = data.raw.first().expect("foreground").clone();
    first.start_utc_ms = 0;
    first.end_utc_ms = HOUR_MS;
    first.duration_ms = HOUR_MS;
    first.clock_segment_id = Some(wire::query::ClockSegmentId(1));
    let mut repeated = first.clone();
    repeated.end_utc_ms = HOUR_MS / 2;
    repeated.duration_ms = HOUR_MS / 2;
    repeated.clock_segment_id = Some(wire::query::ClockSegmentId(2));
    data.raw = vec![first.clone(), repeated];
    data.categories = data.raw.clone();
    let total = data.raw.iter().map(|segment| segment.duration_ms).sum();
    data.metrics.active_ms = total;
    data.hours = vec![wire::query::HourStack {
        start_utc_ms: 0,
        end_utc_ms: HOUR_MS,
        local_start: "1970-01-01T00:00:00+00:00[UTC]".into(),
        categories: vec![wire::query::CategoryDuration {
            category: first.category,
            duration_ms: total,
        }],
    }];
    let day = Day::from_protocol(data).expect("rollback day");
    let bar = day.hourly().first().expect("hour");
    let part = bar.parts.first().expect("category");
    assert_eq!(part.chart_share(Duration::from_hours(1)).fraction(), 1.);
    assert_eq!(part.total, Duration::from_mins(90));
    let formatter = Formatter::new(Language::English);
    let label = formatter.hourly_category(bar.hour, &day.category(part.category).name, part.total);
    assert!(
        label.contains(&formatter.detail_duration(Duration::from_mins(90))),
        "{label}"
    );
}
#[test]
fn authoritative_aggregates_builtin_names_unclassified_and_annotation_states() {
    let day = Day::from_protocol(data()).expect("mapped day");
    assert_eq!(day.summary().active, Duration::from_millis(4000));
    assert_eq!(day.summary().focus.percent(), 50);
    assert_eq!(day.switches_per_hour(), 4);
    let name = &day.category(CategoryId::new(0)).name;
    assert_eq!(
        Formatter::new(Language::English).category_name(name),
        "Development"
    );
    assert_eq!(
        Formatter::new(Language::SimplifiedChinese).category_name(name),
        "开发"
    );
    assert_eq!(
        day.category(CategoryId::new(0)).color,
        CategoryColor::Palette(PaletteSlot::numbered(8))
    );
    assert!(day.category(CategoryId::new(1)).is_uncategorized());
    assert_eq!(
        day.main_track().len(),
        2,
        "offline activity stays on the main track"
    );
    assert_eq!(
        day.segments.len(),
        1,
        "offline activity has no app swimlane"
    );
    let segment = day.segments.first().expect("captured segment");
    assert_eq!(segment.span.start().millis(), 1);
    assert!(segment.window_instance.is_some());
    assert_eq!(segment.title, "raw title");
    assert!(
        day.detail_request(crate::model::DetailsSubject::Segment(segment.id))
            .is_some()
    );
}
#[test]
fn empty_day_and_complete_application_ranking_are_preserved() {
    let mut data = data();
    let mut second = data.applications.first().expect("app").clone();
    second.app.id = wire::query::ApplicationId(92);
    second.app.display_name = "Second app".into();
    second.active_ms = 1000;
    data.applications.push(second);
    let day = Day::from_protocol(data.clone()).expect("ranking");
    assert_eq!(day.ranking(RankingKind::Apps).len(), 2);
    assert_eq!(
        day.ranking(RankingKind::Apps).get(1).expect("second").total,
        Duration::from_millis(1000)
    );
    assert_eq!(
        day.ranking(RankingKind::Apps)
            .first()
            .expect("first")
            .dominant_category(),
        None
    );
    data.metrics.active_ms = 0;
    data.metrics.focus_ratio = 0.;
    data.metrics.distract_ratio = 0.;
    data.metrics.unclassified_ms = 0;
    data.metrics.longest_focus_ms = 0;
    data.metrics.switches_per_hour = 0.;
    data.applications.clear();
    data.categories.clear();
    data.raw.clear();
    data.hours.first_mut().expect("hours").categories.clear();
    let empty = Day::from_protocol(data).expect("empty day");
    assert!(empty.summary().active.is_zero());
    assert!(empty.main_track().is_empty());
    assert!(empty.lanes().is_empty());
}
#[test]
fn logical_day_coordinates_keep_dst_and_non_midnight_local_labels() {
    const MILLIS_PER_HOUR: i64 = 3_600_000;
    struct Case {
        start: &'static str,
        hours: u32,
        elapsed_hours: u32,
        expected_hour: i8,
    }
    for case in [
        Case {
            start: "2026-11-01T00:00:00-07:00[America/Los_Angeles]",
            hours: 25,
            elapsed_hours: 2,
            expected_hour: 1,
        },
        Case {
            start: "2026-03-08T00:00:00-08:00[America/Los_Angeles]",
            hours: 23,
            elapsed_hours: 2,
            expected_hour: 3,
        },
        Case {
            start: "2026-11-21T04:00:00-08:00[America/Los_Angeles]",
            hours: 24,
            elapsed_hours: 1,
            expected_hour: 5,
        },
    ] {
        let start: jiff::ZonedDateTime = case.start.parse().expect("core local start");
        let mut input = data();
        input.date = start.date();
        input.bounds = UtcRange {
            start: start.timestamp().as_millisecond(),
            end: start.timestamp().as_millisecond() + i64::from(case.hours) * MILLIS_PER_HOUR,
        };
        input.visible = input.bounds;
        input.categories.clear();
        input.raw.clear();
        input.pending.clear();
        let hour = input.hours.first_mut().expect("hour stack");
        hour.start_utc_ms = input.bounds.start;
        hour.end_utc_ms = input.bounds.end;
        hour.local_start = case.start.into();
        let day = Day::from_protocol(input).expect("calendar mapping");
        assert_eq!(
            day.full_span().duration(),
            Duration::from_secs(u64::from(case.hours) * 3600)
        );
        let elapsed = TimeOfDay::from_elapsed_millis(
            u32::try_from(i64::from(case.elapsed_hours) * MILLIS_PER_HOUR).expect("day elapsed"),
        );
        assert_eq!(
            day.local_clock(elapsed).expect("local axis time").hour(),
            case.expected_hour
        );
    }
}
#[test]
fn mapped_day_keeps_typed_pending_spans_and_explicit_source_states() {
    let fixture = Day::new(crate::model::fixture::parts()).expect("fixture");
    assert!(matches!(fixture.source(), DaySource::Fixture));
    let mut input = data();
    assert!(matches!(
        Day::empty(input.date).source(),
        DaySource::Loading
    ));
    let expected = UtcRange {
        start: 50,
        end: 250,
    };
    input.pending.push(wire::query::PendingAway {
        start_utc_ms: expected.start,
        end_utc_ms: expected.end,
        duration_ms: 150,
    });
    let day = Day::from_protocol(input).expect("typed live day");
    assert!(matches!(day.source(), DaySource::Live(_)));
    let pending = day.pending_ranges().first().expect("pending interval");
    assert_eq!(pending.span.start().millis(), 50);
    assert_eq!(pending.span.end().millis(), 250);
    assert_eq!(pending.duration, Duration::from_millis(150));
    assert_eq!(day.utc_range(pending.span), Some(expected));
    assert!(day.history.is_empty());
    assert!(day.rules.is_empty());
}
#[test]
fn detail_intents_keep_protocol_app_and_window_instance_filters() {
    use crate::{model::DetailsSubject, request::DetailTarget};
    let day = Day::from_protocol(data()).expect("live day");
    let segment = day.segments.first().expect("segment");
    let request = day
        .detail_request(DetailsSubject::Segment(segment.id))
        .expect("swimlane intent");
    assert_eq!(
        request.target,
        DetailTarget::Segment {
            range: UtcRange {
                start: 1,
                end: 2001
            },
            app: Some(wire::query::ApplicationId(91)),
            window_instance: segment.window_instance
        }
    );
    assert_eq!(
        day.detail_request(DetailsSubject::App(segment.app))
            .expect("ranking intent")
            .target,
        DetailTarget::App(wire::query::ApplicationId(91))
    );
    assert_eq!(
        day.span_for_utc(UtcRange {
            start: 1,
            end: 2001
        }),
        Some(segment.span)
    );
    assert!(
        day.span_for_utc(UtcRange {
            start: -1,
            end: 2001
        })
        .is_none()
    );
    let span = day.main_track().first().expect("main block").span();
    assert_eq!(
        day.detail_request(DetailsSubject::MainBlock(span))
            .expect("main intent")
            .target,
        DetailTarget::Segment {
            range: day.utc_range(span).expect("core UTC"),
            app: None,
            window_instance: None
        }
    );
}
#[test]
fn invalid_palette_is_rejected_on_decode_and_negative_metrics_report_mapping_errors() {
    let mut invalid = data();
    invalid.metrics.active_ms = -1;
    assert!(Day::from_protocol(invalid).is_err());
    let mut invalid = serde_json::to_value(data().hours).expect("hour JSON");
    *invalid
        .pointer_mut("/0/categories/0/category/color")
        .expect("hour category color") = serde_json::json!("#invalid");
    assert!(serde_json::from_value::<Vec<wire::query::HourStack>>(invalid).is_err());
}
#[test]
fn live_day_maps_documents_in_order_with_metadata_truncation_and_details_subject() {
    use crate::{model::DetailsSubject, request::DetailTarget};
    let mut input = data();
    let ref_first = wire::query::DocumentRef::from_encoded("doc:first".into());
    let ref_second = wire::query::DocumentRef::from_encoded("doc:second".into());
    input.truncated = true;
    input.documents = vec![
        wire::query::DocumentRank {
            document_ref: ref_first.clone(),
            app: wire::query::ApplicationId(91),
            document: "main.rs".into(),
            project: Some("Quartz".into()),
            profile: None,
            active_ms: 5_000,
        },
        wire::query::DocumentRank {
            document_ref: ref_second.clone(),
            app: wire::query::ApplicationId(999),
            document: "main.rs".into(),
            project: Some("bench".into()),
            profile: Some("Work".into()),
            active_ms: 2_000,
        },
    ];
    let day = Day::from_protocol(input.clone()).expect("live day with documents");
    assert!(day.ranking_truncated());
    let rows = day.ranking(RankingKind::Documents);
    assert_eq!(rows.len(), 2);

    let first = rows.first().expect("first document");
    assert_eq!(first.label, RankLabel::Visible("main.rs".into()));
    assert_eq!(first.meta.project.as_deref(), Some("Quartz"));
    assert_eq!(first.meta.profile, None);
    assert_eq!(first.meta.app_name.as_deref(), Some("Editor"));
    assert_eq!(first.total, Duration::from_millis(5_000));
    assert_eq!(first.dominant_category(), None);
    assert!(first.parts.is_empty());

    let second = rows.get(1).expect("second document");
    assert_eq!(second.label, RankLabel::Visible("main.rs".into()));
    assert_eq!(second.meta.project.as_deref(), Some("bench"));
    assert_eq!(second.meta.profile.as_deref(), Some("Work"));
    assert_eq!(second.meta.app_name, None);
    assert_eq!(second.total, Duration::from_millis(2_000));

    let first_subject = first
        .key
        .details_subject()
        .expect("live document has details subject");
    let second_subject = second
        .key
        .details_subject()
        .expect("second live document has details subject");
    assert_ne!(first_subject, second_subject);
    let DetailsSubject::Document(first_id) = first_subject else {
        panic!("expected document details subject");
    };
    let info = day.live_document(first_id).expect("live document info");
    assert_eq!(info.app_exe.as_deref(), Some("editor.exe"));
    assert_eq!(
        day.detail_request(first_subject)
            .expect("document detail request")
            .target,
        DetailTarget::Document {
            document_ref: ref_first,
            reference_range: input.reference_range.expect("reference range"),
        }
    );

    input.reference_range = None;
    let without_range = Day::from_protocol(input).expect("day without reference range");
    assert!(without_range.detail_request(first_subject).is_none());
}
#[test]
fn hidden_or_blank_document_shows_localized_hidden_label() {
    let mut input = data();
    input.documents = vec![
        wire::query::DocumentRank {
            document_ref: wire::query::DocumentRef::from_encoded("doc:empty".into()),
            app: wire::query::ApplicationId(91),
            document: String::new(),
            project: Some("   ".into()),
            profile: Some(String::new()),
            active_ms: 1_500,
        },
        wire::query::DocumentRank {
            document_ref: wire::query::DocumentRef::from_encoded("doc:spaces".into()),
            app: wire::query::ApplicationId(91),
            document: "   ".into(),
            project: None,
            profile: None,
            active_ms: 500,
        },
    ];
    let day = Day::from_protocol(input).expect("hidden document day");
    let rows = day.ranking(RankingKind::Documents);
    assert_eq!(rows.len(), 2);
    let en = Formatter::new(Language::English);
    let zh = Formatter::new(Language::SimplifiedChinese);
    for row in rows {
        assert_eq!(row.label, RankLabel::HiddenDocument);
        assert_eq!(row.meta.project, None);
        assert_eq!(row.meta.profile, None);
        assert_eq!(en.rank_label(&row.label), "Hidden document");
        assert_eq!(zh.rank_label(&row.label), "已隐藏文档");
    }
}
#[test]
fn live_day_maps_websites_and_localizes_browser_sentinels() {
    let mut input = data();
    input.websites = vec![
        wire::query::WebsiteRank {
            domain: "github.com".into(),
            active_ms: 3_000,
        },
        wire::query::WebsiteRank {
            domain: "xn--mnchen-3ya.de".into(),
            active_ms: 2_000,
        },
        wire::query::WebsiteRank {
            domain: wire::browser::INTERNAL_BROWSER_DOMAIN.into(),
            active_ms: 1_000,
        },
        wire::query::WebsiteRank {
            domain: wire::browser::LOCAL_FILE_BROWSER_DOMAIN.into(),
            active_ms: 500,
        },
    ];
    let day = Day::from_protocol(input.clone()).expect("live day with websites");
    let rows = day.websites();
    assert_eq!(rows.len(), 4);
    let first = rows.first().expect("first website");
    let second = rows.get(1).expect("second website");
    let third = rows.get(2).expect("third website");
    let fourth = rows.get(3).expect("fourth website");
    assert_eq!(first.label, RankLabel::Visible("github.com".into()));
    assert_eq!(first.total, Duration::from_millis(3_000));
    assert_eq!(second.label, RankLabel::Visible("xn--mnchen-3ya.de".into()));
    assert_eq!(second.total, Duration::from_millis(2_000));
    assert_eq!(third.label, RankLabel::BrowserInternal);
    assert_eq!(third.total, Duration::from_millis(1_000));
    assert_eq!(fourth.label, RankLabel::LocalFile);
    assert_eq!(fourth.total, Duration::from_millis(500));
    assert!(rows.iter().all(|row| row.key.details_subject().is_none()));

    let en = Formatter::new(Language::English);
    let zh = Formatter::new(Language::SimplifiedChinese);
    assert_eq!(en.rank_label(&first.label), "github.com");
    assert_eq!(en.rank_label(&second.label), "xn--mnchen-3ya.de");
    assert_eq!(en.rank_label(&third.label), "Browser pages");
    assert_eq!(en.rank_label(&fourth.label), "Local files");
    assert_eq!(zh.rank_label(&third.label), "浏览器内部页面");
    assert_eq!(zh.rank_label(&fourth.label), "本地文件");

    let debug = format!("{first:?}");
    assert!(!debug.contains("github.com"), "debug must redact domains");
    assert!(Day::empty(day.date()).websites().is_empty());
    assert!(
        Day::new(crate::model::fixture::parts())
            .expect("fixture")
            .websites()
            .is_empty()
    );

    input
        .websites
        .first_mut()
        .expect("first website input")
        .active_ms = -1;
    assert!(Day::from_protocol(input).is_err());
}
