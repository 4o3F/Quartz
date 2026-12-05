//! GPUI-free policy-tree state, forms and transitions.

mod state;

pub(crate) use super::policy_form::{Evaluation, PolicyForm};
use super::{chains::SelfRegPage, conversions};
use crate::{format::Msg, request::LoadDataError};
use quartz_schema as wire;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub(crate) enum PolicyPanel {
    GroupCreate,
    Freeze(wire::selfreg::ProtocolObjectId),
    Extinguish(wire::selfreg::ProtocolObjectId),
    Settle(wire::selfreg::ProtocolObjectId),
}

#[derive(Debug, Default)]
pub(crate) struct PoliciesPage {
    group: GroupDraft,
    tree: TreeState,
    freeze: FreezeDraft,
    settlement: SettlementDraft,
    rules: RuleChoices,
    dialog: PolicyDialog,
    data: PolicyData,
}
#[derive(Debug, Default)]
struct GroupDraft {
    name: String,
    members: BTreeSet<wire::selfreg::ProtocolObjectId>,
    tolerance: u64,
}
#[derive(Debug, Default)]
struct TreeState {
    expanded: BTreeSet<wire::selfreg::ProtocolObjectId>,
    parent: Option<wire::selfreg::ProtocolObjectId>,
    selected: Option<wire::selfreg::ProtocolObjectId>,
}
#[derive(Debug, Default)]
struct FreezeDraft {
    until: String,
    reason: String,
}
#[derive(Debug, Default)]
struct SettlementDraft {
    extinguish: bool,
    pending_group: Option<wire::selfreg::ProtocolObjectId>,
    completed: BTreeSet<wire::selfreg::ProtocolObjectId>,
    results: BTreeMap<wire::selfreg::ProtocolObjectId, wire::selfreg::PolicyCheckResult>,
    day: Option<wire::selfreg::SelfregLogicalDayView>,
}
#[derive(Debug, Default)]
struct RuleChoices {
    choices: Vec<(String, String, u32)>,
    open: bool,
    loading: bool,
}
#[derive(Debug, Default)]
struct PolicyDialog {
    panel: Option<PolicyPanel>,
    loading: bool,
    preview: Option<ExtinguishPreview>,
}
#[derive(Debug, Default)]
struct PolicyData {
    rows: Vec<wire::selfreg::PolicyTreeRow>,
    library: Vec<wire::selfreg::PolicyState>,
    lit_today: bool,
    version: wire::selfreg::SelfregVersion,
    suggestions: Vec<wire::selfreg::PolicySuggestion>,
    history: Option<wire::selfreg::SelfregHistoryResponse>,
}
#[derive(Debug)]
struct ExtinguishPreview {
    policy: wire::selfreg::ProtocolObjectId,
    response: wire::selfreg::PolicyPreviewExtinguishResponse,
    requested_at: i64,
}
impl PoliciesPage {
    pub fn latest_activation(
        &self,
        policy: &wire::selfreg::ProtocolObjectId,
    ) -> Option<&wire::selfreg::SelfregEventRecord> {
        self.data
            .history
            .as_ref()?
            .events
            .iter()
            .rev()
            .find(|event| {
                event.object == *policy
                    && matches!(
                        event.payload.kind(),
                        Some(wire::selfreg::ProtocolEventKind::PolicyLit)
                            | Some(wire::selfreg::ProtocolEventKind::PolicyGroupCreated)
                            | Some(wire::selfreg::ProtocolEventKind::PolicyGroupMemberRelit)
                    )
            })
    }
    pub fn result_on(
        &self,
        policy: &wire::selfreg::ProtocolObjectId,
        date: wire::topic::LocalDate,
    ) -> Option<wire::selfreg::PolicyCheckResult> {
        let event = self
            .data
            .history
            .as_ref()?
            .events
            .iter()
            .rev()
            .find(|event| {
                event.object == *policy
                    && event.logical_day.date == date
                    && matches!(
                        event.payload.kind(),
                        Some(wire::selfreg::ProtocolEventKind::PolicySettled)
                            | Some(wire::selfreg::ProtocolEventKind::PolicyStrengthReset)
                            | Some(wire::selfreg::ProtocolEventKind::PolicyGroupMemberFailed)
                            | Some(wire::selfreg::ProtocolEventKind::SettlementDeferred)
                    )
            })?;
        if matches!(
            event.payload.kind(),
            Some(wire::selfreg::ProtocolEventKind::PolicyStrengthReset)
                | Some(wire::selfreg::ProtocolEventKind::PolicyGroupMemberFailed)
        ) {
            return Some(wire::selfreg::PolicyCheckResult::Unsatisfied);
        }
        Some(event.payload.policy_result())
    }

    pub fn recent_results(
        &self,
        policy: &wire::selfreg::ProtocolObjectId,
        today: wire::topic::LocalDate,
    ) -> Vec<u8> {
        (0..14)
            .map(|index| {
                let date = today
                    .checked_sub(jiff::Span::new().days(i64::from(13 - index)))
                    .ok();
                match date.and_then(|date| self.result_on(policy, date)) {
                    Some(wire::selfreg::PolicyCheckResult::Satisfied) => 0,
                    Some(wire::selfreg::PolicyCheckResult::Unsatisfied) => 1,
                    Some(wire::selfreg::PolicyCheckResult::Unknown) => 2,
                    None if self
                        .data
                        .history
                        .as_ref()
                        .is_some_and(|history| !history.history_complete) =>
                    {
                        2
                    }
                    None => 3,
                }
            })
            .collect()
    }
    pub fn apply_tree(&mut self, tree: wire::selfreg::PolicyTreeResponse) {
        if tree.version < self.data.version {
            return;
        }
        if self.data.version != tree.version {
            self.dialog.preview = None;
        }
        self.data.version = tree.version;
        self.data.rows = tree.nodes;
        self.data.lit_today = tree.lit_today;
    }
    pub fn can_light(&self) -> bool {
        !self.data.lit_today
    }
    pub fn apply_library(&mut self, library: wire::selfreg::PolicyLibraryResponse) {
        if library.version >= self.data.version {
            self.data.library = library.policies;
        }
    }
    pub fn accept_preview(
        &mut self,
        policy: wire::selfreg::ProtocolObjectId,
        response: wire::selfreg::PolicyPreviewExtinguishResponse,
        requested_at: i64,
    ) -> bool {
        if response.version != self.data.version || response.policies.first() != Some(&policy) {
            return false;
        }
        self.dialog.preview = Some(ExtinguishPreview {
            policy,
            response,
            requested_at,
        });
        true
    }
    pub fn preview_policies(&self) -> Option<&[wire::selfreg::ProtocolObjectId]> {
        self.dialog
            .preview
            .as_ref()
            .map(|p| p.response.policies.as_slice())
    }
    pub fn preview_requested_at(&self) -> Option<i64> {
        self.dialog
            .preview
            .as_ref()
            .map(|preview| preview.requested_at)
    }
    pub fn can_extinguish(&self, policy: &wire::selfreg::ProtocolObjectId, now: i64) -> bool {
        self.dialog.preview.as_ref().is_some_and(|p| {
            &p.policy == policy
                && p.response.version == self.data.version
                && now >= p.requested_at
                && now.saturating_sub(p.requested_at) < 300_000
        })
    }
    pub fn extinguish_request(
        &self,
        request_uuid: wire::selfreg::SelfregRequestUuid,
        policy: &wire::selfreg::ProtocolObjectId,
        now: i64,
    ) -> Option<wire::selfreg::PolicyExtinguishRequest> {
        let preview = self.dialog.preview.as_ref()?;
        if &preview.policy != policy
            || preview.response.version != self.data.version
            || now < preview.requested_at
            || now.saturating_sub(preview.requested_at) >= 300_000
        {
            return None;
        }
        Some(wire::selfreg::PolicyExtinguishRequest {
            request_uuid,
            expected_version: self.data.version,
            object: policy.clone(),
            confirmation: wire::selfreg::UserConfirmation::Confirmed,
            preview_token: preview.response.token.clone(),
        })
    }
    pub fn apply_suggestions(&mut self, response: wire::selfreg::PolicyEvaluateResponse) {
        if response.version == self.data.version {
            self.data.suggestions = response.suggestions;
        }
    }
}

impl SelfRegPage {
    pub(crate) fn light_write(
        &self,
        object: wire::selfreg::ProtocolObjectId,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Option<PolicyWrite> {
        if !self.write_ready() || !self.policies.can_light() {
            return None;
        }
        if self.data.snapshot.as_ref()?.version != self.policies.data.version {
            return None;
        }
        let state = self
            .policies
            .data
            .library
            .iter()
            .find(|p| p.definition.id == object && !p.archived && !p.lit)?;
        Some(PolicyWrite::Light(wire::selfreg::PolicyLightRequest {
            request_uuid,
            expected_version: self.policies.data.version,
            object: state.definition.id.clone(),
            parent: self.policies.tree.parent.clone(),
            explanation: None,
        }))
    }

    pub(crate) fn extinguish_write(
        &self,
        request_uuid: wire::selfreg::SelfregRequestUuid,
        now: i64,
    ) -> Option<PolicyWrite> {
        if !self.write_ready() {
            return None;
        }
        if self.data.snapshot.as_ref()?.version != self.policies.data.version {
            return None;
        }
        let PolicyPanel::Extinguish(object) = self.policies.dialog.panel.as_ref()? else {
            return None;
        };
        self.policies
            .extinguish_request(request_uuid, object, now)
            .map(|request| {
                if self.policies.settlement.extinguish
                    && let Some(day) = &self.policies.settlement.day
                {
                    PolicyWrite::Settle(wire::selfreg::PolicySettleRequest {
                        request_uuid: request.request_uuid,
                        expected_version: request.expected_version,
                        object: request.object,
                        logical_day: logical_day(day),
                        result: wire::selfreg::PolicyCheckResult::Unsatisfied,
                        confirmation: request.confirmation,
                        history_choice: None,
                        timing: if self
                            .data
                            .snapshot
                            .as_ref()
                            .is_some_and(|snapshot| snapshot.logical_day.date == day.date)
                        {
                            wire::selfreg::PolicySettlementTiming::ManualEarly
                        } else {
                            wire::selfreg::PolicySettlementTiming::CompletedDay
                        },
                        unmet_action: wire::selfreg::PolicyUnmetAction::Extinguish,
                        preview_token: Some(request.preview_token),
                    })
                } else {
                    PolicyWrite::Extinguish(request)
                }
            })
    }

    pub(crate) fn policy_early(&self) -> bool {
        self.policies
            .settlement
            .day
            .as_ref()
            .zip(self.data.snapshot.as_ref())
            .is_some_and(|(d, s)| d.date == s.logical_day.date)
    }

    pub(crate) fn settlement_policies(&self) -> Vec<&wire::selfreg::PolicyState> {
        let roots: Vec<_> = if let Some(review) = &self.data.review {
            review
                .policies
                .iter()
                .filter(|p| p.policy.member_of.is_none())
                .map(|p| &p.policy)
                .collect()
        } else {
            self.policies.data.rows.iter().map(|r| &r.policy).collect()
        };
        let mut policies = Vec::new();
        for policy in roots {
            policies.push(policy);
            if let Some(group) = &policy.group {
                policies.extend(group.members.iter());
            }
        }
        policies
    }

    pub(crate) fn policy_date(&self) -> String {
        self.data
            .snapshot
            .as_ref()
            .map(|s| s.logical_day.date.to_string())
            .unwrap_or_default()
    }

    pub(crate) fn policy_strength_disabled_reason(
        &self,
        policy: &wire::selfreg::PolicyState,
    ) -> Option<Msg> {
        let date = self.policy_date();
        if policy.frozen_on(&date) {
            Some(Msg::PolicyStrengthenUnavailableFrozen)
        } else if policy.last_strengthened.as_ref() == Some(&date) {
            Some(Msg::PolicyStrengthenDailyLimit)
        } else if !policy.latest_satisfied {
            Some(Msg::PolicyStrengthenRequiresSatisfied)
        } else {
            None
        }
    }

    pub(crate) fn policy_parent(&self) -> Option<&wire::selfreg::PolicyState> {
        self.policies
            .data
            .rows
            .iter()
            .find(|r| Some(&r.policy.definition.id) == self.policies.tree.parent.as_ref())
            .map(|r| &r.policy)
    }

    pub(crate) fn policy_form(
        &self,
        object: Option<&wire::selfreg::ProtocolObjectId>,
        new_id: Option<wire::selfreg::ProtocolObjectId>,
    ) -> Option<PolicyForm> {
        let form = if let Some(object) = object {
            let policy = self
                .policies
                .data
                .library
                .iter()
                .chain(self.policies.data.rows.iter().map(|r| &r.policy))
                .find(|p| &p.definition.id == object)?;
            if policy.group.is_some() || policy.member_of.is_some() {
                return None;
            }
            let definition = conversions::policy(&policy.definition);
            PolicyForm::edit(definition)
        } else {
            let id = new_id?;
            PolicyForm::new(id)
        };
        Some(form)
    }
}

#[derive(Debug)]
pub(crate) enum PolicyWrite {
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

impl PolicyWrite {
    pub(crate) fn created_object(&self) -> Option<wire::selfreg::ProtocolObjectId> {
        match self {
            Self::PolicyCreate(r) => Some(r.definition.id.clone()),
            Self::GroupCreate(r) => Some(r.object.clone()),
            _ => None,
        }
    }
    pub(crate) fn is_form_save(&self) -> bool {
        matches!(self, Self::PolicyCreate(_) | Self::PolicyUpdate(_))
    }
}

impl PoliciesPage {
    pub(crate) fn apply_page(
        &mut self,
        tree: wire::selfreg::PolicyTreeResponse,
        library: wire::selfreg::PolicyLibraryResponse,
        history: wire::selfreg::SelfregHistoryResponse,
        after: Option<wire::selfreg::SelfregEventId>,
        review_day: wire::selfreg::SelfregLogicalDayView,
    ) {
        if after.is_some()
            && let Some(current) = &mut self.data.history
        {
            current.events.extend(history.events);
            current.version = history.version;
            current.history_complete &= history.history_complete;
        } else {
            self.data.history = Some(history);
        }
        self.settlement.day = Some(review_day);
        self.apply_tree(tree);
        self.apply_library(library);
    }
}

fn selected_policy_results<'a>(
    policies: impl IntoIterator<Item = &'a wire::selfreg::ProtocolObjectId>,
    results: &BTreeMap<wire::selfreg::ProtocolObjectId, wire::selfreg::PolicyCheckResult>,
    completed: &BTreeSet<wire::selfreg::ProtocolObjectId>,
) -> Option<
    Vec<(
        wire::selfreg::ProtocolObjectId,
        wire::selfreg::PolicyCheckResult,
    )>,
> {
    policies
        .into_iter()
        .filter(|id| !completed.contains(*id))
        .map(|id| results.get(id).map(|result| (id.clone(), *result)))
        .collect()
}

/// Work requested by a policy-tree transition.
#[derive(Debug)]
pub(crate) enum Effect {
    None,
    SendWrite(PolicyWrite),
    Preview(PreviewLoad),
    Evaluate(wire::selfreg::SelfregLogicalDay),
    Settle(SettlementBatch),
    PreviewExpiry(i64),
    Reload {
        close_panel: bool,
        error: Option<LoadDataError>,
    },
}

#[derive(Debug)]
pub(crate) struct PreviewLoad {
    pub request: wire::selfreg::PolicyPreviewExtinguishRequest,
    pub instance: Option<wire::InstanceId>,
    pub requested_at: i64,
}

#[derive(Debug)]
pub(crate) struct SettlementBatch {
    pub requests: Vec<wire::selfreg::PolicySettleRequest>,
    pub proposal: Option<wire::selfreg::ProtocolObjectId>,
    pub version: wire::selfreg::SelfregVersion,
    pub instance: Option<wire::InstanceId>,
}

pub(crate) fn logical_day(
    value: &wire::selfreg::SelfregLogicalDayView,
) -> wire::selfreg::SelfregLogicalDay {
    wire::selfreg::SelfregLogicalDay {
        date: value.date,
        start_utc_ms: value.start_utc_ms,
        end_utc_ms: value.end_utc_ms,
    }
}

impl SelfRegPage {
    pub(crate) fn close_policy_panel(&mut self) {
        self.policies.dialog.panel = None;
        self.policies.settlement.extinguish = false;
        if std::mem::take(&mut self.policies.dialog.loading) {
            self.session.busy = false;
        }
    }

    pub(crate) fn save_policy(
        &mut self,
        form: &PolicyForm,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Effect {
        let Some(expected_version) = self.data.snapshot.as_ref().map(|s| s.version) else {
            return Effect::None;
        };
        match form.definition() {
            Ok(definition) => Effect::SendWrite(if form.existing {
                PolicyWrite::PolicyUpdate(wire::selfreg::PolicyUpdateRequest {
                    request_uuid,
                    expected_version,
                    definition,
                })
            } else {
                PolicyWrite::PolicyCreate(wire::selfreg::PolicyCreateRequest {
                    request_uuid,
                    expected_version: wire::selfreg::SELFREG_CREATE_VERSION,
                    definition,
                })
            }),
            Err(message) => {
                self.draft.validation = Some(message);
                Effect::None
            }
        }
    }

    pub(crate) fn apply_strengthen(
        &self,
        object: wire::selfreg::ProtocolObjectId,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Effect {
        let Some(snapshot) = &self.data.snapshot else {
            return Effect::None;
        };
        Effect::SendWrite(PolicyWrite::Strengthen(
            wire::selfreg::PolicyStrengthenRequest {
                request_uuid,
                expected_version: snapshot.version,
                object,
            },
        ))
    }

    pub(crate) fn apply_unfreeze(
        &self,
        object: wire::selfreg::ProtocolObjectId,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Effect {
        let Some(snapshot) = &self.data.snapshot else {
            return Effect::None;
        };
        Effect::SendWrite(PolicyWrite::Unfreeze(
            wire::selfreg::PolicyUnfreezeRequest {
                request_uuid,
                expected_version: snapshot.version,
                object,
            },
        ))
    }

    pub(crate) fn open_freeze(&mut self, object: wire::selfreg::ProtocolObjectId) {
        self.policies.freeze.until = self.policy_date();
        self.policies.freeze.reason.clear();
        self.policies.dialog.panel = Some(PolicyPanel::Freeze(object));
    }

    pub(crate) fn freeze_valid(&self) -> bool {
        self.policies
            .freeze
            .until
            .parse::<wire::topic::LocalDate>()
            .is_ok()
            && self.policies.freeze.until >= self.policy_date()
            && !self.policies.freeze.reason.trim().is_empty()
            && !self.session.busy
    }

    pub(crate) fn apply_freeze(
        &self,
        object: wire::selfreg::ProtocolObjectId,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Effect {
        let Some(snapshot) = &self.data.snapshot else {
            return Effect::None;
        };
        let Ok(until) = self.policies.freeze.until.parse() else {
            return Effect::None;
        };
        Effect::SendWrite(PolicyWrite::Freeze(wire::selfreg::PolicyFreezeRequest {
            request_uuid,
            expected_version: snapshot.version,
            object,
            from: snapshot.logical_day.date,
            until,
            reason: self.policies.freeze.reason.trim().to_owned(),
        }))
    }

    pub(crate) fn apply_group_create(
        &self,
        object: wire::selfreg::ProtocolObjectId,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Effect {
        let Some(snapshot) = &self.data.snapshot else {
            return Effect::None;
        };
        Effect::SendWrite(PolicyWrite::GroupCreate(
            wire::selfreg::PolicyGroupCreateRequest {
                request_uuid,
                expected_version: snapshot.version,
                object,
                name: self.policies.group.name.trim().to_owned(),
                members: self.policies.group.members.iter().cloned().collect(),
                tolerance: self.policies.group.tolerance,
                parent: self.policies.tree.parent.clone(),
            },
        ))
    }

    pub(crate) fn apply_group_relight(
        &self,
        object: wire::selfreg::ProtocolObjectId,
        member: wire::selfreg::ProtocolObjectId,
        request_uuid: wire::selfreg::SelfregRequestUuid,
    ) -> Effect {
        let Some(snapshot) = &self.data.snapshot else {
            return Effect::None;
        };
        Effect::SendWrite(PolicyWrite::GroupRelightMember(
            wire::selfreg::PolicyGroupRelightMemberRequest {
                request_uuid,
                expected_version: snapshot.version,
                object,
                member,
            },
        ))
    }

    pub(crate) fn begin_policy_preview(
        &mut self,
        object: wire::selfreg::ProtocolObjectId,
        requested_at: i64,
    ) -> Effect {
        let settlement_extinguish = self.policies.settlement.extinguish;
        self.close_policy_panel();
        self.policies.settlement.extinguish = settlement_extinguish;
        self.policies.dialog.panel = Some(PolicyPanel::Extinguish(object.clone()));
        self.policies.dialog.loading = true;
        self.session.busy = true;
        self.set_page_error(None);
        Effect::Preview(PreviewLoad {
            request: wire::selfreg::PolicyPreviewExtinguishRequest {
                object,
                expected_version: self.policies.data.version,
            },
            instance: self.session.instance.clone(),
            requested_at,
        })
    }

    pub(crate) fn accept_policy_preview_completion(&mut self, load: &PreviewLoad) -> bool {
        if self.session.instance != load.instance
            || !matches!(&self.policies.dialog.panel, Some(PolicyPanel::Extinguish(current)) if current == &load.request.object)
        {
            return false;
        }
        self.policies.dialog.loading = false;
        self.session.busy = false;
        true
    }

    pub(crate) fn finish_policy_preview(
        &mut self,
        load: PreviewLoad,
        result: Result<wire::selfreg::PolicyPreviewExtinguishResponse, LoadDataError>,
    ) -> Effect {
        match result {
            Ok(response) => {
                if self
                    .data
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| s.version != response.version)
                    || !self.policies.accept_preview(
                        load.request.object,
                        response,
                        load.requested_at,
                    )
                {
                    self.set_page_error(Some(LoadDataError::Stale));
                    Effect::None
                } else {
                    Effect::PreviewExpiry(load.requested_at.saturating_add(300_000))
                }
            }
            Err(error) => {
                self.set_page_error(Some(error));
                Effect::None
            }
        }
    }

    pub(crate) fn begin_policy_evaluation(&mut self) -> Effect {
        let Some(day) = self.policies.settlement.day.as_ref().map(logical_day) else {
            return Effect::None;
        };
        self.session.busy = true;
        Effect::Evaluate(day)
    }

    pub(crate) fn finish_policy_evaluation(
        &mut self,
        instance: &Option<wire::InstanceId>,
        result: Result<wire::selfreg::PolicyEvaluateResponse, LoadDataError>,
        visible: bool,
    ) {
        if !self.accept_write_completion(instance) || !visible {
            return;
        }
        match result {
            Ok(response) => self.policies.apply_suggestions(response),
            Err(error) => self.set_page_error(Some(error)),
        }
    }

    pub(crate) fn begin_policy_settlement(
        &mut self,
        request_uuid: impl FnMut() -> Option<wire::selfreg::SelfregRequestUuid>,
    ) -> Effect {
        let Some(batch) = self.policy_settlement_batch(request_uuid) else {
            return Effect::None;
        };
        self.session.busy = true;
        self.set_page_error(None);
        Effect::Settle(batch)
    }

    fn policy_settlement_batch(
        &self,
        mut request_uuid: impl FnMut() -> Option<wire::selfreg::SelfregRequestUuid>,
    ) -> Option<SettlementBatch> {
        let policies = self.settlement_policies();
        let mut requests = Vec::new();
        let snapshot = self.data.snapshot.as_ref()?;
        let day = self.policies.settlement.day.as_ref()?;
        let results = selected_policy_results(
            policies
                .iter()
                .filter(|policy| {
                    policy.group.is_none()
                        && !policy.failed
                        && !policy.frozen_on(&day.date.to_string())
                })
                .map(|policy| &policy.definition.id),
            &self.policies.settlement.results,
            &self.policies.settlement.completed,
        )?;
        for (object, result) in results {
            let uuid = request_uuid()?;
            requests.push(wire::selfreg::PolicySettleRequest {
                request_uuid: uuid,
                expected_version: snapshot.version,
                object,
                logical_day: logical_day(day),
                result,
                confirmation: wire::selfreg::UserConfirmation::Confirmed,
                history_choice: None,
                timing: if self.policy_early() {
                    wire::selfreg::PolicySettlementTiming::ManualEarly
                } else {
                    wire::selfreg::PolicySettlementTiming::CompletedDay
                },
                unmet_action: wire::selfreg::PolicyUnmetAction::Keep,
                preview_token: None,
            });
        }
        for policy in policies.iter().filter(|p| p.group.is_some()) {
            if self
                .policies
                .settlement
                .completed
                .contains(&policy.definition.id)
            {
                continue;
            }
            let uuid = request_uuid()?;
            requests.push(wire::selfreg::PolicySettleRequest {
                request_uuid: uuid,
                expected_version: snapshot.version,
                object: policy.definition.id.clone(),
                logical_day: logical_day(day),
                result: wire::selfreg::PolicyCheckResult::Satisfied,
                confirmation: wire::selfreg::UserConfirmation::Confirmed,
                history_choice: None,
                timing: if self.policy_early() {
                    wire::selfreg::PolicySettlementTiming::ManualEarly
                } else {
                    wire::selfreg::PolicySettlementTiming::CompletedDay
                },
                unmet_action: wire::selfreg::PolicyUnmetAction::Keep,
                preview_token: None,
            });
        }
        if requests.is_empty() {
            return None;
        }
        let proposal = policies
            .iter()
            .find(|policy| {
                policy.group.as_ref().is_some_and(|group| {
                    group
                        .members
                        .iter()
                        .filter(|member| {
                            member.failed
                                || (self.policies.settlement.results.get(&member.definition.id)
                                    == Some(&wire::selfreg::PolicyCheckResult::Unsatisfied)
                                    && (member.strength == 0
                                        || member.thaw_on(&day.date.to_string()))
                                    && !member.frozen_on(&day.date.to_string()))
                        })
                        .fold(0_u64, |count, _| count + 1)
                        > group.tolerance
                })
            })
            .map(|policy| policy.definition.id.clone());

        Some(SettlementBatch {
            requests,
            proposal,
            version: snapshot.version,
            instance: self.session.instance.clone(),
        })
    }

    pub(crate) fn finish_policy_settlement(
        &mut self,
        instance: &Option<wire::InstanceId>,
        version: wire::selfreg::SelfregVersion,
        completed: Vec<wire::selfreg::ProtocolObjectId>,
        proposal: Option<wire::selfreg::ProtocolObjectId>,
        failure: Option<LoadDataError>,
    ) -> Effect {
        if &self.session.instance != instance {
            return Effect::None;
        }
        self.session.busy = false;
        self.policies.settlement.completed.extend(completed);
        if let Some(snapshot) = &mut self.data.snapshot {
            snapshot.version = snapshot.version.max(version);
        }
        let close_panel = failure.is_none();
        if close_panel {
            self.policies.settlement.completed.clear();
            self.close_policy_panel();
            self.policies.settlement.results.clear();
            self.policies.settlement.pending_group = proposal;
        }
        Effect::Reload {
            close_panel,
            error: failure,
        }
    }
}

impl PoliciesPage {
    pub(crate) fn open_group(&mut self) {
        self.group.name.clear();
        self.group.members.clear();
        self.group.tolerance = 0;
        self.dialog.panel = Some(PolicyPanel::GroupCreate);
    }
    pub(crate) fn group_valid(&self) -> bool {
        !self.group.name.trim().is_empty()
            && self.group.members.len() >= 2
            && self.group.tolerance < u64::try_from(self.group.members.len()).unwrap_or(u64::MAX)
    }
    pub(crate) fn toggle_group_member(&mut self, id: &wire::selfreg::ProtocolObjectId) {
        if !self.group.members.remove(id) {
            self.group.members.insert(id.clone());
        }
        self.group.tolerance = self
            .group
            .tolerance
            .min(u64::try_from(self.group.members.len().saturating_sub(1)).unwrap_or(u64::MAX));
    }
    pub(crate) fn tolerance_available(&self, increase: bool) -> bool {
        if increase {
            self.group.tolerance + 1 < u64::try_from(self.group.members.len()).unwrap_or(u64::MAX)
        } else {
            self.group.tolerance > 0
        }
    }
    pub(crate) fn change_tolerance(&mut self, increase: bool) {
        if increase {
            self.group.tolerance += 1;
        } else {
            self.group.tolerance = self.group.tolerance.saturating_sub(1);
        }
    }
    pub(crate) fn toggle_group_expanded(&mut self, id: &wire::selfreg::ProtocolObjectId) {
        if !self.tree.expanded.remove(id) {
            self.tree.expanded.insert(id.clone());
        }
    }
    pub(crate) fn begin_settlement(&mut self) {
        self.settlement.results.clear();
        self.settlement.completed.clear();
    }
    pub(crate) fn select_result(
        &mut self,
        id: wire::selfreg::ProtocolObjectId,
        result: wire::selfreg::PolicyCheckResult,
    ) {
        self.settlement.results.insert(id, result);
    }
    pub(crate) fn begin_rule_choices(&mut self) {
        self.rules.choices.clear();
        self.rules.loading = true;
    }
}

impl PoliciesPage {
    pub(crate) fn reset_data(&mut self) {
        self.data.rows = Vec::new();
        self.data.library = Vec::new();
        self.data.lit_today = false;
        self.data.version = wire::selfreg::SelfregVersion::default();
        self.data.suggestions = Vec::new();
        self.data.history = None;
        self.dialog.preview = None;
        self.settlement.pending_group = None;
    }
}

impl PoliciesPage {
    pub(crate) fn move_selection(&mut self, up: bool) -> bool {
        if self.data.rows.is_empty() {
            return false;
        }
        let current = self
            .data
            .rows
            .iter()
            .position(|r| Some(&r.policy.definition.id) == self.tree.selected.as_ref());
        let next = match current {
            Some(index) if up => index.checked_sub(1).unwrap_or(self.data.rows.len() - 1),
            Some(index) => index
                .checked_add(1)
                .filter(|n| *n < self.data.rows.len())
                .unwrap_or(0),
            None => 0,
        };
        self.tree.selected = self
            .data
            .rows
            .get(next)
            .map(|r| r.policy.definition.id.clone());
        true
    }
    pub(crate) fn library_policies(&self) -> impl Iterator<Item = &wire::selfreg::PolicyState> {
        self.data.library.iter().filter(|p| !p.lit && !p.archived)
    }
    pub(crate) fn group_candidates(&self) -> impl Iterator<Item = &wire::selfreg::PolicyState> {
        self.library_policies()
            .filter(|p| p.group.is_none() && p.member_of.is_none())
    }
}

impl SelfRegPage {
    pub(crate) fn review_days(&self) -> Vec<wire::selfreg::SelfregLogicalDayView> {
        let Some(history) = &self.data.history else {
            return vec![];
        };
        let mut dates = history
            .events
            .iter()
            .map(|e| e.logical_day.clone())
            .collect::<Vec<_>>();
        dates.sort_by_key(|d| d.start_utc_ms);
        dates.dedup_by_key(|d| d.start_utc_ms);
        if let Some(snapshot) = &self.data.snapshot
            && !dates
                .iter()
                .any(|d| d.start_utc_ms == snapshot.logical_day.start_utc_ms)
        {
            dates.push(snapshot.logical_day.clone());
        }
        dates.into_iter().rev().take(7).collect()
    }
    pub(crate) fn group_member_satisfied(&self, member: &wire::selfreg::PolicyState) -> bool {
        let date = self.policy_date();
        let result = self.data.snapshot.as_ref().and_then(|snapshot| {
            self.policies
                .result_on(&member.definition.id, snapshot.logical_day.date)
        });
        result == Some(wire::selfreg::PolicyCheckResult::Satisfied)
            || self.data.review.as_ref().is_some_and(|review| {
                review.logical_day.date.to_string() == date
                    && review.policies.iter().any(|entry| {
                        entry.policy.definition.id == member.definition.id
                            && entry.result == wire::selfreg::PolicyCheckResult::Satisfied
                    })
            })
    }
    pub(crate) fn finish_rule_choices(
        &mut self,
        result: Result<Vec<(String, String, u32)>, LoadDataError>,
    ) {
        self.policies.rules.loading = false;
        match result {
            Ok(choices) => self.policies.rules.choices = choices,
            Err(error) => self.set_page_error(Some(error)),
        }
    }
}

pub(crate) fn rule_choices(
    detail: &crate::model::rules::RuleSetDetail,
    formatter: crate::format::Formatter,
) -> Vec<(String, String, u32)> {
    use crate::format::rules::RulesFormat;
    detail
        .entries
        .iter()
        .filter(|entry| {
            entry.entry_kind == wire::rules::RuleEntryKind::Rule
                && entry.state == wire::rules::RuleEntryState::Effective
        })
        .filter_map(|entry| {
            let id = entry.rule_id.as_ref()?;
            Some((
                format!(
                    "{} · {} v{}",
                    formatter.rule_entry_label(&entry.label),
                    detail.name,
                    detail.version
                ),
                format!("{}/{id}", detail.key),
                detail.version,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests;
