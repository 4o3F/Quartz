//! Policy tree rendering and the state of its dialogs and preview tasks.

mod form;
mod group;
mod group_detail;
mod panel;
mod protection;
mod render;

use super::{
    SelfRegScreen,
    view::{Form, View},
};
use crate::{
    app::{shell::shell_context::PageContext, widgets::Widgets},
    format::{Arg, Msg},
    model::selfreg::{
        chains::SelfRegPage,
        policies::{PolicyForm, PolicyPanel},
    },
};
use gpui_kit::{
    Context, Entity, FocusHandle, Task,
    component::input::{InputState, TextareaState},
};
use quartz_schema as wire;
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub(super) struct PolicyActions {
    policy_cards: BTreeMap<wire::selfreg::ProtocolObjectId, super::view::PolicyCard>,
    suggestion_caption: Option<Msg>,
    group_name_input: Option<Entity<InputState>>,
    freeze_until_input: Option<Entity<InputState>>,
    freeze_reason_input: Option<Entity<InputState>>,
    policy_preview: Option<Task<()>>,
    policy_expiry: Option<Task<()>>,
}

#[derive(Debug)]
pub(super) struct PolicyTreeView<'a> {
    context: &'a PageContext,
    selfreg: &'a SelfRegPage,
    state: &'a PolicyActions,
    form: &'a Option<Form>,
    inputs: &'a BTreeMap<super::view::Field, Entity<InputState>>,
    marker: &'a Option<Entity<TextareaState>>,
    menu: &'a Option<wire::selfreg::ProtocolObjectId>,
    panel_focus: &'a FocusHandle,
    time_pattern: Option<&'a str>,
    time_labels: &'a BTreeMap<i64, String>,
}

impl PolicyActions {
    pub(super) fn view<'a>(
        &'a self,
        model: &'a SelfRegPage,
        context: &'a PageContext,
        form: &'a View,
        panel_focus: &'a FocusHandle,
    ) -> PolicyTreeView<'a> {
        PolicyTreeView {
            context,
            selfreg: model,
            state: self,
            form: form.forms.form(),
            inputs: form.forms.inputs(),
            marker: form.forms.marker(),
            menu: &form.menu,
            panel_focus,
            time_pattern: form.time_pattern.as_deref(),
            time_labels: &form.time_labels,
        }
    }
    pub(super) fn cancel_preview(&mut self) {
        self.policy_preview = None;
        self.policy_expiry = None;
    }
    #[cfg(feature = "preview")]
    pub(super) fn set_policy_cards(
        &mut self,
        value: BTreeMap<wire::selfreg::ProtocolObjectId, super::view::PolicyCard>,
    ) {
        self.policy_cards = value;
    }
    #[cfg(feature = "preview")]
    pub(super) fn set_suggestion_caption(&mut self, value: Option<Msg>) {
        self.suggestion_caption = value;
    }
    #[cfg(feature = "preview")]
    pub(super) fn group_name_input(&self) -> &Option<Entity<InputState>> {
        &self.group_name_input
    }
    pub(super) fn set_group_name_input(&mut self, value: Option<Entity<InputState>>) {
        self.group_name_input = value;
    }
    pub(super) fn set_freeze_until_input(&mut self, value: Option<Entity<InputState>>) {
        self.freeze_until_input = value;
    }
    pub(super) fn set_freeze_reason_input(&mut self, value: Option<Entity<InputState>>) {
        self.freeze_reason_input = value;
    }
    pub(super) fn set_policy_preview(&mut self, value: Option<Task<()>>) {
        self.policy_preview = value;
    }
    pub(super) fn set_policy_expiry(&mut self, value: Option<Task<()>>) {
        self.policy_expiry = value;
    }
    #[cfg(feature = "preview")]
    pub(super) fn insert_card(
        &mut self,
        id: wire::selfreg::ProtocolObjectId,
        card: super::view::PolicyCard,
    ) {
        self.policy_cards.insert(id, card);
    }
}

impl PolicyTreeView<'_> {
    fn selfreg_visible(&self, cx: &gpui_kit::App) -> bool {
        self.context.env.read(cx).enabled == Some(true)
    }
    fn selfreg_write_ready(&self, cx: &gpui_kit::App) -> bool {
        self.selfreg_visible(cx) && self.selfreg.write_ready()
    }
    fn selfreg_button(
        &self,
        ui: &Widgets<'_>,
        id: impl Into<gpui_kit::ElementId>,
        label: Msg,
        cx: &gpui_kit::App,
    ) -> crate::app::widgets::Button {
        super::view::page_button(
            ui,
            id,
            label,
            self.context.env.read(cx).formatter,
            self.selfreg.busy() || !self.selfreg_visible(cx),
        )
    }
    fn deadline_time(&self, at: i64, cx: &gpui_kit::App) -> String {
        let shell_formatter = self.context.env.read(cx).formatter;
        let shell_hour_cycle = self.context.env.read(cx).hour_cycle;
        super::view::format_deadline_time(
            at,
            self.time_labels,
            self.time_pattern,
            shell_formatter,
            shell_hour_cycle,
        )
    }
}

pub(in crate::app::shell) fn result_msg(result: wire::selfreg::PolicyCheckResult) -> Msg {
    match result {
        wire::selfreg::PolicyCheckResult::Satisfied => Msg::SelfregSatisfied,
        wire::selfreg::PolicyCheckResult::Unsatisfied => Msg::SelfregUnsatisfied,
        wire::selfreg::PolicyCheckResult::Unknown => Msg::SelfregUnknown,
    }
}
fn kind_msg(kind: wire::selfreg::PolicyKind) -> Msg {
    match kind {
        wire::selfreg::PolicyKind::Passive => Msg::SelfregPassive,
        wire::selfreg::PolicyKind::SemiPassive => Msg::SelfregSemiPassive,
        wire::selfreg::PolicyKind::Active => Msg::SelfregActive,
    }
}
fn evaluation_msg(mode: &wire::selfreg::PolicyEvaluationModeView) -> Msg {
    match mode {
        wire::selfreg::PolicyEvaluationModeView::Manual => Msg::SelfregManual,
        wire::selfreg::PolicyEvaluationModeView::Automatic { .. } => Msg::SelfregAutomatic,
        wire::selfreg::PolicyEvaluationModeView::AutomaticSuggestion { .. } => {
            Msg::SelfregAutomaticSuggestion
        }
    }
}
