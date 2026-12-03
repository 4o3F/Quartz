mod chain_card;
mod chain_panel;
mod forms;
mod render;
#[cfg(test)]
mod tests;

use super::{AppShell, Page};
use crate::model::selfreg::chains::{
    self as chains, Effect, FocusAction, FocusWrite, PageConnection, ReservationMode, TaskMode,
    focus_available, object_id, reservation_activity,
};
use crate::{
    format::Msg,
    link::{Link, LoadDataError},
    model::policies::PoliciesPage,
};
pub(super) use forms::{Evaluation, Field, Form, PolicyForm};
use gpui_kit::{
    AppContext as _, Context, Entity, Task, Window,
    component::input::{InputEvent, InputState, TextareaState},
};
use quartz_protocol as wire;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Tab {
    #[default]
    Focus,
    Policies,
}
#[derive(Debug)]
pub(super) enum PolicyPanel {
    GroupCreate,
    Freeze(wire::selfreg::ProtocolObjectId),
    Extinguish(wire::selfreg::ProtocolObjectId),
    Settle(wire::selfreg::ProtocolObjectId),
}
#[derive(Debug, Default)]
pub(super) struct View {
    pub tab: Tab,
    #[cfg(feature = "preview")]
    pub preview: Option<crate::app::preview::FocusPreviewState>,
    #[cfg(feature = "preview")]
    pub preview_task_at: Option<i64>,
    #[cfg(feature = "preview")]
    pub policy_preview_state: Option<crate::app::preview::PolicyPreviewState>,
    pub settlement_extinguish: bool,
    pub pending_group_extinguish: Option<wire::selfreg::ProtocolObjectId>,
    pub group_name: String,
    pub group_name_input: Option<Entity<InputState>>,
    pub group_members: BTreeSet<wire::selfreg::ProtocolObjectId>,
    pub group_tolerance: u64,
    pub group_expanded: BTreeSet<wire::selfreg::ProtocolObjectId>,
    pub freeze_until: String,
    pub freeze_reason: String,
    pub freeze_until_input: Option<Entity<InputState>>,
    pub freeze_reason_input: Option<Entity<InputState>>,
    pub settlement_completed: BTreeSet<wire::selfreg::ProtocolObjectId>,
    pub settlement_results:
        BTreeMap<wire::selfreg::ProtocolObjectId, wire::selfreg::PolicyCheckResult>,
    pub rule_choices: Vec<(String, String, u32)>,
    pub rule_choices_open: bool,
    pub rule_choices_loading: bool,
    pub start_flyout: Option<wire::selfreg::ProtocolObjectId>,
    pub menu: Option<wire::selfreg::ProtocolObjectId>,
    pub policies: PoliciesPage,
    pub form: Option<Form>,
    pub inputs: BTreeMap<Field, Entity<InputState>>,
    pub marker: Option<Entity<TextareaState>>,
    pub goals: BTreeMap<wire::selfreg::ProtocolObjectId, Entity<InputState>>,
    pub counts: BTreeMap<wire::selfreg::ProtocolObjectId, Entity<InputState>>,
    pub open_review: Option<wire::selfreg::FocusSuspectRef>,
    pub panel: Option<PolicyPanel>,
    pub policy_preview: Option<Task<()>>,
    pub policy_expiry: Option<Task<()>>,
    pub parent: Option<wire::selfreg::ProtocolObjectId>,
    pub tree_selected: Option<wire::selfreg::ProtocolObjectId>,
    pub review_day: Option<wire::selfreg::SelfregLogicalDayView>,
    pub leave: Option<Page>,
    pub dirty: bool,
}
impl View {
    pub fn is_focus_preview(&self) -> bool {
        #[cfg(feature = "preview")]
        {
            self.preview.is_some()
        }
        #[cfg(not(feature = "preview"))]
        {
            false
        }
    }
    pub fn is_policy_preview(&self) -> bool {
        #[cfg(feature = "preview")]
        {
            self.policy_preview_state.is_some()
        }
        #[cfg(not(feature = "preview"))]
        {
            false
        }
    }
}
#[derive(Debug)]
pub(super) enum Write {
    Focus(FocusWrite),
    PolicyCreate(wire::selfreg::PolicyCreateRequest),
    PolicyUpdate(wire::selfreg::PolicyUpdateRequest),
    Strengthen(wire::selfreg::PolicyStrengthenRequest),
    GroupCreate(wire::selfreg::PolicyGroupCreateRequest),
    GroupRelightMember(wire::selfreg::PolicyGroupRelightMemberRequest),
    Freeze(wire::selfreg::PolicyFreezeRequest),
    Unfreeze(wire::selfreg::PolicyUnfreezeRequest),
    Light(wire::selfreg::PolicyLightRequest),
    Extinguish(wire::selfreg::PolicyExtinguishRequest),
    Settle(wire::selfreg::PolicySettleRequest),
}
impl Write {
    pub(super) async fn execute(
        self,
        link: &Link,
    ) -> Result<wire::selfreg::SelfregReceipt, LoadDataError> {
        match self {
            Self::Focus(write) => match write {
                FocusWrite::Save(r) => link.focus_save_chain(*r).await,
                FocusWrite::Start(r) => link.focus_start(r).await,
                FocusWrite::Reserve(r) => link.focus_reserve(r).await,
                FocusWrite::Immediate(r) => link.focus_immediate(r).await,
                FocusWrite::Complete(r) => link.focus_complete(r).await,
                FocusWrite::Abandon(r) => link.focus_abandon(r).await,
                FocusWrite::Report(r) => link.focus_report(r).await.map(|r| r.receipt),
            },
            Self::PolicyCreate(r) => link.policy_create(r).await,
            Self::PolicyUpdate(r) => link.policy_update(r).await,
            Self::GroupCreate(r) => link.policy_group_create(r).await,
            Self::GroupRelightMember(r) => link.policy_group_relight_member(r).await,
            Self::Strengthen(r) => link.policy_strengthen(r).await,
            Self::Freeze(r) => link.policy_freeze(r).await,
            Self::Unfreeze(r) => link.policy_unfreeze(r).await,
            Self::Light(r) => link.policy_light(r).await,
            Self::Extinguish(r) => link.policy_extinguish(r).await,
            Self::Settle(r) => link.policy_settle(r).await,
        }
    }
    fn created_object(&self) -> Option<wire::selfreg::ProtocolObjectId> {
        match self {
            Self::PolicyCreate(r) => Some(r.definition.id.clone()),
            Self::GroupCreate(r) => Some(r.object.clone()),
            _ => None,
        }
    }
}
impl<F> AppShell<F> {
    pub(super) fn nav_pages(&self) -> impl Iterator<Item = Page> + '_ {
        Page::NAV_ITEMS
            .into_iter()
            .filter(|page| *page != Page::SelfReg || self.selfreg_visible())
    }
    pub(super) fn selfreg_visible(&self) -> bool {
        self.settings_screen.selfreg_settings.enabled()
    }

    pub(super) fn selfreg_write_ready(&self) -> bool {
        self.selfreg_visible() && self.selfreg_screen.selfreg.write_ready()
    }
    fn sync_selfreg_instance(&mut self) -> bool {
        if !self.selfreg_screen.sync_selfreg_instance() {
            return false;
        }
        if matches!(
            self.side_panel,
            Some(
                super::side_panel::SidePanel::Adjudication
                    | super::side_panel::SidePanel::PolicySettle
            )
        ) {
            self.side_panel = None;
        }
        self.settings_screen.selfreg_settings.source_version =
            wire::selfreg::SelfregVersion::default();
        self.settings_screen.selfreg_settings.conflicted = false;
        true
    }
    pub(super) fn abandon_ready(&self) -> bool {
        self.selfreg_visible() && self.selfreg_screen.selfreg.abandon_ready()
    }
    pub(super) fn light_write(
        &self,
        object: wire::selfreg::ProtocolObjectId,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Option<Write> {
        if !self.selfreg_visible() {
            return None;
        }
        self.selfreg_screen.light_write(object, request_uuid)
    }
    pub(super) fn extinguish_write(
        &self,
        request_uuid: wire::selfreg::SelfregRequestUuid,
        now: i64,
    ) -> Option<Write> {
        if !self.selfreg_visible() {
            return None;
        }
        self.selfreg_screen.extinguish_write(request_uuid, now)
    }
}
impl AppShell {
    pub(super) fn open_selfreg_page(&mut self, cx: &mut Context<Self>) {
        if !self.selfreg_visible() {
            return;
        }
        let policy_after = self
            .selfreg_screen
            .selfreg_view
            .policies
            .history
            .as_ref()
            .and_then(|history| history.events.last())
            .map(|event| event.id);
        let effect = self.selfreg_screen.selfreg.open_page(
            self.selfreg_screen.selfreg_view.review_day.as_ref(),
            policy_after,
            if self.live.is_some() {
                PageConnection::Available
            } else {
                PageConnection::Unavailable
            },
        );
        self.run_focus_effect(effect, cx);
    }

    fn run_focus_effect(&mut self, effect: Effect, cx: &mut Context<Self>) {
        match effect {
            Effect::None => {}
            Effect::SendWrite(write) => self.run_selfreg_write(Write::Focus(write), cx),
            Effect::ReloadPage => {
                if self.page == Page::SelfReg {
                    self.open_selfreg_page(cx);
                }
            }
            Effect::ApplyPolicyPage(data) => self.selfreg_screen.apply_policy_page(data),
            Effect::LoadPage(load) => {
                let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result =
                        load_page(&link, load.day.clone(), load.after, load.policy_after).await;
                    let _ = this.update(cx, |this, cx| {
                        if !this.selfreg_visible() {
                            return;
                        }
                        let loaded = result.is_ok();
                        let Some(effect) =
                            this.selfreg_screen
                                .selfreg
                                .apply_page_loaded(&load, result, now())
                        else {
                            return;
                        };
                        this.run_focus_effect(effect, cx);
                        if loaded {
                            this.close_unavailable_settlement();
                        }
                        let effect = this.selfreg_screen.selfreg.finish_page_load();
                        this.run_focus_effect(effect, cx);
                        if this.page == Page::SelfReg
                            && this.selfreg_write_ready()
                            && this.selfreg_screen.selfreg.page_error.is_none()
                            && let Some(group) = this
                                .selfreg_screen
                                .selfreg_view
                                .pending_group_extinguish
                                .take()
                        {
                            this.preview_extinguish(group, cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
                cx.notify();
            }
        }
    }
    pub(super) fn on_selfreg_snapshot(&mut self, cx: &mut Context<Self>) {
        let instance_changed = self.sync_selfreg_instance();
        if !self.selfreg_visible() {
            self.selfreg_screen.selfreg.disable();
            self.selfreg_screen.selfreg_view = View::default();
            self.selfreg_screen.close_review_state();
            if matches!(
                self.side_panel,
                Some(
                    super::side_panel::SidePanel::SignalSourceCreate
                        | super::side_panel::SidePanel::SelfregForm
                        | super::side_panel::SidePanel::Adjudication
                        | super::side_panel::SidePanel::PolicySettle
                )
            ) {
                self.side_panel = None;
            }
            if self.page == Page::SelfReg {
                self.page = Page::Today;
            }
            return;
        }
        if instance_changed
            || (self.page == Page::Settings
                && self
                    .selfreg_screen
                    .selfreg
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| {
                        snapshot.version > self.settings_screen.selfreg_settings.source_version
                    }))
        {
            self.load_selfreg_data(cx);
        }
        self.selfreg_screen.finish_review_target();
        let effect = self.selfreg_screen.selfreg.refresh_snapshot(now());
        self.run_focus_effect(effect, cx);
    }
    pub(super) fn run_selfreg_write(&mut self, write: Write, cx: &mut Context<Self>) {
        if !self.selfreg_write_ready() {
            return;
        }
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        let chain_commit =
            matches!(&write, Write::Focus(write) if matches!(write, FocusWrite::Save(_)));
        let created = write.created_object();
        let policy_commit = matches!(write, Write::PolicyCreate(_) | Write::PolicyUpdate(_));
        let instance = self.selfreg_screen.selfreg.instance.clone();
        if !self.selfreg_screen.selfreg.begin_write() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = write.execute(&link).await;
            let _ = this.update(cx, |this, cx| {
                if !this
                    .selfreg_screen
                    .selfreg
                    .accept_write_completion(&instance)
                {
                    return;
                }
                if !this.selfreg_visible() {
                    return;
                }
                let effect = this.selfreg_screen.selfreg.finish_write(result);
                if matches!(effect, Effect::ReloadPage) {
                    if let Some(form) = &mut this.selfreg_screen.selfreg_view.form {
                        match form {
                            Form::Chain(form) => {
                                if created.as_ref() == Some(&form.id) {
                                    form.existing = true;
                                }
                                if created.as_ref() == Some(&form.reservation_id) {
                                    form.reservation_existing = true;
                                }
                            }
                            Form::Policy(form) => {
                                if created.as_ref() == Some(&form.id) {
                                    form.existing = true;
                                }
                            }
                        }
                    }
                    if (policy_commit || chain_commit)
                        && this.side_panel == Some(super::side_panel::SidePanel::SelfregForm)
                    {
                        this.side_panel = None;
                    }
                    if policy_commit {
                        this.selfreg_screen.selfreg_view.dirty = false;
                        this.selfreg_screen.selfreg_view.form = None;
                        this.selfreg_screen.selfreg_view.inputs.clear();
                        this.selfreg_screen.selfreg_view.marker = None;
                    }
                    if chain_commit {
                        this.selfreg_screen.selfreg_view.form = None;
                        this.selfreg_screen.selfreg_view.inputs.clear();
                        this.selfreg_screen.selfreg_view.dirty = false;
                    }
                    this.close_policy_panel();
                    this.open_selfreg_page(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn perform_focus(
        &mut self,
        object: &wire::selfreg::ProtocolObjectId,
        action: FocusAction,
        cx: &mut Context<Self>,
    ) {
        if !self.selfreg_visible() {
            return;
        }
        if let Some(id) = request_uuid() {
            let effect = self.selfreg_screen.selfreg.apply_focus(object, action, id);
            self.run_focus_effect(effect, cx);
        }
    }
    pub(super) fn edit_chain(
        &mut self,
        object: Option<&wire::selfreg::ProtocolObjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selfreg_screen.selfreg.busy || !self.selfreg_visible() {
            return;
        }
        let Some(reservation_id) = object_uuid() else {
            return;
        };
        let Some(form) = self.selfreg_screen.selfreg.chain_form(
            object,
            reservation_id,
            if object.is_none() {
                object_uuid()
            } else {
                None
            },
        ) else {
            return;
        };
        self.show_selfreg_form(Form::Chain(Box::new(form)), window, cx);
    }
    pub(super) fn show_selfreg_form(
        &mut self,
        form: Form,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.open_side_panel(super::side_panel::SidePanel::SelfregForm, cx) {
            return;
        }
        self.selfreg_screen.selfreg_view.inputs.clear();
        self.selfreg_screen.selfreg_view.marker = None;
        {
            let textarea_field = if matches!(form, Form::Chain(_)) {
                Field::Marker
            } else {
                Field::Description
            };
            let input = cx.new(|cx| TextareaState::new(window, cx));
            input.update(cx, |input, cx| {
                input.set_value(form.field(textarea_field).to_owned(), window, cx)
            });
            cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(form) = &mut this.selfreg_screen.selfreg_view.form
                {
                    form.set_field(textarea_field, input.read(cx).value().to_string());
                    this.selfreg_screen.selfreg_view.dirty = true;
                    this.selfreg_screen.selfreg.validation = None;
                    cx.notify();
                }
            })
            .detach();
            self.selfreg_screen.selfreg_view.marker = Some(input);
        }
        self.selfreg_screen.selfreg.validation = None;
        self.selfreg_screen.selfreg_view.dirty = false;
        let fields = match &form {
            Form::Chain(_) => vec![
                Field::Name,
                Field::Marker,
                Field::Duration,
                Field::UnitType,
                Field::Arities,
                Field::StageOne,
                Field::StageTwo,
                Field::PerCount,
            ],
            Form::Policy(_) => vec![
                Field::Name,
                Field::Description,
                Field::RuleName,
                Field::RuleVersion,
                Field::StrengthDescription,
            ],
        };
        for field in fields {
            let input = cx.new(|cx| InputState::new(window, cx));
            input.update(cx, |input, cx| {
                input.set_value(form.field(field).to_owned(), window, cx)
            });
            cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Some(form) = &mut this.selfreg_screen.selfreg_view.form {
                        form.set_field(field, input.read(cx).value().to_string());
                        this.selfreg_screen.selfreg_view.dirty = true;
                        this.selfreg_screen.selfreg.validation = None;
                    }
                    cx.notify();
                }
            })
            .detach();
            self.selfreg_screen.selfreg_view.inputs.insert(field, input);
        }
        self.selfreg_screen.selfreg_view.form = Some(form);
        cx.notify();
    }
    pub(super) fn save_chain_form(&mut self, cx: &mut Context<Self>) {
        let Some(Form::Chain(form)) = &self.selfreg_screen.selfreg_view.form else {
            return;
        };
        let Some(uuid) = request_uuid() else {
            return;
        };
        let effect = self.selfreg_screen.selfreg.save_chain(form, uuid);
        self.run_focus_effect(effect, cx);
        cx.notify();
    }
    pub(super) fn sync_selfreg_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::SelfReg || !self.selfreg_visible() {
            return;
        }
        for state in &self.selfreg_screen.selfreg.chains {
            let id = object_id(state).clone();
            if !self.selfreg_screen.selfreg_view.goals.contains_key(&id) {
                let input = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(self.formatter.text(Msg::SelfregGoal))
                });
                let object = id.clone();
                cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.selfreg_screen
                            .selfreg
                            .goal_values
                            .insert(object.clone(), input.read(cx).value().to_string());
                    }
                })
                .detach();
                self.selfreg_screen
                    .selfreg_view
                    .goals
                    .insert(id.clone(), input);
            }
            if let wire::selfreg::FocusDefinitionView::Reservation { definition } =
                &state.definition
                && definition.per_count_ms.is_some()
                && !self.selfreg_screen.selfreg_view.counts.contains_key(&id)
            {
                let input = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(self.formatter.text(Msg::SelfregCount))
                });
                input.update(cx, |state, cx| state.set_value("1", window, cx));
                let object = id.clone();
                self.selfreg_screen
                    .selfreg
                    .count_values
                    .insert(id.clone(), "1".into());
                cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.selfreg_screen
                            .selfreg
                            .count_values
                            .insert(object.clone(), input.read(cx).value().to_string());
                        cx.notify();
                    }
                })
                .detach();
                self.selfreg_screen.selfreg_view.counts.insert(id, input);
            }
        }
    }
}
pub(super) fn now() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}
pub(super) fn request_uuid() -> Option<wire::selfreg::SelfregRequestUuid> {
    wire::Uuid::new_v4()
        .ok()
        .map(wire::selfreg::SelfregRequestUuid)
}
pub(super) fn object_uuid() -> Option<wire::selfreg::ProtocolObjectId> {
    request_uuid().map(|id| wire::selfreg::ProtocolObjectId(id.0))
}
pub(super) fn day(
    value: &wire::selfreg::SelfregLogicalDayView,
) -> wire::selfreg::SelfregLogicalDay {
    wire::selfreg::SelfregLogicalDay {
        date: value.date,
        start_utc_ms: value.start_utc_ms,
        end_utc_ms: value.end_utc_ms,
    }
}
async fn load_page(
    link: &Link,
    day_value: wire::selfreg::SelfregLogicalDayView,
    after: Option<wire::selfreg::SelfregEventId>,
    policy_after: Option<wire::selfreg::SelfregEventId>,
) -> Result<wire::selfreg::SelfregPageResponse, LoadDataError> {
    let mut page = link
        .selfreg_page(wire::selfreg::SelfregPageRequest {
            logical_day: day(&day_value),
            after,
            policy_after,
        })
        .await?;
    while let Some(after) = page.history.next.take() {
        let next = link
            .focus_history(wire::selfreg::FocusHistoryRequest {
                object: None,
                after: Some(after),
                limit: None,
            })
            .await?;
        chains::append_history_page(&mut page.history, next);
    }
    while let Some(after) = page.policy_history.next.take() {
        let next = link
            .policy_history(wire::selfreg::PolicyHistoryRequest {
                object: None,
                after: Some(after),
                limit: None,
            })
            .await?;
        chains::append_history_page(&mut page.policy_history, next);
    }
    Ok(page)
}
