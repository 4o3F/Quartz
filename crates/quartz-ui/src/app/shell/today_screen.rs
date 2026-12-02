//! State owned by the Today page, including details, annotations and timeline interactions.

use gpui_kit::{Pixels, Point, ScrollHandle};
use quartz_protocol as wire;

use super::{
    Hover, HoverTarget, LaneMode, OpenDetails, PanelContent, RangeChoice,
    annotation_editor::AnnotationInputs,
    calendar::CalendarMonth,
    details_more::DeleteRelated,
    live_details::{DetailPhase, DetailUpdate, LivePanel, PanelHeading},
    open_details,
    synced_input::SyncedInput,
    timeline::{PanGesture, SegmentContextMenu, SelectionInputs, TimelineDragMode},
    today::TodayMenu,
};
use crate::{
    link::{DetailData, DetailGeneration, DetailRequest, LoadDataError, UtcRange},
    model::{
        AnnotationEditor, CategoryTotal, Day, DaySummary, DetailsSubject, Lane, LoadProgress,
        QueryProgress, RankLabel, RankRow, RankingKind, unclassified::real_domain,
    },
};

/// Today page state stored directly in the application shell.
#[derive(Debug)]
pub(super) struct TodayScreen {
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
    pub(super) selection_inputs: Option<SelectionInputs>,
}

impl TodayScreen {
    pub(super) fn new(day: Day, details: Option<DetailsSubject>, range: RangeChoice) -> Self {
        let details = details.and_then(|subject| open_details(&day, subject));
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
            selection_inputs: None,
        }
    }

    /// The subject of the open details sidebar.
    pub(super) fn details_subject(&self) -> Option<DetailsSubject> {
        self.details
            .as_ref()
            .and_then(|details| match &details.content {
                PanelContent::Fixture(_) => Some(details.subject),
                PanelContent::Live(panel) => (self.day.detail_request(details.subject).as_ref()
                    == Some(&panel.request))
                .then_some(details.subject),
            })
    }

    pub(super) fn selected_details_subject(&self) -> Option<wire::data::DataDeleteSubject> {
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

    pub(super) fn today_annotation_count(
        &self,
        #[cfg(feature = "preview")] is_preview: bool,
    ) -> usize {
        #[cfg(feature = "preview")]
        if is_preview {
            return 3;
        }
        self.annotation_editor
            .list()
            .map_or(0, |list| list.items.len())
    }

    pub(super) fn today_summary(
        &self,
        #[cfg(feature = "preview")] preview: Option<&super::preview::PreviewDay>,
    ) -> DaySummary {
        #[cfg(feature = "preview")]
        if let Some(overview) = preview.and_then(|preview| preview.overview.as_ref()) {
            return overview.summary;
        }
        *self.day.summary()
    }

    pub(super) fn today_category_totals<'a>(
        &'a self,
        #[cfg(feature = "preview")] preview: Option<&'a super::preview::PreviewDay>,
    ) -> &'a [CategoryTotal] {
        #[cfg(feature = "preview")]
        if let Some(overview) = preview.and_then(|preview| preview.overview.as_ref()) {
            return &overview.categories;
        }
        self.day.category_totals()
    }

    pub(super) fn open_live_details(&mut self, subject: DetailsSubject) -> Option<DetailRequest> {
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

    pub(super) fn apply_detail_loading(&mut self, generation: DetailGeneration) -> bool {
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

    pub(super) fn apply_detail_progress(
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

    pub(super) fn apply_detail_loaded(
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

    pub(super) fn ensure_annotation_day_context(&mut self) {
        if self.annotation_editor.day_context().is_none() {
            let context = self.day.live_time_context();
            let _ = self.annotation_editor.set_day_context(context);
        }
    }

    pub(super) fn open_create_annotation_range(
        &mut self,
        range: UtcRange,
        category: Option<wire::Uuid>,
    ) {
        self.ensure_annotation_day_context();
        self.annotation_editor.open_create(range, category);
        self.annotation_inputs.mark_dirty();
    }

    pub(super) fn open_create_annotation_default(&mut self) {
        self.ensure_annotation_day_context();
        self.annotation_editor.open_create_default();
        self.annotation_inputs.mark_dirty();
    }

    pub(super) fn set_hover(&mut self, target: HoverTarget, position: Point<Pixels>) -> bool {
        if self.hover.map(|hover| hover.target) != Some(target) {
            self.hover = Some(Hover { target, position });
            return true;
        }
        false
    }

    pub(super) fn clear_hover(&mut self, target: HoverTarget) -> bool {
        if self.hover.map(|hover| hover.target) == Some(target) {
            self.hover = None;
            return true;
        }
        false
    }

    pub(super) fn set_drag_mode(&mut self, mode: TimelineDragMode) {
        self.drag_mode = mode;
        self.selected_range = None;
        self.pan = None;
        self.range_select = None;
        self.hover = None;
    }

    pub(super) fn set_lanes(&mut self, lanes: LaneMode) {
        self.lanes = lanes;
        self.hover = None;
    }

    pub(super) fn visible_lanes(&self, #[cfg(feature = "preview")] is_preview: bool) -> Vec<&Lane> {
        let lanes: Vec<_> = match self.lanes {
            LaneMode::Swimlanes => self.day.lanes().iter().collect(),
            LaneMode::CategoryOnly => Vec::new(),
        };
        #[cfg(feature = "preview")]
        let lanes = {
            let mut lanes = lanes;
            if is_preview
                && let Some(rows) =
                    super::preview::today_rankings(&self.day, crate::model::RankingKind::Apps)
            {
                lanes.sort_by_key(|lane| {
                    rows.iter()
                        .position(|row| row.key == crate::model::RankKey::App(lane.app))
                });
            }
            lanes
        };
        lanes
    }

    pub(super) fn ranking_rows(&self) -> &[RankRow] {
        if self.ranking == RankingKind::Domains
            && !matches!(self.day.source(), super::DaySource::Fixture)
        {
            self.day.websites()
        } else {
            self.day.ranking(self.ranking)
        }
    }
}
