//! Subject actions from the Today details menu.
use super::{AppShell, Page};
use crate::{
    app::{
        metrics::Density,
        widgets::{ButtonContent, ButtonStyle, ControlState, Widgets},
    },
    format::{Arg, Msg},
    link::LoadDataError,
    model::{DetailsSubject, rule_editor::PrefilledCondition},
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _, div,
};
use quartz_protocol as wire;

#[derive(Debug)]
pub(super) struct DeleteRelated {
    request: wire::DataDeleteSubjectRequest,
    busy: bool,
    error: Option<LoadDataError>,
}
impl AppShell {
    pub(super) fn selected_details_subject(&self) -> Option<wire::DataDeleteSubject> {
        let DetailsSubject::Segment(id) = self.details.as_ref()?.subject else {
            return None;
        };
        let segment = self.day.segment(id)?;
        if let Some(domain) = &segment.domain
            && !domain.is_empty()
            && domain != wire::INTERNAL_BROWSER_DOMAIN
            && domain != wire::LOCAL_FILE_BROWSER_DOMAIN
        {
            return Some(wire::DataDeleteSubject::Domain {
                domain: domain.clone(),
            });
        }
        let exe = &self.day.app(segment.app).exe;
        (!exe.is_empty()).then(|| wire::DataDeleteSubject::App { exe: exe.clone() })
    }
    pub(super) fn can_delete_related(&self) -> bool {
        self.live.is_some()
            && self.selected_details_subject().is_some()
            && self.selected_segment_utc_range().is_some()
            && self.day.date() < self.current_logical_today()
    }
    pub(super) fn create_details_privacy_rule(&mut self, cx: &mut Context<Self>) {
        let Some(subject) = self.selected_details_subject() else {
            return;
        };
        let (field, value) = match subject {
            wire::DataDeleteSubject::App { exe } => ("app.exe_name", exe),
            wire::DataDeleteSubject::Domain { domain } => ("web.domain", domain),
        };
        self.set_page(Page::Rules, cx);
        self.open_privacy_rule(
            PrefilledCondition {
                field,
                op: "equals",
                value,
            },
            cx,
        );
    }
    pub(super) fn request_delete_related(&mut self, cx: &mut Context<Self>) {
        if !self.can_delete_related() {
            return;
        }
        let Some(subject) = self.selected_details_subject() else {
            return;
        };
        let Some(range) = self.selected_segment_utc_range() else {
            return;
        };
        self.delete_related = Some(DeleteRelated {
            request: wire::DataDeleteSubjectRequest {
                subject,
                start_utc_ms: range.start,
                end_utc_ms: range.end,
            },
            busy: false,
            error: None,
        });
        cx.notify();
    }
    fn confirm_delete_related(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &mut self.delete_related else {
            return;
        };
        if state.busy {
            return;
        }
        let Some(link) = self.live.as_ref().map(|live| live.link.clone()) else {
            return;
        };
        state.busy = true;
        state.error = None;
        let request = state.request.clone();
        cx.spawn(async move |this, cx| {
            let result = link.delete_data_subject(request).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(_) => {
                        this.delete_related = None;
                        this.cancel_details(cx);
                        this.retry_day(cx);
                    }
                    Err(error) => {
                        if let Some(state) = &mut this.delete_related {
                            state.busy = false;
                            state.error = Some(error);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn render_delete_related_dialog(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.delete_related.as_ref()?;
        let subject = match &state.request.subject {
            wire::DataDeleteSubject::App { exe } => exe,
            wire::DataDeleteSubject::Domain { domain } => domain,
        };
        let zone = jiff::tz::TimeZone::try_system().unwrap_or(jiff::tz::TimeZone::UTC);
        let hour_cycle = self
            .day_snapshot()
            .and_then(|snapshot| snapshot.locale)
            .map(|locale| locale.hour_cycle);
        let start = self
            .formatter
            .backup_timestamp(state.request.start_utc_ms, &zone, hour_cycle)
            .unwrap_or_default();
        let end = self
            .formatter
            .backup_timestamp(state.request.end_utc_ms, &zone, hour_cycle)
            .unwrap_or_default();
        let range = format!("{start} – {end}");
        let content = div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.m)
            .child(self.formatter.text_with(
                Msg::TodayDetailsDeletePrompt,
                &[Arg::Name.with(subject), Arg::Range.with(&range)],
            ))
            .children(state.error.as_ref().map(|_| {
                div()
                    .text_color(ui.palette.text_primary)
                    .child(self.formatter.text(Msg::TodayDetailsDeleteFailed))
            }));
        let control = if state.busy {
            ControlState::Disabled
        } else {
            ControlState::Rest
        };
        let cancel = ui
            .button_in_state(
                "details-delete-cancel",
                Density::Standard,
                ButtonContent::Label(self.formatter.text(Msg::SettingsCancel)),
                ButtonStyle::Standard,
                control,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if this
                    .delete_related
                    .as_ref()
                    .is_some_and(|state| !state.busy)
                {
                    this.delete_related = None;
                    cx.notify();
                }
            }));
        let confirm = ui
            .button_in_state(
                "details-delete-confirm",
                Density::Standard,
                ButtonContent::Label(self.formatter.text(Msg::TodayDetailsDeleteConfirm)),
                ButtonStyle::Danger,
                control,
            )
            .on_click(cx.listener(|this, _, _, cx| this.confirm_delete_related(cx)));
        Some(
            ui.dialog_smoke(ui.dialog(
                &self.formatter.text(Msg::TodayDetailsDeleteTitle),
                content,
                [cancel, confirm],
            ))
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .into_any_element(),
        )
    }
}
