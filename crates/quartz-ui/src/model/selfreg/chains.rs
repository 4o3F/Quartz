//! GPUI-free state and decisions for the focus-chain page.

pub(crate) use super::chain_form::{ChainForm, ReservationMode, TaskMode, minutes};
use super::{conversions, policies::PoliciesPage};
use crate::{format::Msg, link::LoadDataError};
use quartz_protocol as wire;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FocusAction {
    Start,
    Reserve,
    Immediate,
    Complete,
    Abandon,
    Report,
}
#[derive(Debug)]
pub(crate) struct AbandonConfirmation {
    pub object: wire::selfreg::ProtocolObjectId,
    pub generation: wire::selfreg::ChainGeneration,
    pub version: wire::selfreg::SelfregVersion,
}
/// A focus-chain request built without accessing the UI or transport.
#[derive(Debug)]
pub(crate) enum FocusWrite {
    Save(Box<wire::selfreg::FocusSaveChainRequest>),
    Start(wire::selfreg::FocusStartRequest),
    Reserve(wire::selfreg::FocusReserveRequest),
    Immediate(wire::selfreg::FocusImmediateRequest),
    Complete(wire::selfreg::FocusCompleteRequest),
    Abandon(wire::selfreg::FocusAbandonRequest),
    Report(wire::selfreg::FocusReportRequest),
}

/// Whether the shell has a transport for a new page request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageConnection {
    Available,
    Unavailable,
}

/// Parameters captured when a page load starts.
#[derive(Debug)]
pub(crate) struct PageLoad {
    pub generation: u64,
    pub day: wire::selfreg::SelfregLogicalDayView,
    pub after: Option<wire::selfreg::SelfregEventId>,
    pub policy_after: Option<wire::selfreg::SelfregEventId>,
}

/// Work for the GPUI shell to execute after a pure transition.
#[derive(Debug)]
pub(crate) enum Effect {
    None,
    LoadPage(PageLoad),
    SendWrite(FocusWrite),
    ReloadPage,
    RefreshReviewTarget,
}

#[derive(Debug, Default)]
pub(crate) struct SelfRegPage {
    pub policies: PoliciesPage,
    pub busy: bool,
    pub page_loading: bool,
    pub page_error: Option<LoadDataError>,
    pub validation: Option<Msg>,
    pub goal_values: BTreeMap<wire::selfreg::ProtocolObjectId, String>,
    pub count_values: BTreeMap<wire::selfreg::ProtocolObjectId, String>,
    pub display_at: i64,
    pub loaded_version: Option<wire::selfreg::SelfregVersion>,
    pub instance: Option<wire::InstanceId>,
    pub generation: u64,
    pub reload_pending: bool,
    pub abandon: Option<AbandonConfirmation>,

    pub snapshot: Option<wire::selfreg::SelfregSnapshot>,
    pub chains: Vec<wire::selfreg::FocusObjectState>,
    pub pending_notice: Option<PendingNotice>,
    pub history: Option<wire::selfreg::SelfregHistoryResponse>,
    pub review: Option<wire::selfreg::PolicyReviewResponse>,
    pub loading: bool,
    pub error: Option<crate::link::LoadDataErrorCode>,
    pub conflicted: bool,
}
/// Latest pending focus judgment and the number of outstanding judgments.
#[derive(Clone)]
pub(crate) struct PendingNotice {
    pub target: wire::selfreg::FocusSuspectRefView,
    pub at: i64,
    pub name: String,
    pub count: usize,
}
impl std::fmt::Debug for PendingNotice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingNotice")
            .field("at", &self.at)
            .field("count", &self.count)
            .finish_non_exhaustive()
    }
}
impl SelfRegPage {
    pub(crate) fn refresh_pending_notice(&mut self) {
        self.pending_notice = self
            .chains
            .iter()
            .flat_map(|state| state.pending.iter().map(move |pending| (state, pending)))
            .max_by_key(|(_, pending)| pending.at)
            .map(|(state, pending)| PendingNotice {
                target: pending.target.clone(),
                at: pending.at,
                name: match &state.definition {
                    wire::selfreg::FocusDefinitionView::Chain { definition } => {
                        definition.name.clone()
                    }
                    _ => String::new(),
                },
                count: self.chains.iter().map(|state| state.pending.len()).sum(),
            });
    }
}
impl SelfRegPage {
    pub fn apply_snapshot(&mut self, snapshot: wire::selfreg::SelfregSnapshot) {
        if self.snapshot.as_ref().is_some_and(|old| {
            old.instance_id == snapshot.instance_id && old.version > snapshot.version
        }) {
            return;
        }
        if !snapshot.enabled
            || self
                .snapshot
                .as_ref()
                .is_some_and(|old| old.instance_id != snapshot.instance_id)
        {
            self.conflicted = false;
            self.chains.clear();
            self.pending_notice = None;
            self.history = None;
            self.review = None;
        }
        self.snapshot = Some(snapshot);
        self.loading = false;
    }
    pub fn apply_chains(&mut self, response: wire::selfreg::FocusChainsResponse) {
        if self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.version > response.version)
        {
            return;
        }
        if let Some(snapshot) = &mut self.snapshot {
            snapshot.version = response.version;
        }
        self.chains = response.chains;
        self.refresh_pending_notice();
        self.loading = false;
        self.error = None;
    }
    pub fn version_conflict(&mut self) {
        self.conflicted = true;
        self.loading = true;
    }
}

impl SelfRegPage {
    fn focus_write(
        &self,
        object: &wire::selfreg::ProtocolObjectId,
        action: FocusAction,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Option<FocusWrite> {
        if !self.write_ready() {
            return None;
        }
        let expected_version = self.snapshot.as_ref()?.version;
        let state = self
            .chains
            .iter()
            .find(|s| object_id(s) == object && !s.archived)?;
        if !focus_available(state, action, self.display_at) {
            return None;
        }
        match action {
            FocusAction::Start => {
                if !matches!(
                    state.definition,
                    wire::selfreg::FocusDefinitionView::Chain { .. }
                ) || matches!(
                    state.phase,
                    wire::selfreg::FocusPhase::Running { .. }
                        | wire::selfreg::FocusPhase::AwaitingJudgment {
                            active: wire::selfreg::FocusActivity::Task { .. }
                        }
                ) {
                    return None;
                }
                Some(FocusWrite::Start(wire::selfreg::FocusStartRequest {
                    request_uuid,
                    expected_version,
                    object: object.clone(),
                    goal: self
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
                    wire::selfreg::FocusDefinitionView::Reservation { .. }
                ) || state.phase != wire::selfreg::FocusPhase::Ready
                {
                    return None;
                }
                let count = match self
                    .count_values
                    .get(object)
                    .filter(|s| !s.trim().is_empty())
                {
                    Some(value) => Some(value.parse().ok()?),
                    None => None,
                };
                Some(FocusWrite::Reserve(wire::selfreg::FocusReserveRequest {
                    request_uuid,
                    expected_version,
                    object: object.clone(),
                    count,
                    stage: None,
                }))
            }
            FocusAction::Immediate => {
                let reservation = reservation_activity(&state.phase)?;
                Some(FocusWrite::Immediate(
                    wire::selfreg::FocusImmediateRequest {
                        request_uuid,
                        expected_version,
                        object: object.clone(),
                        generation: state.generation,
                        stage: reservation.stage,
                    },
                ))
            }
            FocusAction::Complete | FocusAction::Abandon | FocusAction::Report => {
                let target = activity(state)?;
                if matches!(action, FocusAction::Complete | FocusAction::Abandon)
                    && !matches!(target, wire::selfreg::FocusActivityRef::Task { .. })
                {
                    return None;
                }
                match action {
                    FocusAction::Complete => {
                        Some(FocusWrite::Complete(wire::selfreg::FocusCompleteRequest {
                            request_uuid,
                            expected_version,
                            target,
                        }))
                    }
                    FocusAction::Abandon => {
                        Some(FocusWrite::Abandon(wire::selfreg::FocusAbandonRequest {
                            tray_confirmation: false,
                            request_uuid,
                            expected_version,
                            target,
                        }))
                    }
                    FocusAction::Report => {
                        Some(FocusWrite::Report(wire::selfreg::FocusReportRequest {
                            request_uuid,
                            expected_version,
                            target,
                            explanation: None,
                            evidence: None,
                        }))
                    }
                    _ => None,
                }
            }
        }
    }

    pub(crate) fn chain_form(
        &self,
        object: Option<&wire::selfreg::ProtocolObjectId>,
        reservation_id: wire::selfreg::ProtocolObjectId,
        new_chain_id: Option<wire::selfreg::ProtocolObjectId>,
    ) -> Option<ChainForm> {
        let form = if let Some(id) = object {
            let state = self.chains.iter().find(|s| object_id(s) == id)?;
            let wire::selfreg::FocusDefinitionView::Chain { definition } = &state.definition else {
                return None;
            };
            let definition = conversions::chain(definition);
            let reservation = self.chains.iter().find_map(|s| match &s.definition {
                wire::selfreg::FocusDefinitionView::Reservation { definition }
                    if definition.target_chain == *id && !s.archived =>
                {
                    Some(conversions::reservation(definition))
                }
                _ => None,
            });
            ChainForm::edit(definition, reservation, reservation_id)
        } else {
            let id = new_chain_id?;
            ChainForm::new(id, reservation_id)
        };
        Some(form)
    }
}
pub(crate) fn object_id(
    state: &wire::selfreg::FocusObjectState,
) -> &wire::selfreg::ProtocolObjectId {
    match &state.definition {
        wire::selfreg::FocusDefinitionView::Chain { definition } => &definition.id,
        wire::selfreg::FocusDefinitionView::Reservation { definition } => &definition.id,
    }
}
pub(crate) fn focus_available(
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
pub(crate) fn reservation_activity(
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
pub(crate) fn activity(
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

impl SelfRegPage {
    pub(crate) fn write_ready(&self) -> bool {
        !self.busy
            && !self.page_loading
            && self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| self.loaded_version == Some(snapshot.version))
    }

    pub(crate) fn sync_instance(&mut self) -> bool {
        let Some(snapshot) = &self.snapshot else {
            return false;
        };
        let Some(previous) = &self.instance else {
            self.instance = Some(snapshot.instance_id.clone());
            return false;
        };
        if previous == &snapshot.instance_id {
            return false;
        }
        self.instance = Some(snapshot.instance_id.clone());
        self.loaded_version = None;
        self.page_loading = false;
        self.busy = false;
        self.reload_pending = false;
        self.generation = self.generation.wrapping_add(1);
        self.abandon = None;
        self.policies.reset_data();
        self.conflicted = false;
        true
    }

    /// Clear page interaction state when self-regulation is disabled.
    pub(crate) fn disable(&mut self) {
        self.policies = PoliciesPage::default();
        self.busy = false;
        self.page_loading = false;
        self.page_error = None;
        self.validation = None;
        self.goal_values.clear();
        self.count_values.clear();
        self.display_at = 0;
        self.loaded_version = None;
        // Invalidate requests that can complete after self-regulation is enabled again.
        self.generation = self.generation.wrapping_add(1);
        self.reload_pending = false;
        self.abandon = None;
        self.conflicted = false;
    }

    pub(crate) fn refresh_snapshot(&mut self, at: i64) -> Effect {
        self.display_at = at;
        if self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| Some(snapshot.version) != self.loaded_version)
        {
            Effect::ReloadPage
        } else {
            Effect::None
        }
    }

    pub(crate) fn open_page(&mut self, connection: PageConnection) -> Effect {
        if self.page_loading {
            self.reload_pending = true;
            return Effect::None;
        }
        let Some(snapshot) = &self.snapshot else {
            return Effect::None;
        };
        if connection == PageConnection::Unavailable {
            return Effect::None;
        }
        let day = self
            .policies
            .review_day
            .as_ref()
            .unwrap_or(&snapshot.logical_day)
            .clone();
        let policy_after = self
            .policies
            .history
            .as_ref()
            .and_then(|h| h.events.last())
            .map(|event| event.id);
        let after = self
            .history
            .as_ref()
            .and_then(|h| h.events.last())
            .map(|e| e.id);
        self.generation = self.generation.wrapping_add(1);
        self.page_loading = true;
        self.page_error = None;
        Effect::LoadPage(PageLoad {
            generation: self.generation,
            day,
            after,
            policy_after,
        })
    }

    pub(crate) fn apply_page_loaded(
        &mut self,
        load: &PageLoad,
        result: Result<wire::selfreg::SelfregPageResponse, LoadDataError>,
        at: i64,
    ) -> Option<Effect> {
        if self.generation != load.generation {
            return None;
        }
        self.page_loading = false;
        Some(match result {
            Ok(data) => self.apply_page(data, load.after, load.policy_after, at),
            Err(error) => {
                self.page_error = Some(error);
                Effect::None
            }
        })
    }

    pub(crate) fn apply_page(
        &mut self,
        data: wire::selfreg::SelfregPageResponse,
        after: Option<wire::selfreg::SelfregEventId>,
        policy_after: Option<wire::selfreg::SelfregEventId>,
        at: i64,
    ) -> Effect {
        if self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.version > data.version)
        {
            self.reload_pending = true;
            return Effect::None;
        }
        self.loaded_version = Some(data.version);
        self.apply_chains(data.chains);
        if after.is_some()
            && let Some(history) = &mut self.history
        {
            history.events.extend(data.history.events);
            history.version = data.history.version;
            history.history_complete &= data.history.history_complete;
        } else {
            self.history = Some(data.history);
        }
        self.policies.apply_page(
            data.tree,
            data.library,
            data.policy_history,
            policy_after,
            data.review.logical_day.clone(),
        );
        self.review = Some(data.review);
        self.display_at = at;
        Effect::RefreshReviewTarget
    }

    pub(crate) fn finish_page_load(&mut self) -> Effect {
        if std::mem::take(&mut self.reload_pending) {
            Effect::ReloadPage
        } else {
            Effect::None
        }
    }

    pub(crate) fn apply_focus(
        &self,
        object: &wire::selfreg::ProtocolObjectId,
        action: FocusAction,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Effect {
        self.focus_write(object, action, request_uuid)
            .map_or(Effect::None, Effect::SendWrite)
    }

    pub(crate) fn abandon_ready(&self) -> bool {
        self.write_ready()
            && self.abandon.as_ref().is_some_and(|confirmation| {
                self.snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.version == confirmation.version)
                    && self.chains.iter().any(|state| {
                        object_id(state) == &confirmation.object
                            && state.generation == confirmation.generation
                            && focus_available(state, FocusAction::Abandon, self.display_at)
                    })
            })
    }

    pub(crate) fn apply_confirm_abandon(
        &mut self,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Effect {
        if !self.abandon_ready() {
            return Effect::None;
        }
        let Some(confirmation) = &self.abandon else {
            return Effect::None;
        };
        let Some(FocusWrite::Abandon(mut request)) =
            self.focus_write(&confirmation.object, FocusAction::Abandon, request_uuid)
        else {
            return Effect::None;
        };
        request.tray_confirmation = true;
        self.abandon = None;
        Effect::SendWrite(FocusWrite::Abandon(request))
    }

    pub(crate) fn save_chain(
        &mut self,
        form: &ChainForm,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Effect {
        let Some(version) = self.snapshot.as_ref().map(|s| s.version) else {
            return Effect::None;
        };
        match form.save_request(request_uuid, version) {
            Ok(request) => Effect::SendWrite(FocusWrite::Save(Box::new(request))),
            Err(message) => {
                self.validation = Some(message);
                Effect::None
            }
        }
    }

    pub(crate) fn begin_write(&mut self) -> bool {
        if !self.write_ready() {
            return false;
        }
        self.busy = true;
        self.conflicted = false;
        self.page_error = None;
        self.validation = None;
        true
    }

    pub(crate) fn accept_write_completion(&mut self, instance: &Option<wire::InstanceId>) -> bool {
        if &self.instance != instance {
            return false;
        }
        self.busy = false;
        true
    }

    pub(crate) fn finish_write(
        &mut self,
        result: Result<wire::selfreg::SelfregReceipt, LoadDataError>,
    ) -> Effect {
        match result {
            Ok(receipt) => {
                if let Some(snapshot) = &mut self.snapshot {
                    snapshot.version = snapshot.version.max(receipt.state_version);
                }
                Effect::ReloadPage
            }
            Err(error) => {
                self.page_error = Some(error);
                Effect::None
            }
        }
    }
}

/// Merge a continuation without replacing the version of the original page snapshot.
pub(crate) fn append_history_page(
    history: &mut wire::selfreg::SelfregHistoryResponse,
    next: wire::selfreg::SelfregHistoryResponse,
) {
    history.events.extend(next.events);
    history.history_complete &= next.history_complete;
    history.next = next.next;
}

#[cfg(test)]
mod tests;
