use gpui_kit::ScrollHandle;
use quartz_schema as wire;

use crate::{
    app::shell::{
        OpenDetails, PanelContent,
        pages::today::{
            details_more::DeleteRelated,
            live_details::{DetailPhase, DetailUpdate, LivePanel, PanelHeading},
        },
    },
    model::{
        Day, DetailsSubject, LoadProgress, QueryProgress, RankLabel,
        unclassified::{prefill_for_app, prefill_for_segment, real_domain},
    },
    request::{DetailData, DetailGeneration, DetailRequest, DetailTarget, LoadDataError, UtcRange},
};

#[derive(Debug)]
pub(in crate::app::shell::pages::today) struct TodayPanels {
    pub(in crate::app::shell::pages::today) details: Option<OpenDetails>,
    pub(in crate::app::shell::pages::today) detail_generation: DetailGeneration,
    /// Scroll position of the details panel, kept across beside and overlay placement.
    pub(in crate::app::shell::pages::today) details_scroll: ScrollHandle,
    pub(in crate::app::shell::pages::today) annotations:
        super::super::annotation_editor::AnnotationPanel,
    pub(in crate::app::shell::pages::today) delete_related: Option<DeleteRelated>,
}

impl TodayPanels {
    pub(in crate::app::shell::pages::today) fn new(details: Option<OpenDetails>) -> Self {
        Self {
            details,
            detail_generation: Default::default(),
            details_scroll: ScrollHandle::new(),
            annotations: Default::default(),
            delete_related: None,
        }
    }
    /// The subject of the open details sidebar.
    pub(in crate::app::shell::pages::today) fn details_subject(
        &self,
        day: &Day,
    ) -> Option<DetailsSubject> {
        self.details
            .as_ref()
            .and_then(|details| match &details.content {
                #[cfg(any(test, feature = "preview"))]
                PanelContent::Fixture(_) => Some(details.subject),
                PanelContent::Live(panel) => (day.detail_request(details.subject).as_ref()
                    == Some(&panel.request))
                .then_some(details.subject),
            })
    }

    pub(in crate::app::shell::pages::today) fn selected_details_subject(
        &self,
        day: &Day,
    ) -> Option<wire::data::DataDeleteSubject> {
        let DetailsSubject::Segment(id) = self.details.as_ref()?.subject else {
            return None;
        };
        let segment = day.segment(id)?;
        if let Some(domain) = segment.domain.as_deref().and_then(real_domain) {
            return Some(wire::data::DataDeleteSubject::Domain {
                domain: domain.to_owned(),
            });
        }
        let exe = &day.app(segment.app).exe;
        (!exe.is_empty()).then(|| wire::data::DataDeleteSubject::App { exe: exe.clone() })
    }

    pub(in crate::app::shell::pages::today) fn today_annotation_count(&self) -> usize {
        self.annotations.list().map_or(0, |list| list.items.len())
    }

    pub(in crate::app::shell::pages::today) fn open_live_details(
        &mut self,
        day: &Day,
        subject: DetailsSubject,
    ) -> Option<DetailRequest> {
        let request = day.detail_request(subject)?;
        let (heading, subtitle) = match subject {
            DetailsSubject::App(app) => {
                let info = day.app(app);
                (
                    PanelHeading::Text(info.name.clone()),
                    (!info.exe.is_empty()).then(|| info.exe.clone()),
                )
            }
            DetailsSubject::Segment(id) => match day.segment(id) {
                Some(segment) => {
                    let info = day.app(segment.app);
                    (
                        PanelHeading::Text(info.name.clone()),
                        (!info.exe.is_empty()).then(|| info.exe.clone()),
                    )
                }
                None => (PanelHeading::Intervals, None),
            },
            DetailsSubject::MainBlock(_) => (PanelHeading::Intervals, None),
            DetailsSubject::Document(id) => match day.live_document(id) {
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
            DetailsSubject::Segment(id) => day
                .segment(id)
                .map(|segment| day.category(segment.category).color),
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

    pub(in crate::app::shell::pages::today) fn apply_detail_loading(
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

    pub(in crate::app::shell::pages::today) fn apply_detail_progress(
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

    pub(in crate::app::shell::pages::today) fn apply_detail_loaded(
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

    pub(in crate::app::shell::pages::today) fn ensure_annotation_day_context(&mut self, day: &Day) {
        if self.annotations.day_context().is_none() {
            let context = day.live_time_context();
            let _ = self
                .annotations
                .set_day_context(context, crate::model::PageVisibility::Hidden);
        }
    }

    pub(in crate::app::shell::pages::today) fn open_create_annotation_range(
        &mut self,
        day: &Day,
        range: UtcRange,
        category: Option<wire::Uuid>,
    ) {
        self.ensure_annotation_day_context(day);
        self.annotations.open_create(range, category);
    }

    pub(in crate::app::shell::pages::today) fn open_create_annotation_default(
        &mut self,
        day: &Day,
    ) {
        self.ensure_annotation_day_context(day);
        self.annotations.open_create_default();
    }

    /// Today's two tabs retain the same selection and draft until the panel closes.
    pub(in crate::app::shell::pages::today) fn cancel_panel(
        &mut self,
        timeline: &mut super::super::timeline::TimelineCanvas,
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
            && self.annotations.mutating() == crate::model::MutationActivity::Busy
        {
            return false;
        }
        if matches!(current, Some(SidePanel::Details | SidePanel::Annotation)) {
            timeline.dismiss_segment_menu();
            self.details = None;
            self.annotations.close_draft();
        }
        true
    }

    pub(in crate::app::shell::pages::today) fn has_details(&self) -> bool {
        self.details.is_some()
    }

    /// Prefill for a classification rule matching the selected segment's website or app, or the
    /// selected app.
    pub(in crate::app::shell::pages::today) fn selected_rule_prefill(
        &self,
        day: &Day,
    ) -> Option<crate::model::ClassificationRulePrefill> {
        match self.details.as_ref()?.subject {
            DetailsSubject::Segment(id) => {
                let segment = day.segment(id)?;
                prefill_for_segment(segment.domain.as_deref(), day.app(segment.app))
            }
            DetailsSubject::App(app) => {
                let info = day.app(app);
                prefill_for_app(Some(&info.exe), &info.name)
            }
            DetailsSubject::MainBlock(_) | DetailsSubject::Document(_) => None,
        }
    }

    pub(in crate::app::shell::pages::today) fn selected_segment_utc_range(
        &self,
    ) -> Option<UtcRange> {
        let details = self.details.as_ref()?;
        match &details.content {
            PanelContent::Live(panel) => match &panel.request.target {
                DetailTarget::Segment { range, .. } => Some(*range),
                DetailTarget::App(_) | DetailTarget::Document { .. } => None,
            },
            #[cfg(any(test, feature = "preview"))]
            PanelContent::Fixture(_) => None,
        }
    }
}
