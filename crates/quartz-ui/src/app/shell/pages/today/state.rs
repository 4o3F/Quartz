//! State owned by the Today page, including details, annotations and timeline interactions.

use crate::{
    app::shell::{RangeChoice, pages::today::view::TodayMenu},
    model::{Day, DetailsSubject, RankRow, RankingKind},
};

/// Today data and interaction state, independent of the page entity.
#[derive(Debug)]
pub(in crate::app::shell) struct TodayState {
    pub(super) calendar: super::calendar::TodayCalendar,
    pub(super) day: Day,
    pub(super) panels: super::panel::TodayPanels,
    pub(super) timeline: super::timeline::TimelineCanvas,
    pub(super) ranking: RankingKind,
    pub(super) today_menu: Option<TodayMenu>,
}

impl TodayState {
    pub(in crate::app::shell) fn new(
        day: Day,
        _details: Option<DetailsSubject>,
        range: RangeChoice,
    ) -> Self {
        #[cfg(not(any(test, feature = "preview")))]
        let details = None;
        #[cfg(any(test, feature = "preview"))]
        let details = _details.and_then(|subject| crate::app::shell::open_details(&day, subject));
        Self {
            calendar: Default::default(),
            day,
            panels: super::panel::TodayPanels::new(details),
            timeline: super::timeline::TimelineCanvas::new(range),
            ranking: RankingKind::default(),
            today_menu: None,
        }
    }

    /// Discard overlays and pointer gestures when leaving the current page or day.
    pub(in crate::app::shell) fn reset_navigation(&mut self) {
        self.calendar.dismiss();
        self.timeline.reset_navigation();
        self.today_menu = None;
    }

    pub(in crate::app::shell) fn ranking_rows(&self) -> &[RankRow] {
        #[cfg(any(test, feature = "preview"))]
        if matches!(self.day.source(), crate::app::shell::DaySource::Fixture) {
            return self.day.ranking(self.ranking);
        }
        if self.ranking == RankingKind::Domains {
            self.day.websites()
        } else {
            self.day.ranking(self.ranking)
        }
    }
}

impl TodayState {
    pub(in crate::app::shell) fn has_details(&self) -> bool {
        self.panels.has_details()
    }

    pub(in crate::app::shell) fn date(&self) -> quartz_schema::topic::LocalDate {
        self.day.date()
    }
}

impl TodayState {
    pub(super) fn dismiss_timeline_transient(&mut self) -> bool {
        self.today_menu.take().is_some() || self.timeline.dismiss_timeline_transient(&self.day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::shell::{
            Hover, HoverTarget, OpenDetails, PanelContent,
            pages::today::{
                live_details::{DetailPhase, LivePanel, PanelHeading},
                timeline::{SegmentContextMenu, tests::today},
            },
            side_panel::SidePanel,
        },
        model::{
            AnnotationEditorEffect, DayTimeContext, DetailsSubject, LoadProgress, MutationActivity,
            PageVisibility, SegmentId,
        },
        request::{DetailRequest, LoadDataError, UtcRange},
    };
    use quartz_schema as wire;

    #[test]
    fn annotation_count_reads_the_loaded_list() {
        let mut page = today();
        assert_eq!(page.panels.today_annotation_count(), 0);
        let date = page.day.date();
        let start = date
            .at(0, 0, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .expect("fixture midnight")
            .timestamp()
            .as_millisecond();
        let context = DayTimeContext {
            date,
            bounds: UtcRange {
                start,
                end: start + 86_400_000,
            },
            zone: jiff::tz::TimeZone::UTC,
        };
        let _ = page
            .panels
            .annotations
            .set_day_context(Some(context), PageVisibility::Hidden);
        let AnnotationEditorEffect::Query {
            date, generation, ..
        } = page.panels.annotations.load_if_needed()
        else {
            panic!("unloaded annotation list emits query");
        };
        page.panels.annotations.apply_loaded(
            generation,
            date,
            Ok(wire::annotations::QueryAnnotationsResponse {
                entities: vec![wire::annotations::SavedAnnotation {
                    uuid: wire::annotations::AnnotationId(
                        "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"
                            .parse()
                            .expect("annotation id"),
                    ),
                    kind: wire::annotations::AnnotationKind::Note,
                    start_utc_ms: start,
                    end_utc_ms: start + 60_000,
                    category: None,
                    label_preset: None,
                    label: Some("Note".into()),
                    note: None,
                    created_utc_ms: start,
                    updated_utc_ms: start,
                }],
                versions: wire::query::QueryVersions("fixture".into()),
                truncated: false,
            }),
        );
        assert_eq!(page.panels.today_annotation_count(), 1);
    }

    #[test]
    pub(super) fn navigation_discards_today_menus_calendar_and_pointer_overlays() {
        let mut page = today();
        let position = gpui_kit::point(gpui_kit::px(10.), gpui_kit::px(20.));
        for menu in [
            TodayMenu::View(position),
            TodayMenu::Details(position),
            TodayMenu::CreateRule {
                prefill: crate::model::unclassified::prefill_for_domain("example.org")
                    .expect("prefill"),
                position,
            },
        ] {
            page.today_menu = Some(menu);
            page.calendar.open(page.day.date());
            page.timeline.preview_hover(Hover {
                target: HoverTarget::Segment(SegmentId::new(1)),
                position,
            });
            page.timeline
                .set_range_select(Some(crate::timeline_scale::RangeSelectGesture::new(
                    10.,
                    page.timeline.view(&page.day),
                )));
            page.timeline.preview_segment_menu(SegmentContextMenu::new(
                UtcRange { start: 0, end: 100 },
                position,
                None,
            ));

            page.reset_navigation();

            assert!(page.today_menu.is_none());
            assert!(!page.calendar.is_open());
            assert!(page.timeline.hover().is_none());
            assert!(page.timeline.pan().is_none());
            assert!(page.timeline.range_select().is_none());
            assert!(page.timeline.segment_menu().is_none());
            page.reset_navigation();
            assert!(page.today_menu.is_none());
        }
    }

    #[test]
    pub(super) fn today_tabs_retain_selection_and_draft_until_the_panel_closes() {
        let mut page = today();
        let subject = DetailsSubject::Segment(SegmentId::new(1));
        page.panels.details = crate::app::shell::open_details(&page.day, subject);
        assert!(page.panels.details.is_some());
        page.panels.annotations.open_create(
            UtcRange {
                start: 0,
                end: 60_000,
            },
            None,
        );
        assert!(page.panels.cancel_panel(
            &mut page.timeline,
            Some(SidePanel::Details),
            Some(SidePanel::Annotation)
        ));
        assert_eq!(page.panels.details_subject(&page.day), Some(subject));
        assert!(page.panels.annotations.draft().is_some());
        assert!(page.panels.cancel_panel(
            &mut page.timeline,
            Some(SidePanel::Annotation),
            Some(SidePanel::Details)
        ));
        assert!(page.panels.annotations.draft().is_some());
        assert!(
            page.panels
                .cancel_panel(&mut page.timeline, Some(SidePanel::Details), None)
        );
        assert!(page.panels.details.is_none());
        assert!(page.panels.annotations.draft().is_none());
    }

    #[test]
    pub(super) fn a_busy_annotation_blocks_panel_replacement_and_preserves_the_draft() {
        let mut page = today();
        let date = page.day.date();
        let start = date
            .at(0, 0, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .expect("day start")
            .timestamp()
            .as_millisecond();
        let context = DayTimeContext {
            date,
            bounds: UtcRange {
                start,
                end: start + 86_400_000,
            },
            zone: jiff::tz::TimeZone::UTC,
        };
        let _ = page
            .panels
            .annotations
            .set_day_context(Some(context), PageVisibility::Hidden);
        page.panels.annotations.open_create(
            UtcRange {
                start,
                end: start + 60_000,
            },
            None,
        );
        page.panels
            .annotations
            .set_kind(wire::annotations::AnnotationKind::Note);
        page.panels.annotations.set_label_input("Note".into());
        assert!(matches!(
            page.panels
                .annotations
                .submit(|| Some(wire::annotations::AnnotationId(
                    "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"
                        .parse()
                        .expect("annotation id")
                ))),
            AnnotationEditorEffect::Create { .. }
        ));
        assert_eq!(page.panels.annotations.mutating(), MutationActivity::Busy);
        for next in [
            None,
            Some(SidePanel::Adjudication),
            Some(SidePanel::CategoryEditor),
        ] {
            assert!(!page.panels.cancel_panel(
                &mut page.timeline,
                Some(SidePanel::Annotation),
                next
            ));
            assert!(page.panels.annotations.draft().is_some());
        }
        assert!(page.panels.cancel_panel(
            &mut page.timeline,
            Some(SidePanel::Annotation),
            Some(SidePanel::Details)
        ));
        assert!(page.panels.annotations.draft().is_some());
    }

    #[test]
    pub(super) fn clearing_the_panel_ignores_late_detail_responses() {
        let mut page = today();
        let stale_generation = page.panels.detail_generation;
        let generation = stale_generation.next();
        page.panels.detail_generation = generation;
        page.panels.details = Some(OpenDetails {
            subject: DetailsSubject::Segment(SegmentId::new(1)),
            content: PanelContent::Live(LivePanel {
                request: DetailRequest {
                    date: page.day.date(),
                    target: crate::request::DetailTarget::App(wire::query::ApplicationId(1)),
                },
                heading: PanelHeading::Intervals,
                subtitle: None,
                color: None,
                phase: DetailPhase::Loading(LoadProgress::Waiting),
            }),
        });
        assert!(!page.panels.apply_detail_loading(stale_generation));
        assert!(
            !page
                .panels
                .apply_detail_loaded(stale_generation, Err(LoadDataError::InvalidData))
        );
        assert!(page.panels.details.is_some());
        assert!(
            page.panels
                .cancel_panel(&mut page.timeline, Some(SidePanel::Details), None)
        );
        assert!(!page.panels.apply_detail_loading(generation));
        assert!(
            !page
                .panels
                .apply_detail_loaded(generation, Err(LoadDataError::InvalidData))
        );
        assert!(page.panels.details.is_none());
    }
}
