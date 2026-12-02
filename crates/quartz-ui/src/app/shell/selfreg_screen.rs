//! State owned by the SelfReg page, including policy forms, adjudication and pending tasks.

use quartz_protocol as wire;

use super::{
    Page,
    adjudicate_panel::{Adjudication, Panel},
    selfreg::{
        self, ChainForm, FocusAction, Form, PolicyForm, PolicyPanel, ReservationMode, Tab, View,
        Write, activity, focus_available, object_id, reservation_activity,
    },
};
use crate::{
    format::Msg,
    model::{policies::PoliciesPage, selfreg::SelfRegPage},
};

/// SelfReg page state stored directly in the application shell.
#[derive(Debug)]
pub(super) struct SelfRegScreen {
    pub(super) selfreg: SelfRegPage,
    pub(super) selfreg_view: View,
    pub(super) adjudication: Adjudication,
}

impl SelfRegScreen {
    pub(super) fn new() -> Self {
        Self {
            selfreg: Default::default(),
            selfreg_view: Default::default(),
            adjudication: Default::default(),
        }
    }
    pub(super) fn selfreg_write_ready(&self) -> bool {
        !self.selfreg_view.busy
            && !self.selfreg_view.loading
            && self
                .selfreg
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| self.selfreg_view.loaded_version == Some(snapshot.version))
    }

    pub(super) fn sync_selfreg_instance(&mut self) -> bool {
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
        object: &wire::selfreg::ProtocolObjectId,
        action: FocusAction,
        request_uuid: wire::selfreg::SelfregRequestUuid,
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
                Some(Write::Start(wire::selfreg::FocusStartRequest {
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
                    wire::selfreg::FocusDefinitionView::Reservation { .. }
                ) || state.phase != wire::selfreg::FocusPhase::Ready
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
                Some(Write::Reserve(wire::selfreg::FocusReserveRequest {
                    request_uuid,
                    expected_version,
                    object: object.clone(),
                    count,
                    stage: None,
                }))
            }
            FocusAction::Immediate => {
                let reservation = reservation_activity(&state.phase)?;
                Some(Write::Immediate(wire::selfreg::FocusImmediateRequest {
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
                    && !matches!(target, wire::selfreg::FocusActivityRef::Task { .. })
                {
                    return None;
                }
                match action {
                    FocusAction::Complete => {
                        Some(Write::Complete(wire::selfreg::FocusCompleteRequest {
                            request_uuid,
                            expected_version,
                            target,
                        }))
                    }
                    FocusAction::Abandon => {
                        Some(Write::Abandon(wire::selfreg::FocusAbandonRequest {
                            request_uuid,
                            expected_version,
                            target,
                        }))
                    }
                    FocusAction::Report => Some(Write::Report(wire::selfreg::FocusReportRequest {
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

    pub(super) fn review_intent(&mut self, target: wire::selfreg::FocusSuspectRefView) {
        self.adjudication.intent = None;
        self.selfreg_view.open_review = Some(wire::selfreg::FocusSuspectRef {
            object: target.object,
            generation: target.generation,
            event_id: target.event_id,
        });
    }

    pub(super) fn light_write(
        &self,
        object: wire::selfreg::ProtocolObjectId,
        request_uuid: wire::selfreg::SelfregRequestUuid,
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
        Some(Write::Light(wire::selfreg::PolicyLightRequest {
            request_uuid,
            expected_version: self.selfreg_view.policies.version,
            object: state.definition.id.clone(),
            parent: self.selfreg_view.parent.clone(),
            explanation: None,
        }))
    }

    pub(super) fn extinguish_write(
        &self,
        request_uuid: wire::selfreg::SelfregRequestUuid,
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
                    Write::Settle(wire::selfreg::PolicySettleRequest {
                        request_uuid: request.request_uuid,
                        expected_version: request.expected_version,
                        object: request.object,
                        logical_day: selfreg::day(day),
                        result: wire::selfreg::PolicyCheckResult::Unsatisfied,
                        confirmation: request.confirmation,
                        history_choice: None,
                        timing: if self
                            .selfreg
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
                    Write::Extinguish(request)
                }
            })
    }

    pub(super) fn policy_early(&self) -> bool {
        self.selfreg_view
            .review_day
            .as_ref()
            .zip(self.selfreg.snapshot.as_ref())
            .is_some_and(|(d, s)| d.date == s.logical_day.date)
    }

    pub(super) fn settlement_policies(&self) -> Vec<&wire::selfreg::PolicyState> {
        let roots: Vec<_> = if let Some(review) = &self.selfreg.review {
            review
                .policies
                .iter()
                .filter(|p| p.policy.member_of.is_none())
                .map(|p| &p.policy)
                .collect()
        } else {
            self.selfreg_view
                .policies
                .rows
                .iter()
                .map(|r| &r.policy)
                .collect()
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

    pub(super) fn policy_date(&self) -> String {
        self.selfreg
            .snapshot
            .as_ref()
            .map(|s| s.logical_day.date.to_string())
            .unwrap_or_default()
    }

    pub(super) fn policy_strength_disabled_reason(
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

    pub(super) fn policy_parent(&self) -> Option<&wire::selfreg::PolicyState> {
        self.selfreg_view
            .policies
            .rows
            .iter()
            .find(|r| Some(&r.policy.definition.id) == self.selfreg_view.parent.as_ref())
            .map(|r| &r.policy)
    }

    pub(super) fn adjudication_open(&self) -> bool {
        !matches!(self.adjudication.panel, Panel::Closed)
    }

    pub(super) fn chain_form(
        &self,
        object: Option<&wire::selfreg::ProtocolObjectId>,
        reservation_id: wire::selfreg::ProtocolObjectId,
    ) -> Option<ChainForm> {
        let form = if let Some(id) = object {
            let state = self
                .selfreg
                .chains
                .iter()
                .find(|s| selfreg::object_id(s) == id)?;
            let wire::selfreg::FocusDefinitionView::Chain { definition } = &state.definition else {
                return None;
            };
            let definition = selfreg::decode(definition).ok()?;
            let reservation = self
                .selfreg
                .chains
                .iter()
                .find_map(|s| match &s.definition {
                    wire::selfreg::FocusDefinitionView::Reservation { definition }
                        if definition.target_chain == *id && !s.archived =>
                    {
                        selfreg::decode(definition).ok()
                    }
                    _ => None,
                });
            ChainForm::edit(definition, reservation, reservation_id)
        } else {
            let id = selfreg::object_uuid()?;
            ChainForm::new(id, reservation_id)
        };
        Some(form)
    }

    pub(super) fn policy_form(
        &self,
        object: Option<&wire::selfreg::ProtocolObjectId>,
    ) -> Option<PolicyForm> {
        let form = if let Some(object) = object {
            let policy = self
                .selfreg_view
                .policies
                .library
                .iter()
                .chain(self.selfreg_view.policies.rows.iter().map(|r| &r.policy))
                .find(|p| &p.definition.id == object)?;
            if policy.group.is_some() || policy.member_of.is_some() {
                return None;
            }
            let definition = selfreg::decode(&policy.definition).ok()?;
            PolicyForm::edit(definition)
        } else {
            let id = selfreg::object_uuid()?;
            PolicyForm::new(id)
        };
        Some(form)
    }

    pub(super) fn cancel_chain_form(&mut self) {
        if matches!(&self.selfreg_view.form, Some(Form::Chain(form)) if form.dirty()) {
            self.selfreg_view.leave = Some(Page::SelfReg);
        } else {
            self.selfreg_view.form = None;
            self.selfreg_view.inputs.clear();
        }
    }

    pub(super) fn validate_complete_chain(&self) -> Result<(), Msg> {
        if let Some(Form::Chain(form)) = &self.selfreg_view.form {
            form.definition().and_then(|_| {
                if form.reservation == ReservationMode::None {
                    Ok(())
                } else {
                    form.reservation_definition().map(|_| ())
                }
            })?;
        }
        Ok(())
    }
}
