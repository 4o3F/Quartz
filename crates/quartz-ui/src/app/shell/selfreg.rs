mod chain_card;
mod chain_panel;
mod forms;
mod render;
#[cfg(test)]
mod tests;

use super::{AppShell, Page, SelfRegScreen};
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
    Freeze(wire::selfreg::ProtocolObjectId),
    Extinguish(wire::selfreg::ProtocolObjectId),
    Settle(wire::selfreg::ProtocolObjectId),
}
#[derive(Debug)]
pub(super) struct AbandonConfirmation {
    pub object: wire::selfreg::ProtocolObjectId,
    pub generation: wire::selfreg::ChainGeneration,
    pub version: wire::selfreg::SelfregVersion,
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
    pub busy: bool,
    pub loading: bool,
    pub error: Option<LoadDataError>,
    pub validation: Option<Msg>,
    pub form: Option<Form>,
    pub inputs: BTreeMap<Field, Entity<InputState>>,
    pub marker: Option<Entity<TextareaState>>,
    pub goals: BTreeMap<wire::selfreg::ProtocolObjectId, Entity<InputState>>,
    pub goal_values: BTreeMap<wire::selfreg::ProtocolObjectId, String>,
    pub counts: BTreeMap<wire::selfreg::ProtocolObjectId, Entity<InputState>>,
    pub count_values: BTreeMap<wire::selfreg::ProtocolObjectId, String>,
    pub open_review: Option<wire::selfreg::FocusSuspectRef>,
    pub panel: Option<PolicyPanel>,
    pub policy_preview: Option<Task<()>>,
    pub policy_expiry: Option<Task<()>>,
    pub parent: Option<wire::selfreg::ProtocolObjectId>,
    pub tree_selected: Option<wire::selfreg::ProtocolObjectId>,
    pub review_day: Option<wire::selfreg::SelfregLogicalDayView>,
    pub display_at: i64,
    pub loaded_version: Option<wire::selfreg::SelfregVersion>,
    pub instance: Option<wire::InstanceId>,
    pub generation: u64,
    pub reload_pending: bool,
    pub leave: Option<Page>,
    pub abandon: Option<AbandonConfirmation>,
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
    Save(wire::selfreg::FocusSaveChainRequest),
    Start(wire::selfreg::FocusStartRequest),
    Reserve(wire::selfreg::FocusReserveRequest),
    Immediate(wire::selfreg::FocusImmediateRequest),
    Complete(wire::selfreg::FocusCompleteRequest),
    Abandon(wire::selfreg::FocusAbandonRequest),
    Report(wire::selfreg::FocusReportRequest),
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
            Self::Save(r) => link.focus_save_chain(r).await,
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
        self.selfreg_visible() && self.selfreg_screen.selfreg_write_ready()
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
    pub(super) fn focus_write(
        &self,
        object: &wire::selfreg::ProtocolObjectId,
        action: FocusAction,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Option<Write> {
        if !self.selfreg_visible() {
            return None;
        }
        self.selfreg_screen
            .focus_write(object, action, request_uuid)
    }
    pub(super) fn abandon_ready(&self) -> bool {
        self.selfreg_write_ready()
            && self
                .selfreg_screen
                .selfreg_view
                .abandon
                .as_ref()
                .is_some_and(|confirmation| {
                    self.selfreg_screen
                        .selfreg
                        .snapshot
                        .as_ref()
                        .is_some_and(|snapshot| snapshot.version == confirmation.version)
                        && self.selfreg_screen.selfreg.chains.iter().any(|state| {
                            object_id(state) == &confirmation.object
                                && state.generation == confirmation.generation
                                && focus_available(
                                    state,
                                    FocusAction::Abandon,
                                    self.selfreg_screen.selfreg_view.display_at,
                                )
                        })
                })
    }
    pub(super) fn abandon_write(
        &mut self,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Option<Write> {
        if !self.abandon_ready() {
            return None;
        }
        let confirmation = self.selfreg_screen.selfreg_view.abandon.as_ref()?;
        let Write::Abandon(mut request) =
            self.focus_write(&confirmation.object, FocusAction::Abandon, request_uuid)?
        else {
            return None;
        };
        request.tray_confirmation = true;
        let write = Write::Abandon(request);
        self.selfreg_screen.selfreg_view.abandon = None;
        Some(write)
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
        if self.selfreg_screen.selfreg_view.loading {
            self.selfreg_screen.selfreg_view.reload_pending = true;
            return;
        }
        let Some(snapshot) = &self.selfreg_screen.selfreg.snapshot else {
            return;
        };
        let after = self
            .selfreg_screen
            .selfreg
            .history
            .as_ref()
            .and_then(|h| h.events.last())
            .map(|e| e.id);
        let policy_after = self
            .selfreg_screen
            .selfreg_view
            .policies
            .history
            .as_ref()
            .and_then(|history| history.events.last())
            .map(|event| event.id);
        let day = self
            .selfreg_screen
            .selfreg_view
            .review_day
            .clone()
            .unwrap_or_else(|| snapshot.logical_day.clone());
        let Some(link) = self.live.as_ref().map(|l| l.link.clone()) else {
            return;
        };
        self.selfreg_screen.selfreg_view.generation =
            self.selfreg_screen.selfreg_view.generation.wrapping_add(1);
        let generation = self.selfreg_screen.selfreg_view.generation;
        self.selfreg_screen.selfreg_view.loading = true;
        self.selfreg_screen.selfreg_view.error = None;
        cx.spawn(async move |this, cx| {
            let result = load_page(&link, day, after, policy_after).await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.selfreg_screen.selfreg_view.generation
                    || !this.selfreg_visible()
                {
                    return;
                }
                this.selfreg_screen.selfreg_view.loading = false;
                match result {
                    Ok(data) => {
                        this.selfreg_screen
                            .apply_selfreg_page(data, after, policy_after);
                        this.close_unavailable_settlement();
                    }
                    Err(error) => this.selfreg_screen.selfreg_view.error = Some(error),
                }
                if this.selfreg_screen.selfreg_view.reload_pending {
                    this.selfreg_screen.selfreg_view.reload_pending = false;
                    if this.page == Page::SelfReg {
                        this.open_selfreg_page(cx);
                    }
                }
                if this.page == Page::SelfReg
                    && this.selfreg_write_ready()
                    && this.selfreg_screen.selfreg_view.error.is_none()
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
    pub(super) fn on_selfreg_snapshot(&mut self, cx: &mut Context<Self>) {
        let instance_changed = self.sync_selfreg_instance();
        if !self.selfreg_visible() {
            self.selfreg_screen.selfreg.conflicted = false;
            self.selfreg_screen.selfreg_view = View {
                instance: self.selfreg_screen.selfreg_view.instance.take(),
                ..View::default()
            };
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
        self.selfreg_screen.selfreg_view.display_at = now();
        if self.page == Page::SelfReg
            && self
                .selfreg_screen
                .selfreg
                .snapshot
                .as_ref()
                .is_some_and(|s| Some(s.version) != self.selfreg_screen.selfreg_view.loaded_version)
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
        let chain_commit = matches!(write, Write::Save(_));
        let created = write.created_object();
        let policy_commit = matches!(write, Write::PolicyCreate(_) | Write::PolicyUpdate(_));
        let instance = self.selfreg_screen.selfreg_view.instance.clone();
        self.selfreg_screen.selfreg_view.busy = true;
        self.selfreg_screen.selfreg.conflicted = false;
        self.selfreg_screen.selfreg_view.error = None;
        self.selfreg_screen.selfreg_view.validation = None;
        cx.spawn(async move |this, cx| {
            let result = write.execute(&link).await;
            let _ = this.update(cx, |this, cx| {
                if this.selfreg_screen.selfreg_view.instance != instance {
                    return;
                }
                this.selfreg_screen.selfreg_view.busy = false;
                if !this.selfreg_visible() {
                    return;
                }
                match result {
                    Ok(receipt) => {
                        if let Some(snapshot) = &mut this.selfreg_screen.selfreg.snapshot {
                            snapshot.version = snapshot.version.max(receipt.state_version);
                        }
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
                    Err(error) => this.selfreg_screen.selfreg_view.error = Some(error),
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
        if let Some(write) = request_uuid().and_then(|id| self.focus_write(object, action, id)) {
            self.run_selfreg_write(write, cx);
        }
    }
    pub(super) fn edit_chain(
        &mut self,
        object: Option<&wire::selfreg::ProtocolObjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selfreg_screen.selfreg_view.busy || !self.selfreg_visible() {
            return;
        }
        let Some(reservation_id) = object_uuid() else {
            return;
        };
        let Some(form) = self.selfreg_screen.chain_form(object, reservation_id) else {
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
                    this.selfreg_screen.selfreg_view.validation = None;
                    cx.notify();
                }
            })
            .detach();
            self.selfreg_screen.selfreg_view.marker = Some(input);
        }
        self.selfreg_screen.selfreg_view.validation = None;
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
                        this.selfreg_screen.selfreg_view.validation = None;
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
        let Some(version) = self
            .selfreg_screen
            .selfreg
            .snapshot
            .as_ref()
            .map(|s| s.version)
        else {
            return;
        };
        let definitions = form.definition().and_then(|chain| {
            let booking = if form.reservation == ReservationMode::None {
                None
            } else {
                Some(form.reservation_definition()?)
            };
            Ok((chain, booking))
        });
        match definitions {
            Ok((chain, booking)) => {
                let archive_booking = (booking.is_none() && form.reservation_existing)
                    .then(|| form.reservation_id.clone());
                self.run_selfreg_write(
                    Write::Save(wire::selfreg::FocusSaveChainRequest {
                        request_uuid: uuid,
                        expected_version: version,
                        chain,
                        booking,
                        archive_booking,
                    }),
                    cx,
                );
            }
            Err(message) => {
                self.selfreg_screen.selfreg_view.validation = Some(message);
                cx.notify();
            }
        }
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
                            .selfreg_view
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
                    .selfreg_view
                    .count_values
                    .insert(id.clone(), "1".into());
                cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.selfreg_screen
                            .selfreg_view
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
pub(super) fn object_id(
    state: &wire::selfreg::FocusObjectState,
) -> &wire::selfreg::ProtocolObjectId {
    match &state.definition {
        wire::selfreg::FocusDefinitionView::Chain { definition } => &definition.id,
        wire::selfreg::FocusDefinitionView::Reservation { definition } => &definition.id,
    }
}
pub(super) fn focus_available(
    state: &wire::selfreg::FocusObjectState,
    action: FocusAction,
    at: i64,
) -> bool {
    if state.requires_confirmation {
        return false;
    }
    match action {
        FocusAction::Start => {
            matches!(
                state.definition,
                wire::selfreg::FocusDefinitionView::Chain { .. }
            ) && matches!(state.phase, wire::selfreg::FocusPhase::Ready)
        }
        FocusAction::Reserve => {
            matches!(
                state.definition,
                wire::selfreg::FocusDefinitionView::Reservation { .. }
            ) && matches!(state.phase, wire::selfreg::FocusPhase::Ready)
        }
        FocusAction::Immediate => {
            if let wire::selfreg::FocusDefinitionView::Reservation { definition } =
                &state.definition
            {
                reservation_activity(&state.phase)
                    .and_then(|r| usize::try_from(r.stage).ok())
                    .and_then(|stage| definition.stages.get(stage))
                    .is_some_and(|stage| stage.signal == wire::selfreg::FocusStageSignal::Immediate)
            } else {
                false
            }
        }
        FocusAction::Complete => match &state.phase {
            wire::selfreg::FocusPhase::Running { task }
            | wire::selfreg::FocusPhase::AwaitingJudgment {
                active: wire::selfreg::FocusActivity::Task { task },
            } => task.deadline.is_none_or(|deadline| at >= deadline),
            _ => false,
        },
        FocusAction::Abandon => matches!(
            state.phase,
            wire::selfreg::FocusPhase::Running { .. }
                | wire::selfreg::FocusPhase::AwaitingJudgment {
                    active: wire::selfreg::FocusActivity::Task { .. }
                }
        ),
        FocusAction::Report => activity(state).is_some(),
    }
}
pub(super) fn reservation_activity(
    phase: &wire::selfreg::FocusPhase,
) -> Option<&wire::selfreg::FocusReservationState> {
    match phase {
        wire::selfreg::FocusPhase::Waiting { reservation }
        | wire::selfreg::FocusPhase::AwaitingJudgment {
            active: wire::selfreg::FocusActivity::Reservation { reservation },
        } => Some(reservation),
        _ => None,
    }
}
pub(super) fn activity(
    state: &wire::selfreg::FocusObjectState,
) -> Option<wire::selfreg::FocusActivityRef> {
    match &state.phase {
        wire::selfreg::FocusPhase::Running { task }
        | wire::selfreg::FocusPhase::AwaitingJudgment {
            active: wire::selfreg::FocusActivity::Task { task },
        } => Some(wire::selfreg::FocusActivityRef::Task {
            object: object_id(state).clone(),
            generation: state.generation,
            session_uuid: task.session_uuid.clone(),
        }),
        phase => {
            reservation_activity(phase).map(|r| wire::selfreg::FocusActivityRef::Reservation {
                object: object_id(state).clone(),
                generation: state.generation,
                stage: r.stage,
            })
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
pub(super) fn decode<T: serde::de::DeserializeOwned>(
    value: &impl serde::Serialize,
) -> Result<T, serde_json::Error> {
    serde_json::from_value(serde_json::to_value(value)?)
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
struct Data {
    chains: wire::selfreg::FocusChainsResponse,
    history: wire::selfreg::SelfregHistoryResponse,
    tree: wire::selfreg::PolicyTreeResponse,
    library: wire::selfreg::PolicyLibraryResponse,
    review: wire::selfreg::PolicyReviewResponse,
    policy_history: wire::selfreg::SelfregHistoryResponse,
    day: wire::selfreg::SelfregLogicalDayView,
}
impl SelfRegScreen {
    fn apply_selfreg_page(
        &mut self,
        data: Data,
        after: Option<wire::selfreg::SelfregEventId>,
        policy_after: Option<wire::selfreg::SelfregEventId>,
    ) {
        if self
            .selfreg
            .snapshot
            .as_ref()
            .is_some_and(|s| s.version > data.chains.version)
        {
            self.selfreg_view.reload_pending = true;
        } else {
            self.selfreg_view.loaded_version = Some(data.chains.version);
            self.selfreg.apply_chains(data.chains);
            if after.is_some()
                && let Some(history) = &mut self.selfreg.history
            {
                history.events.extend(data.history.events);
                history.version = data.history.version;
                history.history_complete &= data.history.history_complete;
            } else {
                self.selfreg.history = Some(data.history);
            }
            if policy_after.is_some()
                && let Some(history) = &mut self.selfreg_view.policies.history
            {
                history.events.extend(data.policy_history.events);
                history.version = data.policy_history.version;
                history.history_complete &= data.policy_history.history_complete;
            } else {
                self.selfreg_view.policies.history = Some(data.policy_history);
            }
            self.selfreg.review = Some(data.review);
            self.finish_review_target();
            self.selfreg_view.policies.apply_tree(data.tree);
            self.selfreg_view.policies.apply_library(data.library);
            self.selfreg_view.display_at = now();
            self.selfreg_view.review_day = Some(data.day);
        }
    }
}
async fn load_page(
    link: &Link,
    day_value: wire::selfreg::SelfregLogicalDayView,
    after: Option<wire::selfreg::SelfregEventId>,
    policy_after: Option<wire::selfreg::SelfregEventId>,
) -> Result<Data, LoadDataError> {
    let mut chains = link
        .focus_chains(wire::selfreg::FocusChainsRequest {
            archived: Some(wire::selfreg::FocusArchiveFilter::Active),
            after: None,
            limit: None,
        })
        .await?;
    while let Some(after) = chains.next.take() {
        let next = link
            .focus_chains(wire::selfreg::FocusChainsRequest {
                archived: Some(wire::selfreg::FocusArchiveFilter::Active),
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
    let tree = link
        .policy_tree(wire::selfreg::PolicyTreeRequest {})
        .await?;
    let mut library = link
        .policy_library(wire::selfreg::PolicyLibraryRequest {
            archived: Some(wire::selfreg::FocusArchiveFilter::Active),
            after: None,
            limit: None,
        })
        .await?;
    while let Some(after) = library.next.take() {
        let next = link
            .policy_library(wire::selfreg::PolicyLibraryRequest {
                archived: Some(wire::selfreg::FocusArchiveFilter::Active),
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
        .focus_history(wire::selfreg::FocusHistoryRequest {
            object: None,
            after,
            limit: None,
        })
        .await?;
    while let Some(after) = history.next.take() {
        let next = link
            .focus_history(wire::selfreg::FocusHistoryRequest {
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
        .policy_history(wire::selfreg::PolicyHistoryRequest {
            object: None,
            after: policy_after,
            limit: None,
        })
        .await?;
    while let Some(after) = policy_history.next.take() {
        let next = link
            .policy_history(wire::selfreg::PolicyHistoryRequest {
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
        .policy_review(wire::selfreg::PolicyReviewRequest {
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
