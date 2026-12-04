use super::*;
use crate::model::{BuiltinCategory, PaletteSlot};

const DEV_UUID: &str = "11111111-1111-4111-8111-111111111111";
const LEARN_UUID: &str = "22222222-2222-4222-8222-222222222222";
const ENTERTAIN_UUID: &str = "44444444-4444-4444-8444-444444444444";
const ARCHIVED_UUID: &str = "77777777-7777-4777-8777-777777777777";

fn date(text: &str) -> LocalDate {
    text.parse().expect("valid test date")
}

fn cat_ref(
    id: i64,
    uuid: &str,
    builtin: Option<wire::BuiltinCategory>,
    name: Option<&str>,
    color: &str,
    tendency: wire::CategoryTendency,
) -> wire::query::CategoryRef {
    wire::query::CategoryRef::Classified {
        category: wire::query::Category {
            id: wire::query::CategoryId(id),
            uuid: wire::query::CategoryUuid(uuid.to_owned()),
            builtin_key: builtin,
            name: name.map(str::to_owned),
            color: color.parse().expect("valid category color"),
            tendency,
        }
        .into(),
    }
}

fn cat_group(category: wire::query::CategoryRef, active_ms: i64) -> wire::query::RangeGroup {
    wire::query::RangeGroup {
        dimension: wire::query::RangeDimension::Category,
        entity: wire::query::RangeEntity::Category(wire::query::CategoryEntity::Category {
            category,
        }),
        active_ms,
    }
}

fn day_bucket(
    start: LocalDate,
    active_ms: i64,
    groups: Vec<wire::query::RangeGroup>,
) -> wire::query::RangeSummaryBucket {
    wire::query::RangeSummaryBucket {
        start_date: start,
        end_date: start.tomorrow().expect("next day"),
        active_ms,
        groups,
    }
}

fn range_response(
    buckets: Vec<wire::query::RangeSummaryBucket>,
) -> wire::query::QueryRangeResponse {
    wire::query::QueryRangeResponse {
        time_zone: "Asia/Shanghai".to_owned(),
        day_start_offset_min: 240,
        reference_range: None,
        buckets,
        versions: wire::query::QueryVersions("v1".to_owned()),
        truncated: false,
    }
}

fn sample_catalog() -> CategoryCatalog {
    let entity = |uuid: &str,
                  builtin: Option<wire::BuiltinCategory>,
                  name: Option<&str>,
                  color: &str,
                  tendency: wire::CategoryTendency,
                  archived: bool,
                  sort_order: i64| wire::categories::EditableCategory {
        uuid: uuid.parse().expect("uuid"),
        parent_uuid: None,
        builtin_key: builtin,
        name: name.map(str::to_owned),
        color: color.parse().expect("valid category color"),
        tendency,
        archived,
        sort_order,
    };
    CategoryCatalog::from_protocol(wire::categories::CategoriesListResponse {
        entities: vec![
            entity(
                LEARN_UUID,
                Some(wire::BuiltinCategory::Learning),
                None,
                "cat.1",
                wire::CategoryTendency::Focus,
                false,
                1,
            ),
            entity(
                DEV_UUID,
                Some(wire::BuiltinCategory::Development),
                None,
                "cat.8",
                wire::CategoryTendency::Focus,
                false,
                2,
            ),
            entity(
                ENTERTAIN_UUID,
                Some(wire::BuiltinCategory::Entertainment),
                None,
                "cat.13",
                wire::CategoryTendency::Distraction,
                false,
                3,
            ),
            entity(
                ARCHIVED_UUID,
                None,
                Some("Legacy"),
                "cat.5",
                wire::CategoryTendency::Focus,
                true,
                4,
            ),
        ],
        versions: wire::query::QueryVersions("cats-v1".to_owned()),
        truncated: false,
    })
    .expect("sample catalog")
}

#[test]
fn stacking_order_uses_week_total_then_catalog_hierarchy_and_keeps_archived_history() {
    let week_start = date("2026-11-16");
    let today = date("2026-11-22");
    let catalog = sample_catalog();

    let dev = cat_ref(
        1,
        DEV_UUID,
        Some(wire::BuiltinCategory::Development),
        None,
        "cat.8",
        wire::CategoryTendency::Focus,
    );
    let learn = cat_ref(
        2,
        LEARN_UUID,
        Some(wire::BuiltinCategory::Learning),
        None,
        "cat.1",
        wire::CategoryTendency::Focus,
    );
    let entertain = cat_ref(
        3,
        ENTERTAIN_UUID,
        Some(wire::BuiltinCategory::Entertainment),
        None,
        "cat.13",
        wire::CategoryTendency::Distraction,
    );
    let archived = cat_ref(
        4,
        ARCHIVED_UUID,
        None,
        Some("Legacy"),
        "cat.5",
        wire::CategoryTendency::Focus,
    );

    // Learn and Dev tie on total (3_600_000 ms each): catalog preorder puts Learn before Dev.
    // Entertain has the largest total (5_400_000 ms), so it sits first (bottom of stack).
    // Archived category retains historical duration and color.
    let response = range_response(vec![
        day_bucket(
            date("2026-11-16"),
            9_900_000,
            vec![
                cat_group(dev.clone(), 3_600_000),
                cat_group(entertain.clone(), 5_400_000),
                cat_group(archived.clone(), 900_000),
            ],
        ),
        day_bucket(
            date("2026-11-17"),
            4_200_000,
            vec![
                cat_group(learn.clone(), 3_600_000),
                cat_group(wire::query::CategoryRef::Unclassified, 600_000),
            ],
        ),
    ]);

    let week = WeekData::from_protocol(week_start, today, response, Some(&catalog)).expect("week");
    let names: Vec<&CategoryName> = week.categories.iter().map(|cat| &cat.name).collect();
    assert_eq!(
        names,
        vec![
            &CategoryName::Builtin(BuiltinCategory::Entertainment),
            &CategoryName::Builtin(BuiltinCategory::Learning),
            &CategoryName::Builtin(BuiltinCategory::Development),
            &CategoryName::Custom("Legacy".to_owned()),
            &CategoryName::Uncategorized,
        ]
    );
    assert_eq!(
        week.categories.get(3).expect("archived category").color,
        CategoryColor::Palette(PaletteSlot::numbered(5))
    );

    // Day 0 segments follow the same week category order: Entertain (0), Dev (2), Archived (3).
    let day0_indices: Vec<usize> = week
        .days
        .first()
        .expect("monday")
        .segments
        .iter()
        .map(|seg| seg.category)
        .collect();
    assert_eq!(day0_indices, vec![0, 2, 3]);
    assert_eq!(week.total_active, Duration::from_millis(14_100_000));
    assert!(!week.is_empty());
}

#[test]
fn share_computation_omits_zero_activity_and_future_days_while_keeping_zero_percent_active_day() {
    let week_start = date("2026-11-16");
    let today = date("2026-11-20");

    let dev = cat_ref(
        1,
        DEV_UUID,
        Some(wire::BuiltinCategory::Development),
        None,
        "cat.8",
        wire::CategoryTendency::Focus,
    );
    let entertain = cat_ref(
        3,
        ENTERTAIN_UUID,
        Some(wire::BuiltinCategory::Entertainment),
        None,
        "cat.13",
        wire::CategoryTendency::Distraction,
    );

    let response = range_response(vec![
        // Active day with 60% focus, 25% distraction, 15% unclassified.
        day_bucket(
            date("2026-11-16"),
            10_000_000,
            vec![
                cat_group(dev, 6_000_000),
                cat_group(entertain, 2_500_000),
                cat_group(wire::query::CategoryRef::Unclassified, 1_500_000),
            ],
        ),
        // Zero-activity day must have NO points (None), not 0%.
        day_bucket(date("2026-11-17"), 0, vec![]),
        // Active day with only unclassified (neutral) time has 0% points for both shares.
        day_bucket(
            date("2026-11-18"),
            1_800_000,
            vec![cat_group(wire::query::CategoryRef::Unclassified, 1_800_000)],
        ),
    ]);

    let week = WeekData::from_protocol(week_start, today, response, None).expect("week");
    assert_eq!(week.days.len(), WEEK_DAY_COUNT);

    let mon = week.days.first().expect("monday");
    assert_eq!(mon.kind, WeekDayKind::Observed);
    assert_eq!(mon.focus_share.map(Share::percent), Some(60));
    assert_eq!(mon.distraction_share.map(Share::percent), Some(25));

    let tue = week.days.get(1).expect("tuesday");
    assert_eq!(tue.kind, WeekDayKind::Observed);
    assert_eq!(tue.active, Duration::ZERO);
    assert_eq!(tue.focus_share, None);
    assert_eq!(tue.distraction_share, None);

    let wed = week.days.get(2).expect("wednesday");
    assert_eq!(wed.focus_share.map(Share::percent), Some(0));
    assert_eq!(wed.distraction_share.map(Share::percent), Some(0));

    // Saturday and Sunday are after `today` (Friday) -> Future and empty.
    let sat = week.days.get(5).expect("saturday");
    let sun = week.days.get(6).expect("sunday");
    assert_eq!(sat.kind, WeekDayKind::Future);
    assert_eq!(sat.focus_share, None);
    assert_eq!(sun.kind, WeekDayKind::Future);
    assert_eq!(sun.distraction_share, None);
}

#[test]
fn non_monday_first_weekday_anchors_week_start_and_clamps_future_request_end() {
    // 2026-11-26 is a Thursday.
    let thursday = date("2026-11-26");
    assert_eq!(
        week_start_for(thursday, Weekday::Sunday),
        Some(date("2026-11-22"))
    );
    assert_eq!(
        week_start_for(thursday, Weekday::Wednesday),
        Some(date("2026-11-25"))
    );
    assert_eq!(
        week_start_for(thursday, Weekday::Saturday),
        Some(date("2026-11-21"))
    );
    assert_eq!(
        weekday_from_protocol(wire::state::Weekday::Sunday),
        Weekday::Sunday
    );

    // Current Sunday-start week (Nov 22..Nov 28) clamped to today (Nov 26) -> [Nov 22, Nov 27).
    let clamped = build_week_range_request(date("2026-11-22"), thursday).expect("clamped");
    assert_eq!(clamped.start_date, date("2026-11-22"));
    assert_eq!(clamped.end_date, date("2026-11-27"));
    assert_eq!(clamped.bucket, wire::query::RangeBucket::Day);
    assert_eq!(
        clamped.dimensions,
        vec![wire::query::RangeDimension::Category]
    );

    // Past week (Nov 15..Nov 21) is unclamped -> full 7-day half-open [Nov 15, Nov 22).
    let past = build_week_range_request(date("2026-11-15"), thursday).expect("past");
    assert_eq!(past.start_date, date("2026-11-15"));
    assert_eq!(past.end_date, date("2026-11-22"));

    // Entirely future week produces no request.
    assert_eq!(build_week_range_request(date("2026-11-29"), thursday), None);
}

#[test]
fn day_event_refreshes_only_inside_shown_week_and_coalesces_in_flight_bursts() {
    let today = date("2026-11-26");
    let mut page = WeekPage::new();

    // Open current week (Sunday-start: Nov 22..Nov 28).
    let WeekEffect::Query {
        request,
        week_start,
        generation: gen1,
        ..
    } = page.open(today, Weekday::Sunday)
    else {
        panic!("opening Week page queries immediately");
    };
    assert_eq!(week_start, date("2026-11-22"));
    assert_eq!(request.start_date, date("2026-11-22"));
    assert_eq!(request.end_date, date("2026-11-27"));
    assert!(page.is_current_week(today));
    assert_eq!(page.week_end_inclusive(), Some(date("2026-11-28")));

    // Progress updates apply only for the active generation.
    assert_eq!(
        page.apply_progress(gen1, QueryProgress { done: 2, total: 5 }),
        ProgressUpdate::Applied
    );
    assert_eq!(
        page.progress(),
        LoadProgress::Counting { done: 2, total: 5 }
    );

    // Day event OUTSIDE shown week is ignored while in flight.
    assert_eq!(
        page.on_day_changed(date("2026-11-21"), today, PageVisibility::Visible),
        WeekEffect::None
    );

    // Burst of 3 day events INSIDE shown week while in flight coalesces into ONE follow-up.
    for day_in_week in ["2026-11-22", "2026-11-24", "2026-11-26"] {
        assert_eq!(
            page.on_day_changed(date(day_in_week), today, PageVisibility::Visible),
            WeekEffect::None
        );
    }

    // Finishing gen1 immediately dispatches the single coalesced follow-up load (gen2).
    let WeekEffect::Query {
        generation: gen2, ..
    } = page.apply_loaded(gen1, week_start, today, Ok(range_response(vec![])), None)
    else {
        panic!("coalesced follow-up load should run after in-flight load completes");
    };
    assert_ne!(gen1, gen2);
    assert_eq!(
        page.apply_progress(gen1, QueryProgress { done: 5, total: 5 }),
        ProgressUpdate::Ignored
    );

    // Finishing gen2 with no further queued events settles to idle.
    assert_eq!(
        page.apply_loaded(gen2, week_start, today, Ok(range_response(vec![])), None),
        WeekEffect::None
    );

    // When idle, a day event OUTSIDE the shown week does nothing; INSIDE triggers a reload.
    assert_eq!(
        page.on_day_changed(date("2026-11-29"), today, PageVisibility::Visible),
        WeekEffect::None
    );
    assert!(matches!(
        page.on_day_changed(date("2026-11-25"), today, PageVisibility::Visible),
        WeekEffect::Query { .. }
    ));

    // Navigation to previous week bumps generation and drops late results from old week.
    assert_eq!(page.next_week(today), WeekEffect::None);
    assert_eq!(page.go_this_week(today), WeekEffect::None);
    let WeekEffect::Query {
        week_start: prev_start,
        generation: prev_gen,
        ..
    } = page.previous_week(today)
    else {
        panic!("previous_week queries previous 7-day range");
    };
    assert_eq!(prev_start, date("2026-11-15"));
    assert!(!page.is_current_week(today));
    assert_eq!(
        page.apply_loaded(gen2, week_start, today, Ok(range_response(vec![])), None),
        WeekEffect::None
    );
    assert!(matches!(page.state(), WeekLoadState::Loading));
    assert_eq!(
        page.apply_loaded(
            prev_gen,
            prev_start,
            today,
            Ok(range_response(vec![])),
            None
        ),
        WeekEffect::None
    );
    assert!(matches!(page.state(), WeekLoadState::Ready(_)));
    assert!(matches!(page.next_week(today), WeekEffect::Query { .. }));
    assert!(matches!(
        page.previous_week(today),
        WeekEffect::Query { .. }
    ));
    assert!(matches!(page.go_this_week(today), WeekEffect::Query { .. }));
    assert!(matches!(page.reload(today), WeekEffect::Query { .. }));
    assert_eq!(
        page.on_rules_mutated(today, PageVisibility::Hidden),
        WeekEffect::None
    );
    assert_eq!(
        page.on_snapshot_changed(today, today, Some(Weekday::Monday), PageVisibility::Hidden),
        WeekEffect::None
    );
    assert_eq!(page.week_start(), Some(date("2026-11-23")));
}

#[test]
fn formatter_formats_week_range_and_month_day_in_chinese_and_english() {
    use crate::format::Formatter;
    use quartz_i18n::Language;

    let zh = Formatter::new(Language::SimplifiedChinese);
    let en = Formatter::new(Language::English);
    assert_eq!(zh.month_day(date("2026-11-16")), "11月16日");
    assert_eq!(en.month_day(date("2026-11-16")), "Nov 16");
    assert_eq!(
        zh.week_range(date("2026-11-16"), date("2026-11-22")),
        "11月16日 – 11月22日"
    );
    assert_eq!(
        en.week_range(date("2026-11-16"), date("2026-11-22")),
        "Nov 16 – Nov 22"
    );
}
