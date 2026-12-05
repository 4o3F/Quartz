//! Subject actions from the Today details menu.
use crate::format::settings::SettingsFormat;
use crate::{
    app::{
        metrics::Density,
        shell::{Page, pages::today::TodayScreen},
        widgets::{ButtonContent, ButtonStyle, ControlState, Widgets},
    },
    format::{Arg, Msg},
    model::rule_editor::PrefilledCondition,
    request::LoadDataError,
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _, div,
};
use quartz_schema as wire;

#[derive(Debug)]
pub(in crate::app::shell) struct DeleteRelated {
    request: wire::data::DataDeleteSubjectRequest,
    busy: bool,
    error: Option<LoadDataError>,
}
impl TodayScreen {
    pub(in crate::app::shell) fn can_delete_related(&self) -> bool {
        self.data.live.is_some()
            && self
                .state
                .panels
                .selected_details_subject(&self.state.day)
                .is_some()
            && self.state.panels.selected_segment_utc_range().is_some()
            && self.state.day.date() < self.current_logical_today()
    }
    pub(in crate::app::shell) fn create_details_privacy_rule(&mut self, cx: &mut Context<Self>) {
        let Some(subject) = self.state.panels.selected_details_subject(&self.state.day) else {
            return;
        };
        let (field, value) = match subject {
            wire::data::DataDeleteSubject::App { exe } => ("app.exe_name", exe),
            wire::data::DataDeleteSubject::Domain { domain } => ("web.domain", domain),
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
    pub(in crate::app::shell) fn request_delete_related(&mut self, cx: &mut Context<Self>) {
        if !self.can_delete_related() {
            return;
        }
        let Some(subject) = self.state.panels.selected_details_subject(&self.state.day) else {
            return;
        };
        let Some(range) = self.state.panels.selected_segment_utc_range() else {
            return;
        };
        self.state.panels.delete_related = Some(DeleteRelated {
            request: wire::data::DataDeleteSubjectRequest {
                subject,
                start_utc_ms: range.start,
                end_utc_ms: range.end,
            },
            busy: false,
            error: None,
        });
        cx.notify();
    }
    pub(super) fn confirm_delete_related(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &mut self.state.panels.delete_related else {
            return;
        };
        if state.busy {
            return;
        }
        let Some(link) = self.data.live.as_ref().and_then(|live| live.link.clone()) else {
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
                        this.state.panels.delete_related = None;
                        this.cancel_details(cx);
                        this.retry_day(cx);
                    }
                    Err(error) => {
                        if let Some(state) = &mut this.state.panels.delete_related {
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
    pub(in crate::app::shell) fn render_delete_related_dialog(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let shell_formatter = self.context.env.read(cx).formatter;

        let state = self.state.panels.delete_related.as_ref()?;
        let subject = match &state.request.subject {
            wire::data::DataDeleteSubject::App { exe } => exe,
            wire::data::DataDeleteSubject::Domain { domain } => domain,
        };
        let zone = jiff::tz::TimeZone::try_system().unwrap_or(jiff::tz::TimeZone::UTC);
        let hour_cycle = self
            .day_snapshot()
            .and_then(|snapshot| snapshot.locale)
            .map(|locale| locale.hour_cycle);
        let start = shell_formatter
            .backup_timestamp(state.request.start_utc_ms, &zone, hour_cycle)
            .unwrap_or_default();
        let end = shell_formatter
            .backup_timestamp(state.request.end_utc_ms, &zone, hour_cycle)
            .unwrap_or_default();
        let range = format!("{start} – {end}");
        let content = div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.m)
            .child(shell_formatter.text_with(
                Msg::TodayDetailsDeletePrompt,
                &[Arg::Name.with(subject), Arg::Range.with(&range)],
            ))
            .children(state.error.as_ref().map(|_| {
                div()
                    .text_color(ui.palette.text_primary)
                    .child(shell_formatter.text(Msg::TodayDetailsDeleteFailed))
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
                ButtonContent::Label(shell_formatter.text(Msg::SettingsCancel)),
                ButtonStyle::Standard,
                control,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if this
                    .state
                    .panels
                    .delete_related
                    .as_ref()
                    .is_some_and(|state| !state.busy)
                {
                    this.state.panels.delete_related = None;
                    cx.notify();
                }
            }));
        let confirm = ui
            .button_in_state(
                "details-delete-confirm",
                Density::Standard,
                ButtonContent::Label(shell_formatter.text(Msg::TodayDetailsDeleteConfirm)),
                ButtonStyle::Danger,
                control,
            )
            .on_click(cx.listener(|this, _, _, cx| this.confirm_delete_related(cx)));
        Some(
            ui.dialog_smoke(ui.dialog(
                &shell_formatter.text(Msg::TodayDetailsDeleteTitle),
                content,
                [cancel, confirm],
            ))
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .into_any_element(),
        )
    }
}
