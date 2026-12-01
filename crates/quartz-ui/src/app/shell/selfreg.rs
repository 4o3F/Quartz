mod chain_card;
mod chain_panel;
mod forms;
mod render;
#[cfg(test)]
mod tests;

use super::{AppShell, Page};
use crate::{
    format::Msg,
    link::{Link, LoadDataError, RequestCoreError},
    model::policies::PoliciesPage,
};
pub(super) use forms::{ChainForm, Evaluation, Field, Form, PolicyForm, ReservationMode, TaskMode};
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FocusAction {
    Start,
    Reserve,
    Immediate,
    Complete,
    Abandon,
    Report,
}
#[derive(Debug)]
pub(super) enum PolicyPanel {
    GroupCreate,
    Freeze(wire::ProtocolObjectId),
    Extinguish(wire::ProtocolObjectId),
    Settle(wire::ProtocolObjectId),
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
    pub pending_group_extinguish: Option<wire::ProtocolObjectId>,
    pub group_name: String,
    pub group_name_input: Option<Entity<InputState>>,
    pub group_members: BTreeSet<wire::ProtocolObjectId>,
    pub group_tolerance: u64,
    pub group_expanded: BTreeSet<wire::ProtocolObjectId>,
    pub freeze_until: String,
    pub freeze_reason: String,
    pub freeze_until_input: Option<Entity<InputState>>,
    pub freeze_reason_input: Option<Entity<InputState>>,
    pub settlement_completed: BTreeSet<wire::ProtocolObjectId>,
    pub settlement_results: BTreeMap<wire::ProtocolObjectId, wire::PolicyCheckResult>,
    pub rule_choices: Vec<(String, String, u32)>,
    pub rule_choices_open: bool,
    pub rule_choices_loading: bool,
    pub start_flyout: Option<wire::ProtocolObjectId>,
    pub menu: Option<wire::ProtocolObjectId>,
    pub policies: PoliciesPage,
    pub busy: bool,
    pub loading: bool,
    pub error: Option<LoadDataError>,
    pub validation: Option<Msg>,
    pub form: Option<Form>,
    pub inputs: BTreeMap<Field, Entity<InputState>>,
    pub marker: Option<Entity<TextareaState>>,
    pub goals: BTreeMap<wire::ProtocolObjectId, Entity<InputState>>,
    pub goal_values: BTreeMap<wire::ProtocolObjectId, String>,
    pub counts: BTreeMap<wire::ProtocolObjectId, Entity<InputState>>,
    pub count_values: BTreeMap<wire::ProtocolObjectId, String>,
    pub open_review: Option<wire::FocusSuspectRef>,
    pub panel: Option<PolicyPanel>,
    pub policy_preview: Option<Task<()>>,
    pub policy_expiry: Option<Task<()>>,
    pub parent: Option<wire::ProtocolObjectId>,
    pub tree_selected: Option<wire::ProtocolObjectId>,
    pub review_day: Option<wire::SelfregLogicalDayView>,
    pub display_at: i64,
    pub loaded_version: Option<wire::SelfregVersion>,
    pub instance: Option<wire::InstanceId>,
    pub generation: u64,
    pub reload_pending: bool,
    pub leave: Option<Page>,
    pub dirty: bool,
    pub save_together: bool,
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
    Create(wire::FocusCreateRequest),
    Archive(wire::FocusArchiveRequest),
    Update(wire::FocusUpdateRequest),
    Start(wire::FocusStartRequest),
    Reserve(wire::FocusReserveRequest),
    Immediate(wire::FocusImmediateRequest),
    Complete(wire::FocusCompleteRequest),
    Abandon(wire::FocusAbandonRequest),
    Report(wire::FocusReportRequest),
    PolicyCreate(wire::PolicyCreateRequest),
    PolicyUpdate(wire::PolicyUpdateRequest),
    Strengthen(wire::PolicyStrengthenRequest),
    GroupCreate(wire::PolicyGroupCreateRequest),
    GroupRelightMember(wire::PolicyGroupRelightMemberRequest),
    Freeze(wire::PolicyFreezeRequest),
    Unfreeze(wire::PolicyUnfreezeRequest),
    Light(wire::PolicyLightRequest),
    Extinguish(wire::PolicyExtinguishRequest),
    Settle(wire::PolicySettleRequest),
}
impl Write {
    pub(super) async fn execute(self, link: &Link) -> Result<wire::SelfregReceipt, LoadDataError> {
        match self {
            Self::Create(r) => link.focus_create(r).await,
            Self::Archive(r) => link.focus_archive(r).await,
            Self::Update(r) => link.focus_update(r).await,
            Self::Start(r) => link.focus_start(r).await,
            Self::Reserve(r) => link.focus_reserve(r).await,
            Self::Immediate(r) => link.focus_immediate(r).await,
            Self::Complete(r) => link.focus_complete(r).await,
            Self::Abandon(r) => link.focus_abandon(r).await,
            Self::Report(r) => link.focus_report(r).await.map(|r| r.receipt),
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
    fn created_object(&self) -> Option<wire::ProtocolObjectId> {
        match self {
            Self::Create(r) => Some(match &r.definition {
                wire::FocusDefinition::Chain { definition } => definition.id.clone(),
                wire::FocusDefinition::Reservation { definition } => definition.id.clone(),
            }),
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
        self.selfreg_settings.enabled()
    }
    pub(super) fn selfreg_write_ready(&self) -> bool {
        self.selfreg_visible()
            && !self.selfreg_view.busy
            && !self.selfreg_view.loading
            && self
                .selfreg
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| self.selfreg_view.loaded_version == Some(snapshot.version))
    }
    fn sync_selfreg_instance(&mut self) -> bool {
        let Some(snapshot) = &self.selfreg.snapshot else {
            return false;
        };
        let Some(previous) = &self.selfreg_view.instance else {
            self.selfreg_view.instance = Some(snapshot.instance_id.clone());
            return false;
        };
        if previous == &snapshot.instance_id {
            return false;
        }
        self.selfreg_view.instance = Some(snapshot.instance_id.clone());
        self.selfreg_view.policies = PoliciesPage::default();
        self.selfreg_view.pending_group_extinguish = None;
        self.selfreg_view.loaded_version = None;
        self.selfreg_view.loading = false;
        self.selfreg_view.busy = false;
        self.selfreg_view.reload_pending = false;
        self.selfreg_view.generation = self.selfreg_view.generation.wrapping_add(1);
        self.close_policy_panel();
        self.selfreg_view.open_review = None;
        self.close_review_state();
        self.adjudication.intent = None;
        self.selfreg.conflicted = false;
        self.selfreg_settings.source_version = wire::SelfregVersion::default();
        self.selfreg_settings.conflicted = false;
        true
    }
    pub(super) fn close_policy_panel(&mut self) {
        self.selfreg_view.panel = None;
        self.selfreg_view.settlement_extinguish = false;
        self.selfreg_view.policy_expiry = None;
        if self.selfreg_view.policy_preview.take().is_some() {
            self.selfreg_view.busy = false;
        }
    }
    pub(super) fn select_selfreg_tab(&mut self, tab: Tab) {
        self.selfreg_view.tab = tab;
    }
    pub(super) fn selfreg_tree_key(&mut self, key: &str) -> bool {
        if self.selfreg_view.busy {
            return false;
        }
        if key == "escape" && self.selfreg_view.panel.is_some() {
            self.close_policy_panel();
            return true;
        }
        if self.selfreg_view.tab != Tab::Policies
            || self.selfreg_view.form.is_some()
            || self.selfreg_view.panel.is_some()
        {
            return false;
        }
        let rows = &self.selfreg_view.policies.rows;
        match key {
            "up" | "down" if !rows.is_empty() => {
                let current = rows.iter().position(|r| {
                    Some(&r.policy.definition.id) == self.selfreg_view.tree_selected.as_ref()
                });
                let next = match (current, key) {
                    (Some(index), "up") => index.checked_sub(1).unwrap_or(rows.len() - 1),
                    (Some(index), _) => index
                        .checked_add(1)
                        .filter(|n| *n < rows.len())
                        .unwrap_or(0),
                    (None, _) => 0,
                };
                self.selfreg_view.tree_selected =
                    rows.get(next).map(|r| r.policy.definition.id.clone());
                true
            }
            "enter" => {
                if let Some(object) = self.selfreg_view.tree_selected.clone() {
                    self.close_policy_panel();
                    self.selfreg_view.panel = Some(PolicyPanel::Settle(object));
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
    pub(super) fn focus_write(
        &self,
        object: &wire::ProtocolObjectId,
        action: FocusAction,
        request_uuid: wire::SelfregRequestUuid,
    ) -> Option<Write> {
        if !self.selfreg_write_ready() {
            return None;
        }
        let expected_version = self.selfreg.snapshot.as_ref()?.version;
        let state = self
            .selfreg
            .chains
            .iter()
            .find(|s| object_id(s) == object && !s.archived)?;
        if !focus_available(state, action, self.selfreg_view.display_at) {
            return None;
        }
        match action {
            FocusAction::Start => {
                if !matches!(state.definition, wire::FocusDefinitionView::Chain { .. })
                    || matches!(
                        state.phase,
                        wire::FocusPhase::Running { .. }
                            | wire::FocusPhase::AwaitingJudgment {
                                active: wire::FocusActivity::Task { .. }
                            }
                    )
                {
                    return None;
                }
                Some(Write::Start(wire::FocusStartRequest {
                    request_uuid,
                    expected_version,
                    object: object.clone(),
                    goal: self
                        .selfreg_view
                        .goal_values
                        .get(object)
                        .filter(|s| !s.trim().is_empty())
                        .cloned(),
                    unit_type: None,
                    history_choice: None,
                }))
            }
            FocusAction::Reserve => {
                if !matches!(
                    state.definition,
                    wire::FocusDefinitionView::Reservation { .. }
                ) || state.phase != wire::FocusPhase::Ready
                {
                    return None;
                }
                let count = match self
                    .selfreg_view
                    .count_values
                    .get(object)
                    .filter(|s| !s.trim().is_empty())
                {
                    Some(value) => Some(value.parse().ok()?),
                    None => None,
                };
                Some(Write::Reserve(wire::FocusReserveRequest {
                    request_uuid,
                    expected_version,
                    object: object.clone(),
                    count,
                    stage: None,
                }))
            }
            FocusAction::Immediate => {
                let reservation = reservation_activity(&state.phase)?;
                Some(Write::Immediate(wire::FocusImmediateRequest {
                    request_uuid,
                    expected_version,
                    object: object.clone(),
                    generation: state.generation,
                    stage: reservation.stage,
                }))
            }
            FocusAction::Complete | FocusAction::Abandon | FocusAction::Report => {
                let target = activity(state)?;
                if matches!(action, FocusAction::Complete | FocusAction::Abandon)
                    && !matches!(target, wire::FocusActivityRef::Task { .. })
                {
                    return None;
                }
                match action {
                    FocusAction::Complete => Some(Write::Complete(wire::FocusCompleteRequest {
                        request_uuid,
                        expected_version,
                        target,
                    })),
                    FocusAction::Abandon => Some(Write::Abandon(wire::FocusAbandonRequest {
                        request_uuid,
                        expected_version,
                        target,
                    })),
                    FocusAction::Report => Some(Write::Report(wire::FocusReportRequest {
                        request_uuid,
                        expected_version,
                        target,
                        explanation: None,
                        evidence: None,
                    })),
                    _ => None,
                }
            }
        }
    }
    pub(super) fn review_intent(&mut self, target: wire::FocusSuspectRefView) {
        self.adjudication.intent = None;
        self.selfreg_view.open_review = Some(wire::FocusSuspectRef {
            object: target.object,
            generation: target.generation,
            event_id: target.event_id,
        });
    }
    pub(super) fn light_write(
        &self,
        object: wire::ProtocolObjectId,
        request_uuid: wire::SelfregRequestUuid,
    ) -> Option<Write> {
        if !self.selfreg_write_ready() || !self.selfreg_view.policies.can_light() {
            return None;
        }
        if self.selfreg.snapshot.as_ref()?.version != self.selfreg_view.policies.version {
            return None;
        }
        let state = self
            .selfreg_view
            .policies
            .library
            .iter()
            .find(|p| p.definition.id == object && !p.archived && !p.lit)?;
        Some(Write::Light(wire::PolicyLightRequest {
            request_uuid,
            expected_version: self.selfreg_view.policies.version,
            object: state.definition.id.clone(),
            parent: self.selfreg_view.parent.clone(),
            explanation: None,
        }))
    }
    pub(super) fn extinguish_write(
        &self,
        request_uuid: wire::SelfregRequestUuid,
        now: i64,
    ) -> Option<Write> {
        if !self.selfreg_write_ready() {
            return None;
        }
        if self.selfreg.snapshot.as_ref()?.version != self.selfreg_view.policies.version {
            return None;
        }
        let PolicyPanel::Extinguish(object) = self.selfreg_view.panel.as_ref()? else {
            return None;
        };
        self.selfreg_view
            .policies
            .extinguish_request(request_uuid, object, now)
            .map(|request| {
                if self.selfreg_view.settlement_extinguish
                    && let Some(day) = &self.selfreg_view.review_day
                {
                    Write::Settle(wire::PolicySettleRequest {
                        request_uuid: request.request_uuid,
                        expected_version: request.expected_version,
                        object: request.object,
                        logical_day: crate::app::shell::selfreg::day(day),
                        result: wire::PolicyCheckResult::Unsatisfied,
                        confirmation: request.confirmation,
                        history_choice: None,
                        timing: if self
                            .selfreg
                            .snapshot
                            .as_ref()
                            .is_some_and(|snapshot| snapshot.logical_day.date == day.date)
                        {
                            wire::PolicySettlementTiming::ManualEarly
                        } else {
                            wire::PolicySettlementTiming::CompletedDay
                        },
                        unmet_action: wire::PolicyUnmetAction::Extinguish,
                        preview_token: Some(request.preview_token),
                    })
                } else {
                    Write::Extinguish(request)
                }
            })
    }
}
impl AppShell {
    pub(super) fn open_selfreg_page(&mut self, cx: &mut Context<Self>) {
        if !self.selfreg_visible() {
            return;
        }
        if self.selfreg_view.loading {
            self.selfreg_view.reload_pending = true;
            return;
        }
        let Some(snapshot) = &self.selfreg.snapshot else {
            return;
        };
        let after = self
            .selfreg
            .history
            .as_ref()
            .and_then(|h| h.events.last())
            .map(|e| e.id);
        let policy_after = self
            .selfreg_view
            .policies
            .history
            .as_ref()
            .and_then(|history| history.events.last())
            .map(|event| event.id);
        let day = self
            .selfreg_view
            .review_day
            .clone()
            .unwrap_or_else(|| snapshot.logical_day.clone());
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        self.selfreg_view.generation = self.selfreg_view.generation.wrapping_add(1);
        let generation = self.selfreg_view.generation;
        self.selfreg_view.loading = true;
        self.selfreg_view.error = None;
        cx.spawn(async move |this, cx| {
            let result = load_page(&link, day, after, policy_after).await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.selfreg_view.generation || !this.selfreg_visible() {
                    return;
                }
                this.selfreg_view.loading = false;
                match result {
                    Ok(data) => {
                        if this
                            .selfreg
                            .snapshot
                            .as_ref()
                            .is_some_and(|s| s.version > data.chains.version)
                        {
                            this.selfreg_view.reload_pending = true;
                        } else {
                            this.selfreg_view.loaded_version = Some(data.chains.version);
                            this.selfreg.apply_chains(data.chains);
                            if after.is_some()
                                && let Some(history) = &mut this.selfreg.history
                            {
                                history.events.extend(data.history.events);
                                history.version = data.history.version;
                                history.history_complete &= data.history.history_complete;
                            } else {
                                this.selfreg.history = Some(data.history);
                            }
                            if policy_after.is_some()
                                && let Some(history) = &mut this.selfreg_view.policies.history
                            {
                                history.events.extend(data.policy_history.events);
                                history.version = data.policy_history.version;
                                history.history_complete &= data.policy_history.history_complete;
                            } else {
                                this.selfreg_view.policies.history = Some(data.policy_history);
                            }
                            this.selfreg.review = Some(data.review);
                            this.finish_review_target();
                            this.selfreg_view.policies.apply_tree(data.tree);
                            this.selfreg_view.policies.apply_library(data.library);
                            this.selfreg_view.display_at = now();
                            this.selfreg_view.review_day = Some(data.day);
                        }
                    }
                    Err(error) => this.selfreg_view.error = Some(error),
                }
                if this.selfreg_view.reload_pending {
                    this.selfreg_view.reload_pending = false;
                    if this.page == Page::SelfReg {
                        this.open_selfreg_page(cx);
                    }
                }
                if this.page == Page::SelfReg
                    && this.selfreg_write_ready()
                    && this.selfreg_view.error.is_none()
                    && let Some(group) = this.selfreg_view.pending_group_extinguish.take()
                {
                    this.preview_extinguish(group, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn on_selfreg_snapshot(&mut self, cx: &mut Context<Self>) {
        let instance_changed = self.sync_selfreg_instance();
        if !self.selfreg_visible() {
            self.selfreg.conflicted = false;
            self.selfreg_view = View {
                instance: self.selfreg_view.instance.take(),
                ..View::default()
            };
            self.close_review_state();
            if self.page == Page::SelfReg {
                self.page = Page::Today;
            }
            return;
        }
        if instance_changed
            || (self.page == Page::Settings
                && self.selfreg.snapshot.as_ref().is_some_and(|snapshot| {
                    snapshot.version > self.selfreg_settings.source_version
                }))
        {
            self.load_selfreg_data(cx);
        }
        self.finish_review_target();
        self.selfreg_view.display_at = now();
        if self.page == Page::SelfReg
            && self
                .selfreg
                .snapshot
                .as_ref()
                .is_some_and(|s| Some(s.version) != self.selfreg_view.loaded_version)
        {
            self.open_selfreg_page(cx);
        }
    }
    pub(super) fn run_selfreg_write(&mut self, write: Write, cx: &mut Context<Self>) {
        if !self.selfreg_write_ready() {
            return;
        }
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        let created = write.created_object();
        let committed = match &write {
            Write::Create(r) => Some(r.definition.clone()),
            Write::Update(r) => Some(r.definition.clone()),
            _ => None,
        };
        let archived = match &write {
            Write::Archive(r) => Some(r.object.clone()),
            _ => None,
        };
        let definition_commit = committed.is_some() || archived.is_some();
        let policy_commit = matches!(write, Write::PolicyCreate(_) | Write::PolicyUpdate(_));
        let instance = self.selfreg_view.instance.clone();
        self.selfreg_view.busy = true;
        self.selfreg.conflicted = false;
        self.selfreg_view.error = None;
        self.selfreg_view.validation = None;
        cx.spawn(async move |this, cx| {
            let result = write.execute(&link).await;
            let _ = this.update(cx, |this, cx| {
                if this.selfreg_view.instance != instance {
                    return;
                }
                this.selfreg_view.busy = false;
                if !this.selfreg_visible() {
                    return;
                }
                match result {
                    Ok(receipt) => {
                        if let Some(snapshot) = &mut this.selfreg.snapshot {
                            snapshot.version = snapshot.version.max(receipt.state_version);
                        }
                        if let Some(form) = &mut this.selfreg_view.form {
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
                        if definition_commit
                            && let Some(Form::Chain(form)) = &mut this.selfreg_view.form
                        {
                            if let Some(definition) = committed {
                                match definition {
                                    wire::FocusDefinition::Chain { definition } => {
                                        form.original = Some(definition)
                                    }
                                    wire::FocusDefinition::Reservation { definition } => {
                                        form.reservation_original = Some(definition)
                                    }
                                }
                            }
                            if archived.as_ref() == Some(&form.reservation_id) {
                                form.reservation_existing = false;
                                form.reservation_original = None;
                            }
                            this.selfreg_view.dirty = form.dirty();
                        } else if policy_commit {
                            this.selfreg_view.dirty = false;
                            this.selfreg_view.form = None;
                            this.selfreg_view.inputs.clear();
                            this.selfreg_view.marker = None;
                        }
                        if this.selfreg_view.save_together {
                            let reservation_pending = matches!(&this.selfreg_view.form, Some(Form::Chain(form)) if (form.reservation == ReservationMode::None && form.reservation_existing) || (form.reservation != ReservationMode::None && form.reservation_definition().ok().as_ref() != form.reservation_original.as_ref()));
                            if reservation_pending {
                                this.selfreg_view.loaded_version = this.selfreg.snapshot.as_ref().map(|s| s.version);
                                this.save_chain_form(DefinitionPart::Reservation, cx);
                                cx.notify();
                                return;
                            } else {
                                this.selfreg_view.save_together = false;
                                this.selfreg_view.form = None;
                                this.selfreg_view.inputs.clear();
                                this.selfreg_view.dirty = false;
                            }
                        }
                        this.close_policy_panel();
                        this.open_selfreg_page(cx);
                    }
                    Err(error) => this.selfreg_view.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn perform_focus(
        &mut self,
        object: &wire::ProtocolObjectId,
        action: FocusAction,
        cx: &mut Context<Self>,
    ) {
        if let Some(write) = request_uuid().and_then(|id| self.focus_write(object, action, id)) {
            self.run_selfreg_write(write, cx);
        }
    }
    pub(super) fn edit_chain(
        &mut self,
        object: Option<&wire::ProtocolObjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selfreg_view.busy || !self.selfreg_visible() {
            return;
        }
        let Some(reservation_id) = object_uuid() else {
            return;
        };
        let form = if let Some(id) = object {
            let Some(state) = self.selfreg.chains.iter().find(|s| object_id(s) == id) else {
                return;
            };
            let wire::FocusDefinitionView::Chain { definition } = &state.definition else {
                return;
            };
            let Ok(definition) = decode(definition) else {
                return;
            };
            let reservation = self
                .selfreg
                .chains
                .iter()
                .find_map(|s| match &s.definition {
                    wire::FocusDefinitionView::Reservation { definition }
                        if definition.target_chain == *id && !s.archived =>
                    {
                        decode(definition).ok()
                    }
                    _ => None,
                });
            ChainForm::edit(definition, reservation, reservation_id)
        } else {
            let Some(id) = object_uuid() else {
                return;
            };
            ChainForm::new(id, reservation_id)
        };
        self.show_selfreg_form(Form::Chain(Box::new(form)), window, cx);
    }
    pub(super) fn show_selfreg_form(
        &mut self,
        form: Form,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selfreg_view.inputs.clear();
        self.selfreg_view.save_together = false;
        self.selfreg_view.marker = None;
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
                    && let Some(form) = &mut this.selfreg_view.form
                {
                    form.set_field(textarea_field, input.read(cx).value().to_string());
                    this.selfreg_view.dirty = true;
                    this.selfreg_view.validation = None;
                    cx.notify();
                }
            })
            .detach();
            self.selfreg_view.marker = Some(input);
        }
        self.selfreg_view.validation = None;
        self.selfreg_view.dirty = false;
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
                    if let Some(form) = &mut this.selfreg_view.form {
                        form.set_field(field, input.read(cx).value().to_string());
                        this.selfreg_view.dirty = true;
                        this.selfreg_view.validation = None;
                    }
                    cx.notify();
                }
            })
            .detach();
            self.selfreg_view.inputs.insert(field, input);
        }
        self.selfreg_view.form = Some(form);
        cx.notify();
    }
    pub(super) fn save_chain_form(&mut self, part: DefinitionPart, cx: &mut Context<Self>) {
        let Some(Form::Chain(form)) = &self.selfreg_view.form else {
            return;
        };
        let Some(uuid) = request_uuid() else {
            return;
        };
        let Some(version) = self.selfreg.snapshot.as_ref().map(|s| s.version) else {
            return;
        };
        if matches!(part, DefinitionPart::Reservation)
            && form.reservation == ReservationMode::None
            && form.reservation_existing
        {
            self.run_selfreg_write(
                Write::Archive(wire::FocusArchiveRequest {
                    request_uuid: uuid,
                    expected_version: version,
                    object: form.reservation_id.clone(),
                }),
                cx,
            );
            return;
        }
        let definition = match part {
            DefinitionPart::Chain => form
                .definition()
                .map(|definition| wire::FocusDefinition::Chain { definition }),
            DefinitionPart::Reservation => {
                if !form.existing {
                    return;
                }
                form.reservation_definition()
                    .map(|definition| wire::FocusDefinition::Reservation { definition })
            }
        };
        let existing = match part {
            DefinitionPart::Chain => form.existing,
            DefinitionPart::Reservation => form.reservation_existing,
        };
        match definition {
            Ok(definition) => self.run_selfreg_write(
                if existing {
                    Write::Update(wire::FocusUpdateRequest {
                        request_uuid: uuid,
                        expected_version: version,
                        definition,
                    })
                } else {
                    Write::Create(wire::FocusCreateRequest {
                        request_uuid: uuid,
                        expected_version: wire::SELFREG_CREATE_VERSION,
                        definition,
                    })
                },
                cx,
            ),
            Err(message) => {
                self.selfreg_view.validation = Some(message);
                cx.notify();
            }
        }
    }
    pub(super) fn sync_selfreg_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::SelfReg || !self.selfreg_visible() {
            return;
        }
        for state in &self.selfreg.chains {
            let id = object_id(state).clone();
            if !self.selfreg_view.goals.contains_key(&id) {
                let input = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(self.formatter.text(Msg::SelfregGoal))
                });
                let object = id.clone();
                cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.selfreg_view
                            .goal_values
                            .insert(object.clone(), input.read(cx).value().to_string());
                    }
                })
                .detach();
                self.selfreg_view.goals.insert(id.clone(), input);
            }
            if let wire::FocusDefinitionView::Reservation { definition } = &state.definition
                && definition.per_count_ms.is_some()
                && !self.selfreg_view.counts.contains_key(&id)
            {
                let input = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(self.formatter.text(Msg::SelfregCount))
                });
                input.update(cx, |state, cx| state.set_value("1", window, cx));
                let object = id.clone();
                self.selfreg_view
                    .count_values
                    .insert(id.clone(), "1".into());
                cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.selfreg_view
                            .count_values
                            .insert(object.clone(), input.read(cx).value().to_string());
                        cx.notify();
                    }
                })
                .detach();
                self.selfreg_view.counts.insert(id, input);
            }
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub(super) enum DefinitionPart {
    Chain,
    Reservation,
}
pub(super) fn object_id(state: &wire::FocusObjectState) -> &wire::ProtocolObjectId {
    match &state.definition {
        wire::FocusDefinitionView::Chain { definition } => &definition.id,
        wire::FocusDefinitionView::Reservation { definition } => &definition.id,
    }
}
pub(super) fn focus_available(
    state: &wire::FocusObjectState,
    action: FocusAction,
    at: i64,
) -> bool {
    if state.requires_confirmation {
        return false;
    }
    match action {
        FocusAction::Start => {
            matches!(state.definition, wire::FocusDefinitionView::Chain { .. })
                && matches!(state.phase, wire::FocusPhase::Ready)
        }
        FocusAction::Reserve => {
            matches!(
                state.definition,
                wire::FocusDefinitionView::Reservation { .. }
            ) && matches!(state.phase, wire::FocusPhase::Ready)
        }
        FocusAction::Immediate => {
            if let wire::FocusDefinitionView::Reservation { definition } = &state.definition {
                reservation_activity(&state.phase)
                    .and_then(|r| usize::try_from(r.stage).ok())
                    .and_then(|stage| definition.stages.get(stage))
                    .is_some_and(|stage| stage.signal == wire::FocusStageSignal::Immediate)
            } else {
                false
            }
        }
        FocusAction::Complete => match &state.phase {
            wire::FocusPhase::Running { task }
            | wire::FocusPhase::AwaitingJudgment {
                active: wire::FocusActivity::Task { task },
            } => task.deadline.is_none_or(|deadline| at >= deadline),
            _ => false,
        },
        FocusAction::Abandon => matches!(
            state.phase,
            wire::FocusPhase::Running { .. }
                | wire::FocusPhase::AwaitingJudgment {
                    active: wire::FocusActivity::Task { .. }
                }
        ),
        FocusAction::Report => activity(state).is_some(),
    }
}
pub(super) fn reservation_activity(
    phase: &wire::FocusPhase,
) -> Option<&wire::FocusReservationState> {
    match phase {
        wire::FocusPhase::Waiting { reservation }
        | wire::FocusPhase::AwaitingJudgment {
            active: wire::FocusActivity::Reservation { reservation },
        } => Some(reservation),
        _ => None,
    }
}
fn activity(state: &wire::FocusObjectState) -> Option<wire::FocusActivityRef> {
    match &state.phase {
        wire::FocusPhase::Running { task }
        | wire::FocusPhase::AwaitingJudgment {
            active: wire::FocusActivity::Task { task },
        } => Some(wire::FocusActivityRef::Task {
            object: object_id(state).clone(),
            generation: state.generation,
            session_uuid: task.session_uuid.clone(),
        }),
        phase => reservation_activity(phase).map(|r| wire::FocusActivityRef::Reservation {
            object: object_id(state).clone(),
            generation: state.generation,
            stage: r.stage,
        }),
    }
}
pub(super) fn now() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}
pub(super) fn request_uuid() -> Option<wire::SelfregRequestUuid> {
    windows::core::GUID::new()
        .ok()
        .and_then(|id| format!("{id:?}").parse().ok())
}
pub(super) fn object_uuid() -> Option<wire::ProtocolObjectId> {
    request_uuid().map(|id| wire::ProtocolObjectId(id.0))
}
pub(super) fn decode<T: serde::de::DeserializeOwned>(
    value: &impl serde::Serialize,
) -> Result<T, serde_json::Error> {
    serde_json::from_value(serde_json::to_value(value)?)
}
pub(super) fn day(value: &wire::SelfregLogicalDayView) -> wire::SelfregLogicalDay {
    wire::SelfregLogicalDay {
        date: value.date,
        start_utc_ms: value.start_utc_ms,
        end_utc_ms: value.end_utc_ms,
    }
}
struct Data {
    chains: wire::FocusChainsResponse,
    history: wire::SelfregHistoryResponse,
    tree: wire::PolicyTreeResponse,
    library: wire::PolicyLibraryResponse,
    review: wire::PolicyReviewResponse,
    policy_history: wire::SelfregHistoryResponse,
    day: wire::SelfregLogicalDayView,
}
async fn load_page(
    link: &Link,
    day_value: wire::SelfregLogicalDayView,
    after: Option<wire::SelfregEventId>,
    policy_after: Option<wire::SelfregEventId>,
) -> Result<Data, LoadDataError> {
    let mut chains = link
        .focus_chains(wire::FocusChainsRequest {
            archived: Some(wire::FocusArchiveFilter::Active),
            after: None,
            limit: None,
        })
        .await?;
    while let Some(after) = chains.next.take() {
        let next = link
            .focus_chains(wire::FocusChainsRequest {
                archived: Some(wire::FocusArchiveFilter::Active),
                after: Some(after),
                limit: None,
            })
            .await?;
        if next.version != chains.version {
            return Err(LoadDataError::Stale);
        }
        chains.chains.extend(next.chains);
        chains.next = next.next;
    }
    let tree = link.policy_tree(wire::PolicyTreeRequest {}).await?;
    let mut library = link
        .policy_library(wire::PolicyLibraryRequest {
            archived: Some(wire::FocusArchiveFilter::Active),
            after: None,
            limit: None,
        })
        .await?;
    while let Some(after) = library.next.take() {
        let next = link
            .policy_library(wire::PolicyLibraryRequest {
                archived: Some(wire::FocusArchiveFilter::Active),
                after: Some(after),
                limit: None,
            })
            .await?;
        if next.version != library.version {
            return Err(LoadDataError::Stale);
        }
        library.policies.extend(next.policies);
        library.next = next.next;
    }
    let mut history = link
        .focus_history(wire::FocusHistoryRequest {
            object: None,
            after,
            limit: None,
        })
        .await?;
    while let Some(after) = history.next.take() {
        let next = link
            .focus_history(wire::FocusHistoryRequest {
                object: None,
                after: Some(after),
                limit: None,
            })
            .await?;
        if next.version != history.version {
            return Err(LoadDataError::Stale);
        }
        history.events.extend(next.events);
        history.next = next.next;
    }
    let mut policy_history = link
        .policy_history(wire::PolicyHistoryRequest {
            object: None,
            after: policy_after,
            limit: None,
        })
        .await?;
    while let Some(after) = policy_history.next.take() {
        let next = link
            .policy_history(wire::PolicyHistoryRequest {
                object: None,
                after: Some(after),
                limit: None,
            })
            .await?;
        if next.version != policy_history.version {
            return Err(LoadDataError::Stale);
        }
        policy_history.events.extend(next.events);
        policy_history.history_complete &= next.history_complete;
        policy_history.next = next.next;
    }
    let review = link
        .policy_review(wire::PolicyReviewRequest {
            logical_day: day(&day_value),
        })
        .await?;
    if [
        tree.version,
        library.version,
        history.version,
        review.version,
        policy_history.version,
    ]
    .iter()
    .any(|v| *v != chains.version)
    {
        return Err(RequestCoreError::Busy.into());
    }
    Ok(Data {
        chains,
        history,
        tree,
        library,
        review,
        policy_history,
        day: day_value,
    })
}
