use super::*;
use crate::{
    app::{
        runtime::ThemeBundle,
        tokens::{Palette, SystemColors},
    },
    text_scale::TextScale,
};

#[test]
pub(in crate::app::shell::pages::today) fn segment_menu_debug_redacts_rule_and_preserves_range_and_position()
 {
    let domain = "private.example";
    let range = UtcRange {
        start: 100,
        end: 200,
    };
    let position = point(px(20.), px(30.));
    let menu = SegmentContextMenu::new(range, position, prefill_for_domain(domain));
    assert_eq!(
        format!("{menu:?}"),
        format!(
            "SegmentContextMenu {{ range: {range:?}, position: {position:?}, rule: \"[redacted]\" }}"
        )
    );
    for debug in [format!("{menu:#?}"), format!("{:?}", Some(menu))] {
        assert!(!debug.contains(domain));
        assert!(debug.contains("[redacted]"));
        assert!(debug.contains("range"));
        assert!(debug.contains("position"));
    }
}

fn segment_app(name: &str, exe: &str) -> crate::model::AppInfo {
    crate::model::AppInfo {
        id: crate::model::fixture::EDITOR,
        name: name.to_owned(),
        short_name: name.to_owned(),
        exe: exe.to_owned(),
        glyph: crate::model::Glyph::Editor,
    }
}

#[test]
pub(in crate::app::shell::pages::today) fn segment_rule_prefers_real_domains_and_falls_back_to_the_app()
 {
    let browser = segment_app("Firefox", "firefox.exe");
    let prefill = prefill_for_segment(Some("github.com"), &browser).expect("domain prefill");
    assert_eq!(prefill.rule_label, "github.com");
    let [condition] = prefill.conditions.as_slice() else {
        panic!("one domain condition");
    };
    assert_eq!(condition.field, "web.domain");
    assert_eq!(condition.op, "domain_suffix");
    assert_eq!(condition.value, "github.com");

    for domain in [
        None,
        Some(""),
        Some(" "),
        Some(quartz_schema::browser::INTERNAL_BROWSER_DOMAIN),
        Some(quartz_schema::browser::LOCAL_FILE_BROWSER_DOMAIN),
    ] {
        let prefill = prefill_for_segment(domain, &browser).expect("app prefill");
        assert_eq!(prefill.rule_label, "Firefox");
        assert_eq!(prefill.slug_hint, "firefox");
        let [condition] = prefill.conditions.as_slice() else {
            panic!("one app condition");
        };
        assert_eq!(condition.field, "app.exe_name");
        assert_eq!(condition.op, "equals");
        assert_eq!(condition.value, "firefox.exe");
    }

    let unnamed_exe = segment_app("Editor", "");
    let prefill = prefill_for_segment(None, &unnamed_exe).expect("display-name prefill");
    let [condition] = prefill.conditions.as_slice() else {
        panic!("one display-name condition");
    };
    assert_eq!(condition.field, "app.display_name");
    assert_eq!(condition.value, "Editor");

    assert!(prefill_for_segment(None, &segment_app(" ", "")).is_none());
}

pub(in crate::app::shell) fn today() -> TodayState {
    use crate::model::fixture;
    let mut page = TodayState::new(
        fixture::day(
            vec![fixture::segment(
                1,
                fixture::EDITOR,
                fixture::WORK,
                (8, 0),
                (12, 0),
            )],
            vec![],
        ),
        None,
        RangeChoice::Zoomed(
            View::new(TimeSpan::new(TimeOfDay::hm(8, 0), TimeOfDay::hm(12, 0))).expect("view"),
        ),
    );
    page.timeline.plot_origin_x = Some(0.);
    page.timeline.plot_width = Some(480.);
    page
}
pub(in crate::app::shell::pages::today) fn down(x: f32) -> gpui_kit::MouseDownEvent {
    gpui_kit::MouseDownEvent {
        button: MouseButton::Left,
        position: point(px(x), px(10.)),
        modifiers: Default::default(),
        click_count: 1,
        first_mouse: false,
    }
}
pub(in crate::app::shell::pages::today) fn movement(
    x: f32,
    button: Option<MouseButton>,
) -> MouseMoveEvent {
    MouseMoveEvent {
        position: point(px(x), px(10.)),
        pressed_button: button,
        modifiers: Default::default(),
    }
}
pub(in crate::app::shell::pages::today) fn live_day_for_test(
    day_start: i64,
    day_end: i64,
) -> crate::model::Day {
    let data = crate::request::DayData {
        date: "2026-11-21".parse().expect("date"),
        bounds: UtcRange {
            start: day_start,
            end: day_end,
        },
        visible: UtcRange {
            start: day_start,
            end: day_end,
        },
        reference_range: Some(quartz_schema::query::ReferenceRange {
            start_utc_ms: day_start,
            end_utc_ms: day_end,
        }),
        metrics: quartz_schema::query::DayMetrics {
            active_ms: 3_600_000,
            focus_ratio: 1.0,
            distract_ratio: 0.0,
            unclassified_ms: 0,
            longest_focus_ms: 3_600_000,
            switches_per_hour: 0.0,
        },
        hours: vec![quartz_schema::query::HourStack {
            start_utc_ms: day_start,
            end_utc_ms: day_end,
            local_start: "2026-11-21T00:00:00+00:00[UTC]".into(),
            categories: Vec::new(),
        }],
        applications: Vec::new(),
        documents: Vec::new(),
        websites: Vec::new(),
        truncated: false,
        timeline_truncated: false,
        categories: Vec::new(),
        raw: Vec::new(),
        pending: Vec::new(),
    };
    crate::model::Day::from_protocol(data).expect("live day")
}
#[test]
pub(in crate::app::shell::pages::today) fn selection_time_edits_validate_order_day_bounds_and_current_time()
 {
    let day = live_day_for_test(1_795_219_200_000, 1_795_305_600_000);
    let ctx = day.live_time_context().expect("context");
    let range = edited_selection_range(&ctx, "10:20", "11:05", None).expect("valid edit");
    assert_eq!(range.end - range.start, 45 * 60_000);
    assert_eq!(
        day.span_for_utc(range),
        Some(TimeSpan::new(TimeOfDay::hm(10, 20), TimeOfDay::hm(11, 5)))
    );
    for (start, end) in [
        ("11:05", "10:20"),
        ("10:20", "10:20"),
        ("25:00", "26:00"),
        ("10:", "11:05"),
    ] {
        assert_eq!(
            edited_selection_range(&ctx, start, end, None),
            None,
            "{start} – {end}"
        );
    }
    assert_eq!(
        edited_selection_range(&ctx, "10:20", "11:05", Some(range.end - 1)),
        None
    );
    assert_eq!(
        edited_selection_range(&ctx, "10:20", "11:05", Some(range.end)),
        Some(range)
    );
}

#[test]
pub(in crate::app::shell::pages::today) fn today_release_outside_tile_then_zoom_mouse_and_keyboard_activation()
 {
    let mut page = today();
    let subject = DetailsSubject::Segment(crate::model::SegmentId::new(1));
    page.timeline
        .timeline_input(&page.day, TimelineInput::Down(&down(240.)));
    assert_eq!(
        page.timeline.timeline_input(
            &page.day,
            TimelineInput::Move(&movement(120., Some(MouseButton::Left)))
        ),
        TimelineEffect::Redraw
    );
    assert_eq!(
        page.timeline.view(&page.day).span().start(),
        TimeOfDay::hm(9, 0)
    );
    page.timeline
        .timeline_input(&page.day, TimelineInput::Up { now_utc_ms: None });
    assert!(
        page.timeline.pan.is_none(),
        "releasing outside the originating tile ends the drag"
    );
    page.timeline
        .timeline_input(&page.day, TimelineInput::Zoom(ZoomStep::Out));
    let zoomed = page.timeline.view(&page.day);
    page.timeline.timeline_input(
        &page.day,
        TimelineInput::Move(&movement(60., Some(MouseButton::Left))),
    );
    assert_eq!(
        page.timeline.view(&page.day),
        zoomed,
        "a press from elsewhere cannot resume the old pan"
    );
    page.timeline
        .timeline_input(&page.day, TimelineInput::Down(&down(240.)));
    let click = ClickEvent::Mouse(gpui_kit::MouseClickEvent {
        down: down(240.),
        up: gpui_kit::MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(240.), px(10.)),
            modifiers: Default::default(),
            click_count: 1,
        },
    });
    assert_eq!(
        page.timeline.timeline_input(
            &page.day,
            TimelineInput::Activate {
                event: &click,
                subject,
                now_utc_ms: None,
            }
        ),
        TimelineEffect::Select(subject)
    );
    page.timeline
        .timeline_input(&page.day, TimelineInput::Down(&down(240.)));
    page.timeline.timeline_input(
        &page.day,
        TimelineInput::Move(&movement(120., Some(MouseButton::Left))),
    );
    assert_eq!(
        page.timeline.timeline_input(
            &page.day,
            TimelineInput::Activate {
                event: &click,
                subject,
                now_utc_ms: None,
            }
        ),
        TimelineEffect::None,
        "mouse release after a drag does not select"
    );
    page.timeline
        .timeline_input(&page.day, TimelineInput::Down(&down(240.)));
    page.timeline.timeline_input(
        &page.day,
        TimelineInput::Move(&movement(120., Some(MouseButton::Left))),
    );
    assert_eq!(
        page.timeline.timeline_input(
            &page.day,
            TimelineInput::Activate {
                event: &ClickEvent::default(),
                subject,
                now_utc_ms: None,
            }
        ),
        TimelineEffect::Select(subject),
        "keyboard and accessibility activation must bypass mouse suppression"
    );
}

#[test]
pub(in crate::app::shell::pages::today) fn select_mode_below_threshold_clicks_and_drag_opens_snapped_range_or_cancels_on_escape()
 {
    const DAY_START: i64 = 1_795_219_200_000;
    const MINUTE_MS: i64 = 60_000;
    const HOUR_MS: i64 = 60 * MINUTE_MS;

    let mut page = today();
    page.day = live_day_for_test(DAY_START, DAY_START + 24 * HOUR_MS);
    page.timeline.drag_mode = TimelineDragMode::Select;
    page.timeline.plot_origin_x = Some(100.);
    page.timeline.plot_width = Some(480.);
    let subject = DetailsSubject::Segment(crate::model::SegmentId::new(1));

    // Sub-threshold horizontal jitter keeps existing click selection behavior.
    page.timeline
        .timeline_input(&page.day, TimelineInput::Down(&down(220.)));
    assert_eq!(
        page.timeline.timeline_input(
            &page.day,
            TimelineInput::Move(&movement(222., Some(MouseButton::Left)))
        ),
        TimelineEffect::None
    );
    let click = ClickEvent::Mouse(gpui_kit::MouseClickEvent {
        down: down(220.),
        up: gpui_kit::MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(222.), px(10.)),
            modifiers: Default::default(),
            click_count: 1,
        },
    });
    assert_eq!(
        page.timeline.timeline_input(
            &page.day,
            TimelineInput::Activate {
                event: &click,
                subject,
                now_utc_ms: None,
            }
        ),
        TimelineEffect::Select(subject)
    );

    // Dragging past threshold in [08:00, 12:00) (2 px/min) from 09:00 to 11:00 with
    // today clamped to 10:30:40 emits CreateRange([09:00, 10:30)).
    page.timeline
        .timeline_input(&page.day, TimelineInput::Down(&down(220.)));
    assert_eq!(
        page.timeline.timeline_input(
            &page.day,
            TimelineInput::Move(&movement(460., Some(MouseButton::Left)))
        ),
        TimelineEffect::Redraw
    );
    assert_eq!(
        page.timeline.timeline_input(
            &page.day,
            TimelineInput::Up {
                now_utc_ms: Some(DAY_START + 10 * HOUR_MS + 30 * MINUTE_MS + 40_000),
            }
        ),
        TimelineEffect::CreateRange(UtcRange {
            start: DAY_START + 9 * HOUR_MS,
            end: DAY_START + 10 * HOUR_MS + 30 * MINUTE_MS,
        })
    );

    // Escape cancels an active drag without creating an annotation or selecting the tile.
    page.timeline
        .timeline_input(&page.day, TimelineInput::Down(&down(220.)));
    page.timeline.timeline_input(
        &page.day,
        TimelineInput::Move(&movement(340., Some(MouseButton::Left))),
    );
    assert_eq!(
        page.timeline
            .timeline_input(&page.day, TimelineInput::CancelDrag),
        TimelineEffect::Redraw
    );
    assert_eq!(
        page.timeline.timeline_input(
            &page.day,
            TimelineInput::Activate {
                event: &click,
                subject,
                now_utc_ms: None,
            }
        ),
        TimelineEffect::None
    );
}
#[test]
pub(in crate::app::shell::pages::today) fn today_unpressed_move_zoom_and_full_day_clear_pan() {
    for input in [
        TimelineInput::Move(&movement(120., None)),
        TimelineInput::Zoom(ZoomStep::In),
        TimelineInput::ToggleFullDay,
    ] {
        let mut page = today();
        page.timeline
            .timeline_input(&page.day, TimelineInput::Down(&down(240.)));
        page.timeline.timeline_input(
            &page.day,
            TimelineInput::Move(&movement(120., Some(MouseButton::Left))),
        );
        page.timeline.timeline_input(&page.day, input);
        assert!(page.timeline.pan.is_none());
    }
}

#[test]
pub(in crate::app::shell::pages::today) fn formatted_tick_widths_control_spacing_and_edge_clipping()
{
    let scale = ScaleFactor::try_new(1.).expect("scale");
    let short = PlotGeometry::new(
        600.,
        scale,
        1.,
        View::full_day(),
        |time| time.to_string(),
        |_| 36.,
    )
    .expect("plot");
    let long = PlotGeometry::new(
        600.,
        scale,
        1.,
        View::full_day(),
        |time| format!("{time} AM"),
        |label| {
            assert!(label.ends_with(" AM"), "measure the actual formatted label");
            96.
        },
    )
    .expect("plot");
    assert!(long.ticks.len() < short.ticks.len());
    for pair in long.ticks.windows(2) {
        let [left, right] = pair else {
            unreachable!("two ticks");
        };
        assert!(
            (right.tick.fraction - left.tick.fraction) * long.width
                >= (left.width + right.width) / 2. + 8.
        );
    }
    let shown: Vec<_> = long.labels().collect();
    assert!(
        shown
            .iter()
            .all(|tick| tick.tick.fraction > 0. && tick.tick.fraction < 1.)
    );
    assert!(shown.iter().all(|tick| tick.width == 96.));
}

#[test]
pub(in crate::app::shell::pages::today) fn enlarged_clock_labels_do_not_overlap_on_25_hour_days() {
    let span = TimeSpan::new(
        TimeOfDay::START,
        TimeOfDay::from_elapsed_millis(25 * 60 * 60 * 1000),
    );
    let geometry = PlotGeometry::new(
        480.,
        ScaleFactor::try_new(1.25).expect("scale"),
        1.,
        View::new(span).expect("day"),
        |time| format!("{time} PM"),
        |_| 216.,
    )
    .expect("plot");
    let labels: Vec<_> = geometry.labels().collect();
    assert!(!labels.is_empty());
    for pair in labels.windows(2) {
        let [left, right] = pair else {
            unreachable!("pair");
        };
        let gap = geometry.grid.snap(right.tick.fraction)
            - geometry.grid.snap(left.tick.fraction)
            - (left.width + right.width) / 2.;
        assert!(gap >= TICK_LABEL_GAP);
    }
}

#[test]
pub(in crate::app::shell::pages::today) fn high_contrast_labels_use_window_pair_and_their_own_row_height()
 {
    let theme = ThemeBundle::embedded().expect("theme");
    let mut colors: SystemColors = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/themes/preview-high-contrast.json"
    )))
    .expect("colors");
    colors.window_text = colors.highlight;
    let palette = Palette::high_contrast(&colors);
    for factor in [1., 2.25] {
        let ui = Widgets {
            palette: &palette,
            metrics: theme.tokens.metrics(),
            text_scale: TextScale::try_new(factor).expect("text scale"),
        };
        for height in [
            TimelineView::track_height(&ui),
            TimelineView::lane_height(&ui),
        ] {
            let mut label =
                ui.block_label(height, "Title".into(), palette.text_on(palette.accent_fill));
            let style = label.style();
            assert_eq!(style.background, Some(colors.window.into()));
            assert_eq!(style.text_style().color, Some(colors.window_text));
            assert_eq!(
                style.size.height,
                Some((height - 2. * ui.metrics.layout.divider).into())
            );
        }
    }
}

#[test]
pub(in crate::app::shell::pages::today) fn simulated_tile_drag_pans_and_suppresses_selection_even_after_returning_to_origin()
 {
    let view = View::new(TimeSpan::new(TimeOfDay::hm(8, 0), TimeOfDay::hm(12, 0))).expect("view");
    let mut gesture = PanGesture::new(240., view);
    assert_eq!(gesture.move_to(239.), None);
    assert!(gesture.selects(), "small pointer jitter is a click");
    let panned = gesture
        .panned_to(120., 480., TimeSpan::DAY)
        .expect("drag pans");
    assert_eq!(panned.span().start(), TimeOfDay::hm(9, 0));
    assert!(!gesture.selects(), "drag must not select a tile");
    gesture.move_to(240.);
    assert!(!gesture.selects(), "returning to the origin remains a drag");
    assert!(
        PanGesture::new(240., view).selects(),
        "the next click may select"
    );
}

#[test]
fn classify_menu_cancels_pointer_gestures_and_retains_the_saved_selection() {
    let mut page = today();
    let range = UtcRange {
        start: 0,
        end: 60_000,
    };
    page.timeline.select_range(range);
    page.timeline.pan = Some(PanGesture::new(20., page.timeline.view(&page.day)));
    page.timeline.range_select = Some(RangeSelectGesture::new(20., page.timeline.view(&page.day)));
    page.timeline.hover = Some(crate::app::shell::Hover {
        target: HoverTarget::MainBlock(TimeOfDay::hm(8, 0)),
        position: point(px(20.), px(30.)),
    });
    page.timeline
        .open_classify_menu(range, point(px(20.), px(30.)), None);
    assert!(page.timeline.pan.is_none());
    assert!(page.timeline.range_select.is_none());
    assert!(page.timeline.hover.is_none());
    assert_eq!(page.timeline.selected_range, Some(range));
    assert!(page.timeline.suppresses_hover());
    assert!(page.timeline.dismiss_segment_menu());
    assert!(!page.timeline.dismiss_segment_menu());
}
