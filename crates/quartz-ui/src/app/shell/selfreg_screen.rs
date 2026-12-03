//! State owned by the SelfReg page, including policy forms, adjudication and pending tasks.

use quartz_protocol as wire;

use super::{
    Page,
    adjudicate_panel::Adjudication,
    selfreg::{self, Form, PolicyForm, PolicyPanel, Tab, View, Write},
};
use crate::{
    format::Msg,
    model::{policies::PoliciesPage, selfreg::chains::SelfRegPage},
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
    pub(super) fn apply_policy_page(
        &mut self,
        data: crate::model::selfreg::chains::PolicyPageData,
    ) {
        if data.after.is_some()
            && let Some(history) = &mut self.selfreg_view.policies.history
        {
            history.events.extend(data.history.events);
            history.version = data.history.version;
            history.history_complete &= data.history.history_complete;
        } else {
            self.selfreg_view.policies.history = Some(data.history);
        }
        self.selfreg_view.review_day = self
            .selfreg
            .review
            .as_ref()
            .map(|review| review.logical_day.clone());
        self.finish_review_target();
        self.selfreg_view.policies.apply_tree(data.tree);
        self.selfreg_view.policies.apply_library(data.library);
    }

    pub(super) fn sync_selfreg_instance(&mut self) -> bool {
        if !self.selfreg.sync_instance() {
            return false;
        }
        self.selfreg_view.policies = PoliciesPage::default();
        self.selfreg_view.pending_group_extinguish = None;
        self.close_policy_panel();
        self.selfreg_view.open_review = None;
        self.close_review_state();
        self.adjudication.intent = None;
        true
    }

    pub(super) fn close_policy_panel(&mut self) {
        self.selfreg_view.panel = None;
        self.selfreg_view.settlement_extinguish = false;
        self.selfreg_view.policy_expiry = None;
        if self.selfreg_view.policy_preview.take().is_some() {
            self.selfreg.busy = false;
        }
    }

    pub(super) fn select_selfreg_tab(&mut self, tab: Tab) {
        self.selfreg_view.tab = tab;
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
        if !self.selfreg.write_ready() || !self.selfreg_view.policies.can_light() {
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
        if !self.selfreg.write_ready() {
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
            let definition = crate::model::selfreg::conversions::policy(&policy.definition);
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
}
