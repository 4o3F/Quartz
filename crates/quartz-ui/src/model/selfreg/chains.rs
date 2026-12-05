//! GPUI-free state and decisions for the focus-chain page.

pub(crate) use super::chain_form::{ChainForm, ReservationMode, TaskMode, minutes};
use super::{conversions, policies::PoliciesPage};
use crate::{format::Msg, request::LoadDataError};
use quartz_schema as wire;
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
    load: PageLoadState,
    pub(super) policies: PoliciesPage,
    pub(super) session: PageSession,
    pub(super) draft: FocusDraft,
    pub(super) data: FocusData,
}
#[derive(Debug, Default)]
pub(super) struct PageSession {
    pub(super) busy: bool,
    pub(super) display_at: i64,
    pub(super) instance: Option<wire::InstanceId>,
    pub(super) conflicted: bool,
}
#[derive(Debug, Default)]
pub(super) struct FocusDraft {
    pub(super) validation: Option<Msg>,
    pub(super) goals: BTreeMap<wire::selfreg::ProtocolObjectId, String>,
    pub(super) counts: BTreeMap<wire::selfreg::ProtocolObjectId, String>,
    pub(super) abandon: Option<AbandonConfirmation>,
}
#[derive(Debug, Default)]
pub(super) struct FocusData {
    pub(super) snapshot: Option<wire::selfreg::SelfregSnapshot>,
    pub(super) chains: Vec<wire::selfreg::FocusObjectState>,
    pub(super) pending_notice: Option<PendingNotice>,
    pub(super) history: Option<wire::selfreg::SelfregHistoryResponse>,
    pub(super) review: Option<wire::selfreg::PolicyReviewResponse>,
}
#[derive(Debug, Default)]
struct PageLoadState {
    loading: bool,
    error: Option<LoadDataError>,
    version: Option<wire::selfreg::SelfregVersion>,
    generation: u64,
    reload_pending: bool,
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
        self.data.pending_notice = self
            .data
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
                count: self
                    .data
                    .chains
                    .iter()
                    .map(|state| state.pending.len())
                    .sum(),
            });
    }
}
impl SelfRegPage {
    pub fn apply_snapshot(&mut self, snapshot: wire::selfreg::SelfregSnapshot) {
        if self.data.snapshot.as_ref().is_some_and(|old| {
            old.instance_id == snapshot.instance_id && old.version > snapshot.version
        }) {
            return;
        }
        if !snapshot.enabled
            || self
                .data
                .snapshot
                .as_ref()
                .is_some_and(|old| old.instance_id != snapshot.instance_id)
        {
            self.session.conflicted = false;
            self.data.chains.clear();
            self.data.pending_notice = None;
            self.data.history = None;
            self.data.review = None;
        }
        self.data.snapshot = Some(snapshot);
    }
    pub fn apply_chains(&mut self, response: wire::selfreg::FocusChainsResponse) {
        if self
            .data
            .snapshot
            .as_ref()
            .is_some_and(|s| s.version > response.version)
        {
            return;
        }
        if let Some(snapshot) = &mut self.data.snapshot {
            snapshot.version = response.version;
        }
        self.data.chains = response.chains;
        self.refresh_pending_notice();
    }
    pub fn version_conflict(&mut self) {
        self.session.conflicted = true;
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
        let expected_version = self.data.snapshot.as_ref()?.version;
        let state = self
            .data
            .chains
            .iter()
            .find(|s| object_id(s) == object && !s.archived)?;
        if !focus_available(state, action, self.session.display_at) {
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
                        .draft
                        .goals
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
                    .draft
                    .counts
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
            let state = self.data.chains.iter().find(|s| object_id(s) == id)?;
            let wire::selfreg::FocusDefinitionView::Chain { definition } = &state.definition else {
                return None;
            };
            let definition = conversions::chain(definition);
            let reservation = self.data.chains.iter().find_map(|s| match &s.definition {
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
        !self.session.busy
            && !self.load.loading
            && self
                .data
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| self.load.version == Some(snapshot.version))
    }

    pub(crate) fn sync_instance(&mut self) -> bool {
        let Some(snapshot) = &self.data.snapshot else {
            return false;
        };
        let Some(previous) = &self.session.instance else {
            self.session.instance = Some(snapshot.instance_id.clone());
            return false;
        };
        if previous == &snapshot.instance_id {
            return false;
        }
        self.session.instance = Some(snapshot.instance_id.clone());
        self.load.version = None;
        self.load.loading = false;
        self.session.busy = false;
        self.load.reload_pending = false;
        self.load.generation = self.load.generation.wrapping_add(1);
        self.draft.abandon = None;
        self.policies.reset_data();
        self.session.conflicted = false;
        true
    }

    /// Clear page interaction state when self-regulation is disabled.
    pub(crate) fn disable(&mut self) {
        self.policies = PoliciesPage::default();
        self.session.busy = false;
        self.load.loading = false;
        self.load.error = None;
        self.draft.validation = None;
        self.draft.goals.clear();
        self.draft.counts.clear();
        self.session.display_at = 0;
        self.load.version = None;
        // Invalidate requests that can complete after self-regulation is enabled again.
        self.load.generation = self.load.generation.wrapping_add(1);
        self.load.reload_pending = false;
        self.draft.abandon = None;
        self.session.conflicted = false;
    }

    pub(crate) fn refresh_snapshot(&mut self, at: i64) -> Effect {
        self.session.display_at = at;
        if self
            .data
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| Some(snapshot.version) != self.load.version)
        {
            Effect::ReloadPage
        } else {
            Effect::None
        }
    }

    pub(crate) fn open_page(&mut self, connection: PageConnection) -> Effect {
        if self.load.loading {
            self.load.reload_pending = true;
            return Effect::None;
        }
        let Some(snapshot) = &self.data.snapshot else {
            return Effect::None;
        };
        if connection == PageConnection::Unavailable {
            return Effect::None;
        }
        let day = self
            .policies
            .review_day()
            .as_ref()
            .unwrap_or(&snapshot.logical_day)
            .clone();
        let policy_after = self
            .policies
            .history()
            .as_ref()
            .and_then(|h| h.events.last())
            .map(|event| event.id);
        let after = self
            .data
            .history
            .as_ref()
            .and_then(|h| h.events.last())
            .map(|e| e.id);
        self.load.generation = self.load.generation.wrapping_add(1);
        self.load.loading = true;
        self.load.error = None;
        Effect::LoadPage(PageLoad {
            generation: self.load.generation,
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
        if self.load.generation != load.generation {
            return None;
        }
        self.load.loading = false;
        Some(match result {
            Ok(data) => self.apply_page(data, load.after, load.policy_after, at),
            Err(error) => {
                self.load.error = Some(error);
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
            .data
            .snapshot
            .as_ref()
            .is_some_and(|s| s.version > data.version)
        {
            self.load.reload_pending = true;
            return Effect::None;
        }
        self.load.version = Some(data.version);
        self.apply_chains(data.chains);
        if after.is_some()
            && let Some(history) = &mut self.data.history
        {
            history.events.extend(data.history.events);
            history.version = data.history.version;
            history.history_complete &= data.history.history_complete;
        } else {
            self.data.history = Some(data.history);
        }
        self.policies.apply_page(
            data.tree,
            data.library,
            data.policy_history,
            policy_after,
            data.review.logical_day.clone(),
        );
        self.data.review = Some(data.review);
        self.session.display_at = at;
        Effect::RefreshReviewTarget
    }

    pub(crate) fn finish_page_load(&mut self) -> Effect {
        if std::mem::take(&mut self.load.reload_pending) {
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
            && self.draft.abandon.as_ref().is_some_and(|confirmation| {
                self.data
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.version == confirmation.version)
                    && self.data.chains.iter().any(|state| {
                        object_id(state) == &confirmation.object
                            && state.generation == confirmation.generation
                            && focus_available(state, FocusAction::Abandon, self.session.display_at)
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
        let Some(confirmation) = &self.draft.abandon else {
            return Effect::None;
        };
        let Some(FocusWrite::Abandon(mut request)) =
            self.focus_write(&confirmation.object, FocusAction::Abandon, request_uuid)
        else {
            return Effect::None;
        };
        request.tray_confirmation = true;
        self.draft.abandon = None;
        Effect::SendWrite(FocusWrite::Abandon(request))
    }

    pub(crate) fn save_chain(
        &mut self,
        form: &ChainForm,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Effect {
        let Some(version) = self.data.snapshot.as_ref().map(|s| s.version) else {
            return Effect::None;
        };
        match form.save_request(request_uuid, version) {
            Ok(request) => Effect::SendWrite(FocusWrite::Save(Box::new(request))),
            Err(message) => {
                self.draft.validation = Some(message);
                Effect::None
            }
        }
    }

    pub(crate) fn begin_write(&mut self) -> bool {
        if !self.write_ready() {
            return false;
        }
        self.session.busy = true;
        self.session.conflicted = false;
        self.load.error = None;
        self.draft.validation = None;
        true
    }

    pub(crate) fn accept_write_completion(&mut self, instance: &Option<wire::InstanceId>) -> bool {
        if &self.session.instance != instance {
            return false;
        }
        self.session.busy = false;
        true
    }

    pub(crate) fn finish_write(
        &mut self,
        result: Result<wire::selfreg::SelfregReceipt, LoadDataError>,
    ) -> Effect {
        match result {
            Ok(receipt) => {
                if let Some(snapshot) = &mut self.data.snapshot {
                    snapshot.version = snapshot.version.max(receipt.state_version);
                }
                Effect::ReloadPage
            }
            Err(error) => {
                self.load.error = Some(error);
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

impl SelfRegPage {
    pub(crate) fn page_loading(&self) -> bool {
        self.load.loading
    }
    pub(crate) fn page_error(&self) -> Option<&LoadDataError> {
        self.load.error.as_ref()
    }
    pub(crate) fn set_page_error(&mut self, error: Option<LoadDataError>) {
        self.load.error = error;
    }
    pub(crate) fn loaded_version(&self) -> Option<wire::selfreg::SelfregVersion> {
        self.load.version
    }
}

#[cfg(any(test, feature = "preview"))]
impl SelfRegPage {
    pub(crate) fn set_loaded_version(&mut self, version: Option<wire::selfreg::SelfregVersion>) {
        self.load.version = version;
    }
}

#[cfg(feature = "preview")]
impl SelfRegPage {
    pub(crate) fn set_page_loading(&mut self, loading: bool) {
        self.load.loading = loading;
    }
}

impl SelfRegPage {
    pub(crate) fn policies(&self) -> &PoliciesPage {
        &self.policies
    }
    pub(crate) fn policies_mut(&mut self) -> &mut PoliciesPage {
        &mut self.policies
    }
    pub(crate) fn busy(&self) -> bool {
        self.session.busy
    }
    #[cfg(test)]
    pub(crate) fn set_busy(&mut self, value: bool) {
        self.session.busy = value;
    }
    pub(crate) fn display_at(&self) -> i64 {
        self.session.display_at
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_display_at(&mut self, value: i64) {
        self.session.display_at = value;
    }
    pub(crate) fn instance(&self) -> &Option<wire::InstanceId> {
        &self.session.instance
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_instance(&mut self, value: Option<wire::InstanceId>) {
        self.session.instance = value;
    }
    pub(crate) fn conflicted(&self) -> bool {
        self.session.conflicted
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_conflicted(&mut self, value: bool) {
        self.session.conflicted = value;
    }
    pub(crate) fn validation(&self) -> Option<Msg> {
        self.draft.validation
    }
    pub(crate) fn set_validation(&mut self, value: Option<Msg>) {
        self.draft.validation = value;
    }
    pub(crate) fn abandon(&self) -> &Option<AbandonConfirmation> {
        &self.draft.abandon
    }
    pub(crate) fn set_abandon(&mut self, value: Option<AbandonConfirmation>) {
        self.draft.abandon = value;
    }
    pub(crate) fn snapshot(&self) -> &Option<wire::selfreg::SelfregSnapshot> {
        &self.data.snapshot
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_snapshot(&mut self, value: Option<wire::selfreg::SelfregSnapshot>) {
        self.data.snapshot = value;
    }
    pub(crate) fn chains(&self) -> &[wire::selfreg::FocusObjectState] {
        &self.data.chains
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_chains(&mut self, value: Vec<wire::selfreg::FocusObjectState>) {
        self.data.chains = value;
    }
    pub(crate) fn pending_notice(&self) -> &Option<PendingNotice> {
        &self.data.pending_notice
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_pending_notice(&mut self, value: Option<PendingNotice>) {
        self.data.pending_notice = value;
    }
    pub(crate) fn history(&self) -> &Option<wire::selfreg::SelfregHistoryResponse> {
        &self.data.history
    }
    pub(crate) fn review(&self) -> &Option<wire::selfreg::PolicyReviewResponse> {
        &self.data.review
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_review(&mut self, value: Option<wire::selfreg::PolicyReviewResponse>) {
        self.data.review = value;
    }
    pub(crate) fn set_goal_value(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        value: String,
    ) {
        self.draft.goals.insert(object, value);
    }
    pub(crate) fn set_count_value(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        value: String,
    ) {
        self.draft.counts.insert(object, value);
    }
    #[cfg(feature = "preview")]
    pub(crate) fn snapshot_mut(&mut self) -> &mut Option<wire::selfreg::SelfregSnapshot> {
        &mut self.data.snapshot
    }
}

#[cfg(feature = "preview")]
impl SelfRegPage {
    pub(crate) fn chains_mut(&mut self) -> &mut [wire::selfreg::FocusObjectState] {
        &mut self.data.chains
    }
}

#[cfg(feature = "preview")]
impl SelfRegPage {
    pub(crate) fn review_mut(&mut self) -> &mut Option<wire::selfreg::PolicyReviewResponse> {
        &mut self.data.review
    }
}
