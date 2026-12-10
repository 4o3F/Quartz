//! Draft and input ownership shared by the chain and policy form surfaces.
mod chain;

use super::{
    SelfRegScreen,
    view::{Field, Form},
};
use crate::{
    app::shell::shell_context::PageContext,
    format::Msg,
    model::selfreg::{
        chains::{self, ReservationMode, SelfRegPage, TaskMode},
        policies::Evaluation,
    },
};
use gpui_kit::{
    AppContext as _, Context, Entity, Window,
    component::input::{InputEvent, InputState, TextareaState},
};
use quartz_schema as wire;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct FormPanel {
    form: Option<Form>,
    inputs: BTreeMap<Field, Entity<InputState>>,
    marker: Option<Entity<TextareaState>>,
    dirty: bool,
}

/// Omits panel contents, which can include user labels, titles or drafts.
impl std::fmt::Debug for FormPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FormPanel").finish_non_exhaustive()
    }
}

pub(super) struct FormPanelView<'a> {
    pub(super) context: &'a PageContext,
    pub(super) model: &'a SelfRegPage,
}

impl FormPanel {
    pub(super) fn form(&self) -> &Option<Form> {
        &self.form
    }
    pub(super) fn inputs(&self) -> &BTreeMap<Field, Entity<InputState>> {
        &self.inputs
    }
    pub(super) fn marker(&self) -> &Option<Entity<TextareaState>> {
        &self.marker
    }
    pub(super) fn is_dirty(&self) -> bool {
        self.dirty
    }
    pub(super) fn mark_dirty(&mut self) {
        self.dirty = true;
    }
    pub(super) fn mark_clean(&mut self) {
        self.dirty = false;
    }
    pub(super) fn close_form(&mut self) {
        self.form = None;
    }
    pub(super) fn clear_inputs(&mut self) {
        self.inputs.clear();
    }
    pub(super) fn clear_marker(&mut self) {
        self.marker = None;
    }
    pub(super) fn toggle_policy_strengthenable(&mut self) {
        if let Some(Form::Policy(form)) = &mut self.form {
            form.strengthenable = !form.strengthenable;
            self.mark_dirty();
        }
    }
    pub(super) fn set_policy_kind(&mut self, kind: wire::selfreg::PolicyKind) {
        if let Some(Form::Policy(form)) = &mut self.form {
            form.kind = kind;
            self.mark_dirty();
        }
    }
    pub(super) fn set_policy_evaluation(&mut self, mode: Evaluation) {
        if let Some(Form::Policy(form)) = &mut self.form {
            form.evaluation = mode;
            self.mark_dirty();
        }
    }
    pub(super) fn select_policy_rule(&mut self, name: String, version: u32) {
        if let Some(Form::Policy(form)) = &mut self.form {
            form.rule_name = name;
            form.rule_version = version.to_string();
            self.mark_dirty();
        }
    }
    pub(super) fn record_created(&mut self, created: Option<&wire::selfreg::ProtocolObjectId>) {
        match &mut self.form {
            Some(Form::Chain(form)) => {
                if created == Some(&form.id) {
                    form.existing = true;
                }
                if created == Some(&form.reservation_id) {
                    form.reservation_existing = true;
                }
            }
            Some(Form::Policy(form)) if created == Some(&form.id) => {
                form.existing = true;
            }
            Some(Form::Policy(_)) | None => {}
        }
    }
    pub(super) fn open(
        &mut self,
        form: Form,
        window: &mut Window,
        cx: &mut Context<SelfRegScreen>,
    ) {
        self.inputs.clear();
        self.marker = None;
        {
            // Rows match the `text_area` call sites; the field grows with its text.
            let (textarea_field, min_rows, max_rows) = if matches!(form, Form::Chain(_)) {
                (Field::Marker, 2, 6)
            } else {
                (Field::Description, 3, 10)
            };
            let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(min_rows, max_rows));
            input.update(cx, |input, cx| {
                input.set_value(form.field(textarea_field).to_owned(), window, cx)
            });
            cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(form) = &mut this.selfreg_view.forms.form
                {
                    form.set_field(textarea_field, input.read(cx).value().to_string());
                    this.selfreg_view.forms.dirty = true;
                    this.selfreg.set_validation(None);
                    cx.notify();
                }
            })
            .detach();
            self.marker = Some(input);
        }
        self.dirty = false;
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
                    if let Some(form) = &mut this.selfreg_view.forms.form {
                        form.set_field(field, input.read(cx).value().to_string());
                        this.selfreg_view.forms.dirty = true;
                        this.selfreg.set_validation(None);
                    }
                    cx.notify();
                }
            })
            .detach();
            self.inputs.insert(field, input);
        }
        self.form = Some(form);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::selfreg::{chains::ChainForm, policies::PolicyForm};

    fn object(value: &str) -> wire::selfreg::ProtocolObjectId {
        wire::selfreg::ProtocolObjectId(value.parse().expect("valid fixture UUID"))
    }

    #[test]
    fn write_completion_reconciles_chain_and_reservation_identity_independently() {
        let chain = object("00000000-0000-4000-8000-000000000001");
        let reservation = object("00000000-0000-4000-8000-000000000002");
        let mut panel = FormPanel {
            form: Some(Form::Chain(Box::new(ChainForm::new(
                chain.clone(),
                reservation.clone(),
            )))),
            ..Default::default()
        };
        panel.record_created(Some(&chain));
        let Some(Form::Chain(form)) = panel.form() else {
            panic!("chain draft remains open");
        };
        assert!(form.existing);
        assert!(!form.reservation_existing);
        panel.record_created(Some(&reservation));
        let Some(Form::Chain(form)) = panel.form() else {
            panic!("chain draft remains open");
        };
        assert!(form.reservation_existing);
        assert!(!panel.is_dirty());
    }

    #[test]
    fn policy_selection_updates_the_draft_and_leave_guard_state() {
        let mut panel = FormPanel {
            form: Some(Form::Policy(PolicyForm::new(object(
                "00000000-0000-4000-8000-000000000003",
            )))),
            ..Default::default()
        };
        panel.set_policy_evaluation(Evaluation::Automatic);
        panel.select_policy_rule("user.example/check".into(), 3);
        assert!(panel.is_dirty());
        let Some(Form::Policy(form)) = panel.form() else {
            panic!("policy draft remains open");
        };
        assert_eq!(form.evaluation, Evaluation::Automatic);
        assert_eq!(form.rule_name, "user.example/check");
        assert_eq!(form.rule_version, "3");
        panel.mark_clean();
        assert!(!panel.is_dirty());
    }
}
