//! State owned by the SelfReg page, including policy forms, adjudication and pending tasks.

use quartz_protocol as wire;

use super::{
    Page,
    adjudicate_panel::AdjudicationView,
    selfreg::{Form, Tab, View},
};
use crate::model::selfreg::chains::SelfRegPage;

/// SelfReg page state stored directly in the application shell.
#[derive(Debug)]
pub(super) struct SelfRegScreen {
    pub(super) selfreg: SelfRegPage,
    pub(super) selfreg_view: View,
    pub(super) adjudication: AdjudicationView,
}

impl SelfRegScreen {
    pub(super) fn new() -> Self {
        Self {
            selfreg: Default::default(),
            selfreg_view: Default::default(),
            adjudication: Default::default(),
        }
    }
    pub(super) fn sync_selfreg_instance(&mut self) -> bool {
        if !self.selfreg.sync_instance() {
            return false;
        }
        self.close_policy_panel();
        self.selfreg_view.open_review = None;
        self.close_review_state();
        self.adjudication.state.intent = None;
        true
    }

    pub(super) fn close_policy_panel(&mut self) {
        self.selfreg.close_policy_panel();
        self.selfreg_view.policy_expiry = None;
        self.selfreg_view.policy_preview = None;
    }

    pub(super) fn select_selfreg_tab(&mut self, tab: Tab) {
        self.selfreg_view.tab = tab;
    }

    pub(super) fn review_intent(&mut self, target: wire::selfreg::FocusSuspectRefView) {
        self.adjudication.state.intent = None;
        self.selfreg_view.open_review = Some(wire::selfreg::FocusSuspectRef {
            object: target.object,
            generation: target.generation,
            event_id: target.event_id,
        });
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
