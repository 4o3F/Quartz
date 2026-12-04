//! Group and freeze input actions owned by the policy component.
use super::{SelfRegScreen, policy_tree::PolicyActions};
use super::{
    form_panel::FormPanel,
    view::{Form, object_uuid, request_uuid},
};
use crate::model::selfreg::{
    chains::SelfRegPage,
    policies::{Effect, PolicyForm},
};
use gpui_kit::{
    AppContext as _, Context, Window,
    component::input::{InputEvent, InputState},
};
use quartz_schema as wire;

/// A policy operation requested by one of the page's controls.
pub(super) enum PolicyAction {
    Save,
    Preview(wire::selfreg::ProtocolObjectId),
    Evaluate,
    Relight {
        object: wire::selfreg::ProtocolObjectId,
        member: wire::selfreg::ProtocolObjectId,
    },
    CreateGroup,
    Settle,
    Strengthen(wire::selfreg::ProtocolObjectId),
    Unfreeze(wire::selfreg::ProtocolObjectId),
}
impl std::fmt::Debug for PolicyAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Save => "Save",
            Self::Preview(_) => "Preview([redacted])",
            Self::Evaluate => "Evaluate",
            Self::Relight { .. } => "Relight([redacted])",
            Self::CreateGroup => "CreateGroup",
            Self::Settle => "Settle",
            Self::Strengthen(_) => "Strengthen([redacted])",
            Self::Unfreeze(_) => "Unfreeze([redacted])",
        })
    }
}

impl PolicyActions {
    pub(super) fn edit_form(
        &self,
        model: &SelfRegPage,
        object: Option<&wire::selfreg::ProtocolObjectId>,
    ) -> Option<PolicyForm> {
        model.policy_form(
            object,
            if object.is_none() {
                object_uuid()
            } else {
                None
            },
        )
    }

    pub(super) fn apply(
        &mut self,
        action: PolicyAction,
        model: &mut SelfRegPage,
        forms: &FormPanel,
    ) -> Option<Effect> {
        let effect = match action {
            PolicyAction::Save => {
                let Some(Form::Policy(form)) = forms.form() else {
                    return None;
                };
                model.save_policy(form, request_uuid()?)
            }
            PolicyAction::Preview(object) => {
                self.cancel_preview();
                model.begin_policy_preview(object, super::view::now())
            }
            PolicyAction::Evaluate => model.begin_policy_evaluation(),
            PolicyAction::Relight { object, member } => {
                model.apply_group_relight(object, member, request_uuid()?)
            }
            PolicyAction::CreateGroup => {
                let request = request_uuid()?;
                model.apply_group_create(object_uuid()?, request)
            }
            PolicyAction::Settle => model.begin_policy_settlement(request_uuid),
            PolicyAction::Strengthen(object) => model.apply_strengthen(object, request_uuid()?),
            PolicyAction::Unfreeze(object) => model.apply_unfreeze(object, request_uuid()?),
        };
        Some(effect)
    }

    pub(super) fn settlement_target(
        &self,
        model: &SelfRegPage,
    ) -> Option<wire::selfreg::ProtocolObjectId> {
        model
            .settlement_policies()
            .first()
            .map(|policy| policy.definition.id.clone())
    }
    pub(super) fn begin_settlement(&mut self, model: &mut SelfRegPage) {
        model.policies_mut().begin_settlement();
    }

    pub(super) fn open_group(
        &mut self,
        model: &mut SelfRegPage,
        window: &mut Window,
        cx: &mut Context<SelfRegScreen>,
    ) {
        model.policies_mut().open_group();
        let input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.selfreg
                    .policies_mut()
                    .set_group_name(input.read(cx).value().to_string());
                cx.notify();
            }
        })
        .detach();
        self.set_group_name_input(Some(input));
    }
    pub(super) fn open_freeze(
        &mut self,
        model: &mut SelfRegPage,
        object: wire::selfreg::ProtocolObjectId,
        window: &mut Window,
        cx: &mut Context<SelfRegScreen>,
    ) {
        model.open_freeze(object);
        for reason in [false, true] {
            let input = cx.new(|cx| InputState::new(window, cx));
            if !reason {
                input.update(cx, |input, cx| {
                    input.set_value(model.policies().freeze_until().to_owned(), window, cx)
                });
            }
            cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().to_string();
                    if reason {
                        this.selfreg.policies_mut().set_freeze_reason(value);
                    } else {
                        this.selfreg.policies_mut().set_freeze_until(value);
                    }
                    cx.notify();
                }
            })
            .detach();
            if reason {
                self.set_freeze_reason_input(Some(input));
            } else {
                self.set_freeze_until_input(Some(input));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_actions_redact_object_identities_in_debug_output() {
        let private_id = "00000000-0000-4000-8000-000000000001";
        let object =
            wire::selfreg::ProtocolObjectId(private_id.parse().expect("valid fixture UUID"));
        let actions = [
            PolicyAction::Preview(object.clone()),
            PolicyAction::Relight {
                object: object.clone(),
                member: object.clone(),
            },
            PolicyAction::Strengthen(object.clone()),
            PolicyAction::Unfreeze(object),
        ];
        for action in actions {
            for debug in [format!("{action:?}"), format!("{action:#?}")] {
                assert!(!debug.contains(private_id));
                assert!(debug.contains("[redacted]"));
            }
        }
    }
}
