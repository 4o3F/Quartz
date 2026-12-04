//! State owned by the Today page, including details, annotations and timeline interactions.

use gpui_kit::{Pixels, Point, ScrollHandle};
use quartz_protocol as wire;

use crate::{
    app::shell::{
        Hover, HoverTarget, LaneMode, OpenDetails, PanelContent, RangeChoice,
        calendar::CalendarMonth,
        pages::today::{
            annotation_editor::AnnotationInputs,
            details_more::DeleteRelated,
            live_details::{DetailPhase, DetailUpdate, LivePanel, PanelHeading},
            timeline::{PanGesture, SegmentContextMenu, SelectionInputs, TimelineDragMode},
            view::TodayMenu,
        },
        synced_input::SyncedInput,
    },
    link::{DetailData, DetailGeneration, DetailRequest, LoadDataError, UtcRange},
    model::{
        AnnotationEditor, Day, DetailsSubject, Lane, LoadProgress, QueryProgress, RankLabel,
        RankRow, RankingKind, unclassified::real_domain,
    },
};

#[derive(Debug, Clone)]
pub(super) struct SelectionSummary {
    pub(super) range: UtcRange,
    pub(super) parts: Vec<(crate::model::CategoryName, std::time::Duration)>,
}

/// Today data and interaction state, independent of the page entity.
#[derive(Debug)]
pub(in crate::app::shell) struct TodayState {
    pub(super) calendar: Option<CalendarMonth>,
    pub(super) day: Day,
    pub(super) details: Option<OpenDetails>,
    pub(super) detail_generation: DetailGeneration,
    /// Scroll position of the details panel, kept across beside and overlay placement.
    pub(super) details_scroll: ScrollHandle,
    pub(super) annotation_editor: AnnotationEditor,
    pub(super) annotation_inputs: SyncedInput<AnnotationInputs>,
    pub(super) ranking: RankingKind,
    pub(super) lanes: LaneMode,
    pub(super) range: RangeChoice,
    pub(super) hover: Option<Hover>,
    pub(super) plot_origin_x: Option<f32>,
    pub(super) plot_origin_y: Option<Pixels>,
    pub(super) plot_width: Option<f32>,
    pub(super) drag_mode: TimelineDragMode,
    pub(super) pan: Option<PanGesture>,
    pub(super) range_select: Option<crate::timeline_scale::RangeSelectGesture>,
    pub(super) segment_menu: Option<SegmentContextMenu>,
    pub(super) today_menu: Option<TodayMenu>,
    pub(super) delete_related: Option<DeleteRelated>,
    pub(super) selected_range: Option<UtcRange>,
    pub(super) selection_summary: Option<SelectionSummary>,
    pub(super) selection_inputs: Option<SelectionInputs>,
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
            calendar: None,
            day,
            details,
            detail_generation: Default::default(),
            details_scroll: ScrollHandle::new(),
            annotation_editor: AnnotationEditor::new(),
            annotation_inputs: Default::default(),
            ranking: RankingKind::default(),
            lanes: LaneMode::Swimlanes,
            range,
            hover: None,
            plot_origin_x: None,
            plot_origin_y: None,
            plot_width: None,
            drag_mode: TimelineDragMode::default(),
            pan: None,
            range_select: None,
            segment_menu: None,
            today_menu: None,
            delete_related: None,
            selected_range: None,
            selection_summary: None,
            selection_inputs: None,
        }
    }

    /// Discard overlays and pointer gestures when leaving the current page or day.
    pub(in crate::app::shell) fn reset_navigation(&mut self) {
        self.calendar = None;
        self.selection_summary = None;
        self.hover = None;
        self.pan = None;
        self.range_select = None;
        self.segment_menu = None;
        self.today_menu = None;
    }

    /// The subject of the open details sidebar.
    pub(in crate::app::shell) fn details_subject(&self) -> Option<DetailsSubject> {
        self.details
            .as_ref()
            .and_then(|details| match &details.content {
                #[cfg(any(test, feature = "preview"))]
                PanelContent::Fixture(_) => Some(details.subject),
                PanelContent::Live(panel) => (self.day.detail_request(details.subject).as_ref()
                    == Some(&panel.request))
                .then_some(details.subject),
            })
    }

    pub(in crate::app::shell) fn selected_details_subject(
        &self,
    ) -> Option<wire::data::DataDeleteSubject> {
        let DetailsSubject::Segment(id) = self.details.as_ref()?.subject else {
            return None;
        };
        let segment = self.day.segment(id)?;
        if let Some(domain) = segment.domain.as_deref().and_then(real_domain) {
            return Some(wire::data::DataDeleteSubject::Domain {
                domain: domain.to_owned(),
            });
        }
        let exe = &self.day.app(segment.app).exe;
        (!exe.is_empty()).then(|| wire::data::DataDeleteSubject::App { exe: exe.clone() })
    }

    pub(in crate::app::shell) fn today_annotation_count(&self) -> usize {
        self.annotation_editor
            .list()
            .map_or(0, |list| list.items.len())
    }

    pub(in crate::app::shell) fn open_live_details(
        &mut self,
        subject: DetailsSubject,
    ) -> Option<DetailRequest> {
        let request = self.day.detail_request(subject)?;
        let (heading, subtitle) = match subject {
            DetailsSubject::App(app) => {
                let info = self.day.app(app);
                (
                    PanelHeading::Text(info.name.clone()),
                    (!info.exe.is_empty()).then(|| info.exe.clone()),
                )
            }
            DetailsSubject::Segment(id) => match self.day.segment(id) {
                Some(segment) => {
                    let info = self.day.app(segment.app);
                    (
                        PanelHeading::Text(info.name.clone()),
                        (!info.exe.is_empty()).then(|| info.exe.clone()),
                    )
                }
                None => (PanelHeading::Intervals, None),
            },
            DetailsSubject::MainBlock(_) => (PanelHeading::Intervals, None),
            DetailsSubject::Document(id) => match self.day.live_document(id) {
                Some(doc) => {
                    let heading = match &doc.label {
                        RankLabel::Visible(name) => PanelHeading::Text(name.clone()),
                        RankLabel::HiddenDocument
                        | RankLabel::BrowserInternal
                        | RankLabel::LocalFile => PanelHeading::HiddenDocument,
                    };
                    let mut parts = Vec::new();
                    if let Some(project) = &doc.project {
                        parts.push(project.as_str());
                    }
                    if let Some(profile) = &doc.profile {
                        parts.push(profile.as_str());
                    }
                    if let Some(app_name) = &doc.app_name {
                        parts.push(app_name.as_str());
                    }
                    if let Some(app_exe) = &doc.app_exe
                        && doc.app_name.as_deref() != Some(app_exe.as_str())
                    {
                        parts.push(app_exe.as_str());
                    }
                    let subtitle = (!parts.is_empty()).then(|| parts.join(" · "));
                    (heading, subtitle)
                }
                None => (PanelHeading::HiddenDocument, None),
            },
        };
        let color = match subject {
            DetailsSubject::Segment(id) => self
                .day
                .segment(id)
                .map(|segment| self.day.category(segment.category).color),
            DetailsSubject::App(_) | DetailsSubject::MainBlock(_) | DetailsSubject::Document(_) => {
                None
            }
        };
        let intent = request.clone();
        self.details = Some(OpenDetails {
            subject,
            content: PanelContent::Live(LivePanel {
                request,
                heading,
                subtitle,
                color,
                phase: DetailPhase::Loading(LoadProgress::Waiting),
            }),
        });
        Some(intent)
    }

    pub(in crate::app::shell) fn apply_detail_loading(
        &mut self,
        generation: DetailGeneration,
    ) -> bool {
        if let Some(OpenDetails {
            content: PanelContent::Live(panel),
            ..
        }) = &mut self.details
        {
            panel
                .phase
                .apply_loading(self.detail_generation, generation)
                == DetailUpdate::Applied
        } else {
            false
        }
    }

    pub(in crate::app::shell) fn apply_detail_progress(
        &mut self,
        generation: DetailGeneration,
        progress: QueryProgress,
    ) -> bool {
        let Some(OpenDetails {
            content: PanelContent::Live(panel),
            ..
        }) = &mut self.details
        else {
            return false;
        };
        panel.apply_progress(self.detail_generation, generation, progress) == DetailUpdate::Applied
    }

    pub(in crate::app::shell) fn apply_detail_loaded(
        &mut self,
        generation: DetailGeneration,
        result: Result<DetailData, LoadDataError>,
    ) -> bool {
        let Some(OpenDetails {
            content: PanelContent::Live(panel),
            ..
        }) = &mut self.details
        else {
            return false;
        };
        panel.apply_loaded(self.detail_generation, generation, result) == DetailUpdate::Applied
    }

    pub(in crate::app::shell) fn ensure_annotation_day_context(&mut self) {
        if self.annotation_editor.day_context().is_none() {
            let context = self.day.live_time_context();
            let _ = self
                .annotation_editor
                .set_day_context(context, crate::model::PageVisibility::Hidden);
        }
    }

    pub(in crate::app::shell) fn open_create_annotation_range(
        &mut self,
        range: UtcRange,
        category: Option<wire::Uuid>,
    ) {
        self.ensure_annotation_day_context();
        self.annotation_editor.open_create(range, category);
        self.annotation_inputs.mark_dirty();
    }

    pub(in crate::app::shell) fn open_create_annotation_default(&mut self) {
        self.ensure_annotation_day_context();
        self.annotation_editor.open_create_default();
        self.annotation_inputs.mark_dirty();
    }

    pub(in crate::app::shell) fn set_hover(
        &mut self,
        target: HoverTarget,
        position: Point<Pixels>,
    ) -> bool {
        if self.hover.map(|hover| hover.target) != Some(target) {
            self.hover = Some(Hover { target, position });
            return true;
        }
        false
    }

    pub(in crate::app::shell) fn clear_hover(&mut self, target: HoverTarget) -> bool {
        if self.hover.map(|hover| hover.target) == Some(target) {
            self.hover = None;
            return true;
        }
        false
    }

    pub(in crate::app::shell) fn set_drag_mode(&mut self, mode: TimelineDragMode) {
        self.drag_mode = mode;
        self.selected_range = None;
        self.pan = None;
        self.range_select = None;
        self.hover = None;
    }

    pub(in crate::app::shell) fn set_lanes(&mut self, lanes: LaneMode) {
        self.lanes = lanes;
        self.hover = None;
    }

    pub(in crate::app::shell) fn visible_lanes(&self) -> Vec<&Lane> {
        match self.lanes {
            LaneMode::Swimlanes => self.day.lanes().iter().collect(),
            LaneMode::CategoryOnly => Vec::new(),
        }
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
    /// Today's two tabs retain the same selection and draft until the panel closes.
    pub(in crate::app::shell) fn cancel_panel(
        &mut self,
        current: Option<crate::app::shell::side_panel::SidePanel>,
        next: Option<crate::app::shell::side_panel::SidePanel>,
    ) -> bool {
        use crate::app::shell::side_panel::SidePanel;
        if current == next
            || matches!(
                (current, next),
                (Some(SidePanel::Details), Some(SidePanel::Annotation))
                    | (Some(SidePanel::Annotation), Some(SidePanel::Details))
            )
        {
            return true;
        }
        if current == Some(SidePanel::Annotation)
            && self.annotation_editor.mutating() == crate::model::MutationActivity::Busy
        {
            return false;
        }
        if matches!(current, Some(SidePanel::Details | SidePanel::Annotation)) {
            self.segment_menu = None;
            self.details = None;
            self.annotation_editor.close_draft();
        }
        true
    }
    pub(in crate::app::shell) fn dismiss_annotation_draft(&mut self) -> bool {
        use crate::model::{AnnotationEditorMode, DeleteConfirmState};
        let Some(draft) = self.annotation_editor.draft() else {
            return false;
        };
        if matches!(
            draft.mode,
            AnnotationEditorMode::Edit {
                delete_confirm: DeleteConfirmState::Confirming,
                ..
            }
        ) {
            self.annotation_editor.cancel_delete();
        } else {
            self.annotation_editor.close_draft();
        }
        true
    }
}

impl TodayState {
    pub(in crate::app::shell) fn date(&self) -> quartz_protocol::topic::LocalDate {
        self.day.date()
    }
    pub(in crate::app::shell) fn has_details(&self) -> bool {
        self.details.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::shell::{pages::today::timeline::tests::today, side_panel::SidePanel},
        model::{
            AnnotationEditorEffect, DayTimeContext, MutationActivity, PageVisibility, SegmentId,
        },
    };

    #[test]
    fn annotation_count_reads_the_loaded_list() {
        let mut page = today();
        assert_eq!(page.today_annotation_count(), 0);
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
            .annotation_editor
            .set_day_context(Some(context), PageVisibility::Hidden);
        let AnnotationEditorEffect::Query {
            date, generation, ..
        } = page.annotation_editor.load_if_needed()
        else {
            panic!("unloaded annotation list emits query");
        };
        page.annotation_editor.apply_loaded(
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
        assert_eq!(page.today_annotation_count(), 1);
    }

    #[test]
    pub(super) fn navigation_discards_today_menus_calendar_and_pointer_overlays() {
        let mut page = today();
        let position = gpui_kit::point(gpui_kit::px(10.), gpui_kit::px(20.));
        for menu in [
            TodayMenu::View(position),
            TodayMenu::Details(position),
            TodayMenu::Website {
                domain: "example.org".into(),
                position,
            },
        ] {
            page.today_menu = Some(menu);
            page.calendar = Some(CalendarMonth::new(page.day.date()));
            page.hover = Some(Hover {
                target: HoverTarget::Segment(SegmentId::new(1)),
                position,
            });
            page.range_select = Some(crate::timeline_scale::RangeSelectGesture::new(
                10.,
                page.view(),
            ));
            page.segment_menu = Some(SegmentContextMenu::new(
                UtcRange { start: 0, end: 100 },
                position,
                None,
            ));

            page.reset_navigation();

            assert!(page.today_menu.is_none());
            assert!(page.calendar.is_none());
            assert!(page.hover.is_none());
            assert!(page.pan.is_none());
            assert!(page.range_select.is_none());
            assert!(page.segment_menu.is_none());
            page.reset_navigation();
            assert!(page.today_menu.is_none());
        }
    }

    #[test]
    pub(super) fn today_tabs_retain_selection_and_draft_until_the_panel_closes() {
        let mut page = today();
        let subject = DetailsSubject::Segment(SegmentId::new(1));
        page.details = crate::app::shell::open_details(&page.day, subject);
        assert!(page.details.is_some());
        page.annotation_editor.open_create(
            UtcRange {
                start: 0,
                end: 60_000,
            },
            None,
        );
        assert!(page.cancel_panel(Some(SidePanel::Details), Some(SidePanel::Annotation)));
        assert_eq!(page.details_subject(), Some(subject));
        assert!(page.annotation_editor.draft().is_some());
        assert!(page.cancel_panel(Some(SidePanel::Annotation), Some(SidePanel::Details)));
        assert!(page.annotation_editor.draft().is_some());
        assert!(page.cancel_panel(Some(SidePanel::Details), None));
        assert!(page.details.is_none());
        assert!(page.annotation_editor.draft().is_none());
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
            .annotation_editor
            .set_day_context(Some(context), PageVisibility::Hidden);
        page.annotation_editor.open_create(
            UtcRange {
                start,
                end: start + 60_000,
            },
            None,
        );
        page.annotation_editor
            .set_kind(wire::annotations::AnnotationKind::Note);
        page.annotation_editor.set_label_input("Note".into());
        assert!(matches!(
            page.annotation_editor
                .submit(|| Some(wire::annotations::AnnotationId(
                    "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"
                        .parse()
                        .expect("annotation id")
                ))),
            AnnotationEditorEffect::Create { .. }
        ));
        assert_eq!(page.annotation_editor.mutating(), MutationActivity::Busy);
        for next in [
            None,
            Some(SidePanel::Adjudication),
            Some(SidePanel::CategoryEditor),
        ] {
            assert!(!page.cancel_panel(Some(SidePanel::Annotation), next));
            assert!(page.annotation_editor.draft().is_some());
        }
        assert!(page.cancel_panel(Some(SidePanel::Annotation), Some(SidePanel::Details)));
        assert!(page.annotation_editor.draft().is_some());
    }

    #[test]
    pub(super) fn clearing_the_panel_ignores_late_detail_responses() {
        let mut page = today();
        let stale_generation = page.detail_generation;
        let generation = stale_generation.next();
        page.detail_generation = generation;
        page.details = Some(OpenDetails {
            subject: DetailsSubject::Segment(SegmentId::new(1)),
            content: PanelContent::Live(LivePanel {
                request: DetailRequest {
                    date: page.day.date(),
                    target: crate::link::DetailTarget::App(wire::query::ApplicationId(1)),
                },
                heading: PanelHeading::Intervals,
                subtitle: None,
                color: None,
                phase: DetailPhase::Loading(LoadProgress::Waiting),
            }),
        });
        assert!(!page.apply_detail_loading(stale_generation));
        assert!(!page.apply_detail_loaded(stale_generation, Err(LoadDataError::InvalidData)));
        assert!(page.details.is_some());
        assert!(page.cancel_panel(Some(SidePanel::Details), None));
        assert!(!page.apply_detail_loading(generation));
        assert!(!page.apply_detail_loaded(generation, Err(LoadDataError::InvalidData)));
        assert!(page.details.is_none());
    }
}
