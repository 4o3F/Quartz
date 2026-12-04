use super::*;
use crate::{
    app::{
        metrics::{Density, Ramp},
        shell::pages::selfreg::view::{Evaluation, Field},
        widgets::{
            ButtonContent, ButtonStyle, ChoiceOptions, ControlState, FieldOptions, HeaderOptions,
            InputOptions, RampExt as _, Segment, ToggleOptions,
        },
    },
    layout::PanelPlacement,
};
use gpui_kit::{
    AnyElement, Div, InteractiveElement as _, IntoElement as _, ParentElement as _, Stateful,
    Styled as _,
    component::input::{Input, Textarea},
    div,
};

impl PolicyTreeView<'_> {
    pub(in crate::app::shell::pages::selfreg) fn render_policy_form_panel(
        &self,
        ui: &Widgets<'_>,
        placement: PanelPlacement,
        cx: &Context<SelfRegScreen>,
    ) -> Stateful<Div> {
        let shell_formatter = self.context.env.read(cx).formatter;

        let Some(Form::Policy(form)) = &self.form else {
            return div().id("policy-form-closed");
        };
        let mut content = ui
            .panel_content("policy-form-scroll")
            .gap(ui.metrics.space.l)
            .child(self.policy_form_field(ui, Field::Name, Msg::SelfregFormName, true, cx))
            .child(self.policy_form_field(
                ui,
                Field::Description,
                Msg::SelfregFormDescription,
                false,
                cx,
            ))
            .child(self.render_policy_kind(ui, form, cx))
            .child(self.render_policy_evaluation(ui, form, cx));
        content = content.child(self.render_policy_strength_field(ui, form, cx));
        if form.strengthenable {
            content = content.child(self.policy_form_field(
                ui,
                Field::StrengthDescription,
                Msg::PolicyStrengthenDescription,
                true,
                cx,
            ));
        }
        if form.evaluation != Evaluation::Manual {
            content = content.child(self.render_policy_rule_select(ui, form, cx));
        }
        if let Some(validation) = self.selfreg.validation() {
            content = content.child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(ui.palette.status_critical)
                    .child(shell_formatter.text(validation)),
            );
        }
        let footer = div()
            .flex()
            .justify_end()
            .gap(ui.metrics.space.s)
            .child(
                ui.button(
                    "policy-form-cancel",
                    Density::Standard,
                    ButtonContent::Label(shell_formatter.text(Msg::SelfregCancel)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.policy_model().busy() {
                        this.cancel_chain_form(cx);
                    }
                })),
            )
            .child(
                ui.accent_button(
                    "policy-form-save",
                    Density::Standard,
                    ButtonContent::Label(shell_formatter.text(if form.existing {
                        Msg::SelfregSavePolicy
                    } else {
                        Msg::PolicySaveToLibrary
                    })),
                )
                .on_click(cx.listener(|this, _, _, cx| this.save_policy_form(cx))),
            )
            .into_any_element();
        let title = shell_formatter.text(if form.existing {
            Msg::PolicyEditTitle
        } else {
            Msg::SelfregNewPolicy
        });
        ui.panel(
            "policy-form-panel",
            placement,
            ui.panel_head(
                HeaderOptions {
                    title: &title,
                    description: None,
                    meta: None,
                },
                None,
                None,
                None,
                self.policy_panel_close(ui, cx),
            ),
            content,
            Some(footer),
        )
        .track_focus(self.panel_focus)
    }
    fn render_policy_strength_field(
        &self,
        ui: &Widgets<'_>,
        form: &PolicyForm,
        cx: &Context<SelfRegScreen>,
    ) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let toggle = ui
            .toggle(
                "policy-strengthenable",
                ToggleOptions {
                    on: form.strengthenable,
                    label: Some(&shell_formatter.text(if form.strengthenable {
                        Msg::SettingsOn
                    } else {
                        Msg::SettingsOff
                    })),
                    busy: self.selfreg.busy(),
                    state: ControlState::Rest,
                },
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if !this.policy_model().busy()
                    && let Some(Form::Policy(form)) = this.policy_form_mut()
                {
                    form.strengthenable = !form.strengthenable;
                    this.mark_policy_form_dirty();
                    cx.notify();
                }
            }));
        ui.field(
            FieldOptions {
                label: Some(&shell_formatter.text(Msg::PolicyStrengthenField)),
                ..Default::default()
            },
            div()
                .flex()
                .items_center()
                .justify_start()
                .gap(ui.metrics.space.m)
                .child(shell_formatter.text(Msg::PolicyStrengthenEnabled))
                .child(toggle),
        )
        .into_any_element()
    }
    fn policy_form_field(
        &self,
        ui: &Widgets<'_>,
        field: Field,
        label: Msg,
        required: bool,
        cx: &gpui_kit::App,
    ) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let invalid = field == Field::Name
            && matches!(&self.form,Some(Form::Policy(form)) if form.name.trim().is_empty())
            && self.selfreg.validation().is_some();
        let options = InputOptions {
            invalid,
            state: if self.selfreg.busy() {
                ControlState::Disabled
            } else {
                ControlState::Rest
            },
            ..Default::default()
        };
        let content = if field == Field::Description {
            if let Some(input) = &self.marker {
                let count = match &self.form {
                    Some(Form::Policy(form)) => form.description.chars().count(),
                    _ => 0,
                };
                ui.text_area(
                    "policy-description",
                    options,
                    Some(2),
                    Textarea::new(input)
                        .appearance(false)
                        .bordered(false)
                        .p_0()
                        .w_full()
                        .ramp(ui, Ramp::Body)
                        .disabled(self.selfreg.busy()),
                    Some(&format!("{count} / 500")),
                )
                .into_any_element()
            } else {
                div().into_any_element()
            }
        } else if let Some(input) = self.inputs.get(&field) {
            ui.input(
                format!("policy-field-{field:?}"),
                options,
                Input::new(input)
                    .appearance(false)
                    .bordered(false)
                    .p_0()
                    .ramp(ui, Ramp::Body)
                    .disabled(self.selfreg.busy()),
            )
            .into_any_element()
        } else {
            div().into_any_element()
        };
        let error = invalid.then(|| shell_formatter.text(Msg::SelfregFormNameError));
        ui.field(
            FieldOptions {
                label: Some(&shell_formatter.text(label)),
                required,
                error: error.as_deref(),
                help: None,
            },
            content,
        )
        .into_any_element()
    }
    fn render_policy_kind(
        &self,
        ui: &Widgets<'_>,
        form: &PolicyForm,
        cx: &Context<SelfRegScreen>,
    ) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let control = ui.segmented(
            "policy-kind",
            [
                (
                    "policy-passive",
                    wire::selfreg::PolicyKind::Passive,
                    Msg::SelfregPassive,
                ),
                (
                    "policy-semi",
                    wire::selfreg::PolicyKind::SemiPassive,
                    Msg::SelfregSemiPassive,
                ),
                (
                    "policy-active",
                    wire::selfreg::PolicyKind::Active,
                    Msg::SelfregActive,
                ),
            ]
            .map(|(id, value, label)| Segment {
                id,
                value,
                label: shell_formatter.text(label),
            }),
            form.kind,
            |kind| {
                cx.listener(move |this, _, _, cx| {
                    if this.policy_model().busy() {
                        return;
                    }
                    if let Some(Form::Policy(form)) = this.policy_form_mut() {
                        form.kind = kind;
                        this.mark_policy_form_dirty();
                    }
                    cx.notify();
                })
            },
        );
        ui.field(
            FieldOptions {
                label: Some(&shell_formatter.text(Msg::RulesMetaKind)),
                help: Some(&shell_formatter.text(Msg::PolicyKindHelp)),
                ..Default::default()
            },
            control,
        )
        .into_any_element()
    }
    fn render_policy_evaluation(
        &self,
        ui: &Widgets<'_>,
        form: &PolicyForm,
        cx: &Context<SelfRegScreen>,
    ) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let mut controls = div().flex().flex_col();
        for (index, mode, label, help) in [
            (
                0usize,
                Evaluation::Manual,
                Msg::SelfregManual,
                Msg::PolicyManualHelp,
            ),
            (
                1,
                Evaluation::Automatic,
                Msg::SelfregAutomatic,
                Msg::PolicyAutoHelp,
            ),
            (
                2,
                Evaluation::Suggestion,
                Msg::SelfregAutomaticSuggestion,
                Msg::PolicySuggestionHelp,
            ),
        ] {
            controls = controls.child(
                ui.radio(
                    ("policy-evaluation", index),
                    ChoiceOptions {
                        on: form.evaluation == mode,
                        label: Some(&shell_formatter.text(label)),
                        description: Some(&shell_formatter.text(help)),
                        state: if self.selfreg.busy() {
                            ControlState::Disabled
                        } else {
                            ControlState::Rest
                        },
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.policy_model().busy() {
                        return;
                    }
                    if let Some(Form::Policy(form)) = this.policy_form_mut() {
                        form.evaluation = mode;
                        this.mark_policy_form_dirty();
                    }
                    cx.notify();
                })),
            );
        }
        ui.field(
            FieldOptions {
                label: Some(&shell_formatter.text(Msg::PolicyCheckMode)),
                ..Default::default()
            },
            controls,
        )
        .into_any_element()
    }
    fn render_policy_rule_select(
        &self,
        ui: &Widgets<'_>,
        form: &PolicyForm,
        cx: &Context<SelfRegScreen>,
    ) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        let selected = self
            .selfreg
            .policies()
            .rule_choices()
            .iter()
            .find(|(_, name, version)| {
                *name == form.rule_name && version.to_string() == form.rule_version
            })
            .map(|(label, _, _)| label.clone())
            .unwrap_or_else(|| {
                shell_formatter.text(if self.selfreg.policies().rule_choices_loading() {
                    Msg::PolicyRuleLoading
                } else {
                    Msg::PolicyChooseRule
                })
            });
        let trigger = ui
            .select(
                "policy-rule-select",
                Density::Standard,
                &selected,
                if self.selfreg.busy() {
                    ControlState::Disabled
                } else {
                    ControlState::Rest
                },
            )
            .w_full()
            .on_click(cx.listener(|this, _, _, cx| {
                if this.policy_model().busy() {
                    return;
                }
                let policies = this.policy_model().policies_mut();
                policies.set_rule_choices_open(!policies.rule_choices_open());
                cx.notify();
            }));
        let mut choice = div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.xs)
            .child(trigger);
        if self.selfreg.policies().rule_choices_open() {
            let mut menu = div()
                .flex()
                .flex_col()
                .p(ui.metrics.space.xs)
                .bg(ui.palette.bg_flyout)
                .border_1()
                .border_color(ui.palette.stroke_surface)
                .rounded(ui.metrics.radius.control);
            if self.selfreg.policies().rule_choices().is_empty() {
                menu = menu.child(shell_formatter.text(Msg::PolicyChooseRule));
            }
            for (index, (label, name, version)) in
                self.selfreg.policies().rule_choices().iter().enumerate()
            {
                let name = name.clone();
                let version = *version;
                menu = menu.child(
                    ui.subtle_button(
                        ("policy-rule-choice", index),
                        Density::Compact,
                        ButtonContent::Label(label.clone()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.policy_model().busy() {
                            return;
                        }
                        if let Some(Form::Policy(form)) = this.policy_form_mut() {
                            form.rule_name = name.clone();
                            form.rule_version = version.to_string();
                            this.mark_policy_form_dirty();
                        }
                        this.policy_model()
                            .policies_mut()
                            .set_rule_choices_open(false);
                        cx.notify();
                    })),
                );
            }
            choice = choice.child(menu.into_any_element());
        }
        let field = ui.field(
            FieldOptions {
                label: Some(&shell_formatter.text(Msg::PolicyCheckRule)),
                help: Some(&shell_formatter.text(Msg::PolicyRuleHelp)),
                ..Default::default()
            },
            choice,
        );
        let recorded = div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.xxs)
            .p(ui.metrics.space.m)
            .rounded(ui.metrics.radius.control)
            .bg(ui.palette.fill_subtle_hover)
            .ramp(ui, Ramp::Caption)
            .child(
                div()
                    .text_color(ui.palette.text_secondary)
                    .child(shell_formatter.text(Msg::PolicyRecordedAs)),
            )
            .child(
                div()
                    .font(ui.mono_font())
                    .child(format!("{} · v{}", form.rule_name, form.rule_version)),
            )
            .child(
                div()
                    .text_color(ui.palette.text_secondary)
                    .child(shell_formatter.text(Msg::PolicyRuleUpgrade)),
            );
        let new = ui
            .button_in_state(
                "policy-create-rule",
                Density::Compact,
                ButtonContent::Label(shell_formatter.text(Msg::PolicyNewRule)),
                ButtonStyle::Link,
                ControlState::Rest,
            )
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(crate::app::shell::pages::selfreg::host::SelfRegEvent::CreateRule);
            }));
        div()
            .flex()
            .flex_col()
            .gap(ui.metrics.space.s)
            .child(field.into_any_element())
            .child(recorded.into_any_element())
            .child(div().flex().child(new))
            .into_any_element()
    }
}
